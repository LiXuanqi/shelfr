mod frontmatter;
mod inspect;
mod manifest;
pub use inspect::Inspection;
pub use manifest::Skillbook;

pub fn valid_name(name: &str) -> bool {
    name.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

use crate::Error;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub license: Option<String>,
    /// Registry-relative skill root. Empty for a single-skill repository.
    pub directory: PathBuf,
}

#[derive(Debug)]
pub struct Catalog {
    pub skills: BTreeMap<String, Skill>,
    pub skipped_root: bool,
    pub books: BTreeMap<String, Skillbook>,
    pub dependencies: BTreeMap<String, Vec<String>>,
    pub license: Option<String>,
}

pub(crate) fn read_error(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    |source| Error::Read {
        path: path.to_owned(),
        source,
    }
}

// Optional entries can be absent, but unreadable entries must not trigger root fallback.
pub(crate) fn entry_type(path: &Path) -> Result<Option<fs::FileType>, Error> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta.file_type())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(read_error(path)(err)),
    }
}

/// Walk only the collection tree. A skill's supporting files are opaque to discovery.
pub fn discover(root: &Path) -> Result<Catalog, Error> {
    if !fs::symlink_metadata(root)
        .map_err(read_error(root))?
        .is_dir()
    {
        return Err(Error::InvalidRoot(root.to_owned()));
    }
    let mut pending = Vec::new();
    if entry_type(&root.join("skills"))?.is_some_and(|ty| ty.is_dir()) {
        pending.push(PathBuf::from("skills"));
    }
    let mut candidates = Vec::new();
    while let Some(dir) = pending.pop() {
        let path = root.join(&dir);
        if entry_type(&path.join("SKILL.md"))?.is_some_and(|ty| ty.is_file()) {
            candidates.push(dir);
            continue;
        }
        for entry in fs::read_dir(&path).map_err(read_error(&path))? {
            let entry = entry.map_err(read_error(&path))?;
            if entry
                .file_type()
                .map_err(read_error(&entry.path()))?
                .is_dir()
            {
                pending.push(dir.join(entry.file_name()));
            }
        }
    }
    let root_skill = entry_type(&root.join("SKILL.md"))?.is_some_and(|ty| ty.is_file());
    let skipped_root = root_skill && !candidates.is_empty();
    if root_skill && candidates.is_empty() {
        candidates.push(PathBuf::new());
    }
    candidates.sort();
    let mut skills = BTreeMap::<String, Skill>::new();
    for directory in candidates {
        let path = root.join(&directory).join("SKILL.md");
        let header = frontmatter::read(&path)?;
        if let Some(first) = skills.get(&header.name) {
            return Err(Error::Duplicate {
                name: header.name,
                first: root.join(&first.directory).join("SKILL.md"),
                second: path,
            });
        }
        if directory
            .file_name()
            .is_some_and(|name| name != header.name.as_str())
        {
            return Err(Error::InvalidSkill {
                path,
                reason: format!("name '{}' must match the containing directory", header.name),
            });
        }
        skills.insert(
            header.name.clone(),
            Skill {
                name: header.name,
                description: header.description,
                license: header.license,
                directory,
            },
        );
    }
    manifest::load(root, skills, skipped_root)
}
