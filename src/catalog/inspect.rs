use super::{Catalog, read_error};
use crate::Error;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub members: Vec<String>,
    pub dependencies: BTreeMap<String, Vec<String>>,
    pub reasons: BTreeMap<String, Vec<String>>,
    pub files: Vec<PathBuf>,
    pub excluded: Vec<PathBuf>,
    pub instructions: Option<String>,
    pub license: Option<String>,
}

impl Catalog {
    pub fn entries(&self) -> impl Iterator<Item = (String, &str)> {
        self.books
            .values()
            .map(|b| (format!("@{}", b.name), b.description.as_str()))
            .chain(
                self.skills
                    .values()
                    .map(|s| (s.name.clone(), s.description.as_str())),
            )
    }

    pub fn description(&self, item: &str) -> Option<&str> {
        if let Some(name) = item.strip_prefix('@') {
            self.books.get(name).map(|book| book.description.as_str())
        } else {
            self.skills
                .get(item)
                .map(|skill| skill.description.as_str())
        }
    }

    pub fn inspect(&self, root: &Path, item: &str) -> Result<Inspection, Error> {
        let missing = || Error::Unavailable(format!("unknown item '{item}'"));
        let (members, license, instructions) = if let Some(name) = item.strip_prefix('@') {
            let book = self.books.get(name).ok_or_else(missing)?;
            (book.skills.clone(), book.license.clone(), None)
        } else {
            let skill = self.skills.get(item).ok_or_else(missing)?;
            let file = root.join(&skill.directory).join("SKILL.md");
            let text = fs::read_to_string(&file).map_err(read_error(&file))?;
            (Vec::new(), skill.license.clone(), Some(text))
        };
        let mut info = Inspection {
            members,
            license: license.or_else(|| self.license.clone()),
            instructions,
            dependencies: BTreeMap::new(),
            reasons: BTreeMap::new(),
            files: Vec::new(),
            excluded: Vec::new(),
        };
        let mut pending = if info.members.is_empty() {
            vec![item.to_owned()]
        } else {
            for member in &info.members {
                info.reasons
                    .insert(member.clone(), vec![format!("member of {item}")]);
            }
            info.members.clone()
        };
        let mut visited = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !visited.insert(name.clone()) {
                continue;
            }
            let directory = &self.skills[&name].directory;
            let listing = crate::inventory::listing(
                &root.join(directory),
                directory.as_os_str().is_empty(),
                true,
            )?;
            info.files
                .extend(listing.files.into_iter().map(|p| directory.join(p)));
            info.excluded
                .extend(listing.excluded.into_iter().map(|p| directory.join(p)));
            if let Some(deps) = self.dependencies.get(&name) {
                for dep in deps {
                    info.reasons
                        .entry(dep.clone())
                        .or_default()
                        .push(format!("required by {name}"));
                    pending.push(dep.clone());
                }
                info.dependencies.insert(name, deps.clone());
            }
        }
        info.files.sort();
        info.excluded.sort();
        Ok(info)
    }
}
