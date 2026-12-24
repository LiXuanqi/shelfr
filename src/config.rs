use crate::{Error, Paths, discover};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use toml_edit::{DocumentMut, Item, Table, value};

pub struct Registries {
    file: PathBuf,
    document: DocumentMut,
}

fn error(file: &Path, err: impl ToString) -> Error {
    Error::Config {
        path: file.into(),
        reason: err.to_string(),
    }
}

pub fn validate_alias(alias: &str) -> Result<(), Error> {
    if alias == "."
        || alias == ".."
        || alias.is_empty()
        || !alias
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err(Error::Input(format!(
            "invalid registry alias '{alias}': use letters, digits, dots, underscores or hyphens"
        )));
    }
    Ok(())
}

impl Registries {
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let file = paths.storage.join("config.toml");
        // Replace the target atomically without replacing a user's dotfiles symlink.
        let file = if file.is_symlink() {
            file.canonicalize().map_err(|e| error(&file, e))?
        } else {
            file
        };
        let document = match fs::read_to_string(&file) {
            Ok(text) => text.parse::<DocumentMut>().map_err(|e| error(&file, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => DocumentMut::new(),
            Err(e) => return Err(error(&file, e)),
        };
        Ok(Self { file, document })
    }

    pub fn sources(&self) -> Result<BTreeMap<String, PathBuf>, Error> {
        let mut result = BTreeMap::new();
        if let Some(item) = self.document.get("registries") {
            let table = item
                .as_table_like()
                .ok_or_else(|| error(&self.file, "expected a registries table"))?;
            for (alias, source) in table.iter() {
                validate_alias(alias).map_err(|e| error(&self.file, e))?;
                let path = source
                    .as_str()
                    .ok_or_else(|| error(&self.file, format!("expected a string for {alias}")))?;
                if !Path::new(path).is_absolute() && !path.starts_with("github:") {
                    return Err(error(
                        &self.file,
                        format!("expected an absolute path for {alias}"),
                    ));
                }
                result.insert(alias.to_owned(), PathBuf::from(path));
            }
        }
        Ok(result)
    }

    pub fn add(&mut self, path: &Path, alias: Option<&str>) -> Result<(String, PathBuf), Error> {
        if let Some(name) = alias {
            validate_alias(name)?;
        }
        let root = path.canonicalize().map_err(|source| Error::Read {
            path: path.into(),
            source,
        })?;
        let name = alias
            .or_else(|| root.file_name()?.to_str())
            .ok_or_else(|| Error::Input("provide an alias with --as".into()))?;
        validate_alias(name)?;
        let sources = self.sources()?;
        if let Some(existing) = sources.get(name)
            && existing != &root
        {
            return Err(Error::Input(format!(
                "alias '{name}' already refers to {}. Choose another with --as",
                existing.display()
            )));
        }
        if let Some((alias, _)) = sources.iter().find(|(_, source)| **source == root) {
            return Ok((alias.clone(), root));
        }
        let catalog = discover(&root)?;
        if catalog.skills.is_empty() {
            return Err(Error::Unavailable(format!(
                "no skills found in {}",
                root.display()
            )));
        }
        let text = root
            .to_str()
            .ok_or_else(|| Error::Input("registry path must be UTF-8".into()))?;
        self.document
            .entry("registries")
            .or_insert(Item::Table(Table::new()))
            .as_table_like_mut()
            .unwrap()
            .insert(name, value(text));
        self.save()?;
        Ok((name.to_owned(), root))
    }

    pub fn remove(&mut self, alias: &str) -> Result<PathBuf, Error> {
        let root = self
            .sources()?
            .remove(alias)
            .ok_or_else(|| Error::Input(format!("unknown registry '{alias}'")))?;
        self.document["registries"]
            .as_table_like_mut()
            .unwrap()
            .remove(alias);
        self.save()?;
        Ok(root)
    }

    fn save(&self) -> Result<(), Error> {
        let dir = self.file.parent().unwrap();
        let write = || -> io::Result<()> {
            fs::create_dir_all(dir)?;
            let mut temp = tempfile::NamedTempFile::new_in(dir)?;
            temp.write_all(self.document.to_string().as_bytes())?;
            temp.as_file().sync_all()?;
            temp.persist(&self.file)?;
            Ok(())
        };
        write().map_err(|e| error(&self.file, e))
    }
}
