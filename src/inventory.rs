use crate::{
    Catalog, Error,
    catalog::{entry_type, read_error},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct Listing {
    pub files: Vec<PathBuf>,
    pub excluded: Vec<PathBuf>,
    directories: Vec<PathBuf>,
}

fn excluded(name: &str, root: bool) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(name.as_str(), ".git" | ".github" | ".env")
        || name.starts_with(".env.")
        || (root && matches!(name.as_str(), "registry.toml" | "skillbooks"))
}

// Destination verification includes every entry, even ones excluded from the source.
pub(crate) fn listing(base: &Path, root_skill: bool, filter: bool) -> Result<Listing, Error> {
    let mut result = Listing::default();
    let mut pending = vec![PathBuf::new()];
    while let Some(dir) = pending.pop() {
        let path = base.join(&dir);
        if !entry_type(&path)?.is_some_and(|kind| kind.is_dir()) {
            return Err(Error::InvalidRoot(path));
        }
        for entry in fs::read_dir(&path).map_err(read_error(&path))? {
            let entry = entry.map_err(read_error(&path))?;
            let relative = dir.join(entry.file_name());
            let name = entry.file_name();
            let name = name.to_str().ok_or_else(|| {
                Error::Unavailable(format!("non-UTF-8 filename in {}", path.display()))
            })?;
            if filter && excluded(name, root_skill && dir.as_os_str().is_empty()) {
                result.excluded.push(relative);
                continue;
            }
            let ty = entry.file_type().map_err(read_error(&entry.path()))?;
            if ty.is_dir() {
                result.directories.push(relative.clone());
                pending.push(relative);
            } else if ty.is_file() {
                result.files.push(relative);
            } else {
                return Err(Error::Unavailable(format!(
                    "unsupported link or special file: {}",
                    entry.path().display()
                )));
            }
        }
    }
    result.excluded.sort();
    Ok(result)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Fingerprint {
    Directory,
    File { sha256: String, executable: bool },
}

pub type Inventory = BTreeMap<PathBuf, Fingerprint>;

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn fingerprint(path: &Path) -> Result<Fingerprint, Error> {
    let mut file = fs::File::open(path).map_err(read_error(path))?;
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        file.metadata()
            .map_err(read_error(path))?
            .permissions()
            .mode()
            & 0o111
            != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    let mut hash = Sha256::new();
    let mut buf = [0; 32768];
    loop {
        let n = file.read(&mut buf).map_err(read_error(path))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(Fingerprint::File {
        sha256: hex(&hash.finalize()),
        executable,
    })
}

pub(crate) fn inventory(
    base: &Path,
    root_skill: bool,
    filter: bool,
) -> Result<(Inventory, Vec<PathBuf>), Error> {
    let listing = listing(base, root_skill, filter)?;
    let mut files = Inventory::new();
    for dir in listing.directories {
        files.insert(dir, Fingerprint::Directory);
    }
    for file in listing.files {
        let value = fingerprint(&base.join(&file))?;
        files.insert(file, value);
    }
    Ok((files, listing.excluded))
}

pub(crate) struct Snapshot {
    pub revision: String,
    pub skills: BTreeMap<String, (Inventory, Vec<PathBuf>)>,
}

impl Snapshot {
    pub fn read(root: &Path, catalog: &Catalog) -> Result<Self, Error> {
        let mut skills = BTreeMap::new();
        // Canonical ordering and structured encoding keep path boundaries unambiguous.
        let mut manifest = Inventory::new();
        let registry = root.join("registry.toml");
        if entry_type(&registry)?.is_some_and(|ty| ty.is_file()) {
            manifest.insert("registry.toml".into(), fingerprint(&registry)?);
        }
        for book in catalog.books.keys() {
            let path = PathBuf::from("skillbooks").join(format!("{book}.toml"));
            manifest.insert(path.clone(), fingerprint(&root.join(path))?);
        }
        for (name, skill) in &catalog.skills {
            let pair = inventory(
                &root.join(&skill.directory),
                skill.directory.as_os_str().is_empty(),
                true,
            )?;
            for (file, value) in &pair.0 {
                manifest.insert(skill.directory.join(file), value.clone());
            }
            skills.insert(name.clone(), pair);
        }
        let bytes = serde_json::to_vec(&manifest).map_err(|e| Error::Unavailable(e.to_string()))?;
        Ok(Self {
            revision: hex(&Sha256::digest(bytes)),
            skills,
        })
    }
}
