use super::{Catalog, Skill, entry_type, read_error, valid_name};
use crate::Error;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
};

#[derive(Deserialize)]
struct Registry {
    format: u32,
    name: String,
    #[serde(rename = "author")]
    _author: Option<String>,
    #[serde(rename = "description")]
    _description: Option<String>,
    license: Option<String>,
    #[serde(default)]
    dependencies: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct Skillbook {
    format: u32,
    pub name: String,
    pub description: String,
    pub author: Option<String>,
    pub license: Option<String>,
    pub skills: Vec<String>,
}

fn invalid(path: &Path, reason: impl Into<String>) -> Error {
    Error::Manifest {
        path: path.into(),
        reason: reason.into(),
    }
}

fn parse<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    const LIMIT: u64 = 256 * 1024;
    let mut contents = String::new();
    fs::File::open(path)
        .map_err(read_error(path))?
        .take(LIMIT + 1)
        .read_to_string(&mut contents)
        .map_err(read_error(path))?;
    if contents.len() as u64 > LIMIT {
        return Err(invalid(path, "manifest exceeds 256 KiB"));
    }
    toml::from_str(&contents).map_err(|e| invalid(path, e.to_string()))
}

fn check(path: &Path, format: u32, name: &str) -> Result<(), Error> {
    if format != 1 {
        return Err(invalid(
            path,
            format!("unsupported format {format}, expected 1"),
        ));
    }
    if !valid_name(name) {
        return Err(invalid(path, format!("invalid name '{name}'")));
    }
    Ok(())
}

fn references(
    path: &Path,
    owner: &str,
    items: &[String],
    skills: &BTreeMap<String, Skill>,
) -> Result<(), Error> {
    let mut seen = BTreeSet::new();
    for item in items {
        if !skills.contains_key(item) {
            return Err(invalid(
                path,
                format!("{owner} refers to unknown skill '{item}'"),
            ));
        }
        if !seen.insert(item) {
            return Err(invalid(path, format!("{owner} repeats '{item}'")));
        }
    }
    Ok(())
}

// Iterative DFS keeps even a long dependency chain off the call stack.
fn check_cycles(path: &Path, graph: &BTreeMap<String, Vec<String>>) -> Result<(), Error> {
    let mut done = BTreeSet::new();
    let mut active = BTreeSet::new();
    let mut chain = Vec::new();
    for root in graph.keys() {
        let mut stack = vec![(root.as_str(), false)];
        while let Some((name, leaving)) = stack.pop() {
            if leaving {
                chain.pop();
                active.remove(name);
                done.insert(name);
            } else if !done.contains(name) {
                chain.push(name);
                if !active.insert(name) {
                    return Err(invalid(
                        path,
                        format!("dependency cycle: {}", chain.join(" -> ")),
                    ));
                }
                stack.push((name, true));
                if let Some(deps) = graph.get(name) {
                    stack.extend(deps.iter().rev().map(|dep| (dep.as_str(), false)));
                }
            }
        }
    }
    Ok(())
}

pub(super) fn load(
    root: &Path,
    skills: BTreeMap<String, Skill>,
    skipped_root: bool,
) -> Result<Catalog, Error> {
    let path = root.join("registry.toml");
    let mut catalog = Catalog {
        skills,
        skipped_root,
        books: BTreeMap::new(),
        dependencies: BTreeMap::new(),
        license: None,
    };
    if let Some(kind) = entry_type(&path)? {
        if !kind.is_file() {
            return Err(invalid(&path, "expected a regular file"));
        }
        let registry: Registry = parse(&path)?;
        check(&path, registry.format, &registry.name)?;
        for (name, dependencies) in &registry.dependencies {
            if !catalog.skills.contains_key(name) {
                return Err(invalid(&path, format!("unknown dependency owner '{name}'")));
            }
            references(&path, name, dependencies, &catalog.skills)?;
        }
        check_cycles(&path, &registry.dependencies)?;
        catalog.dependencies = registry.dependencies;
        catalog.license = registry.license;
    }
    let directory = root.join("skillbooks");
    if let Some(kind) = entry_type(&directory)? {
        if kind.is_symlink() {
            return Ok(catalog);
        }
        if !kind.is_dir() {
            return Err(invalid(&directory, "expected a skillbooks directory"));
        }
        let mut paths = fs::read_dir(&directory)
            .map_err(read_error(&directory))?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(read_error(&directory))?;
        paths.sort();
        for path in paths {
            if path.extension().is_none_or(|ext| ext != "toml")
                || !entry_type(&path)?.is_some_and(|ty| ty.is_file())
            {
                continue;
            }
            let book: Skillbook = parse(&path)?;
            check(&path, book.format, &book.name)?;
            if path.file_stem() != Some(book.name.as_ref()) {
                return Err(invalid(&path, "book name must match file stem"));
            }
            if book.skills.is_empty() || book.description.trim().is_empty() {
                return Err(invalid(
                    &path,
                    "book requires a description and at least one skill",
                ));
            }
            references(&path, &book.name, &book.skills, &catalog.skills)?;
            catalog.books.insert(book.name.clone(), book);
        }
    }
    Ok(catalog)
}
