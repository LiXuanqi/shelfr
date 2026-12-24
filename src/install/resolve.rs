use crate::{
    Catalog, Error, Paths,
    inventory::{self, Snapshot},
    state::{Installation, Kind, Mode, Request, State},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub struct Selection {
    pub source: PathBuf,
    pub catalog: Catalog,
    pub items: BTreeSet<String>,
    pub mode: Mode,
}

#[derive(Default)]
pub(super) struct Review {
    pub affected: BTreeSet<String>,
    pub exclusions: BTreeMap<String, Vec<PathBuf>>,
    pub warnings: Vec<String>,
}

impl Selection {
    pub(super) fn merge(
        mut self,
        paths: &Paths,
        state: &mut State,
        review: &mut Review,
    ) -> Result<(), Error> {
        let root = &self.source;
        let catalog = &self.catalog;
        if self.items.is_empty() {
            return Err(Error::Unavailable(format!(
                "no skills in {}",
                root.display()
            )));
        }
        let snapshot = if self.mode == Mode::Copy {
            let snapshot = Snapshot::read(root, catalog)?;
            if let Some(previous) = state.copy_revisions.get(root)
                && previous != &snapshot.revision
            {
                // A local digest cannot restore an old checkout. Re-resolve every copy
                // together, leaving independent live subscriptions untouched.
                review.warnings.push(format!(
                    "Registry upgrade {}: {} -> {}",
                    root.display(),
                    previous,
                    snapshot.revision
                ));
                state.requests.retain(|r| {
                    if r.source == *root && r.mode == Mode::Copy {
                        self.items.insert(r.label());
                        false
                    } else {
                        true
                    }
                });
                state.installations.retain(|i| {
                    if i.source == *root && i.mode == Mode::Copy {
                        review.affected.insert(i.name.clone());
                        false
                    } else {
                        true
                    }
                });
            }
            state
                .copy_revisions
                .insert(root.clone(), snapshot.revision.clone());
            Some(snapshot)
        } else {
            None
        };

        let mut pending = vec![];
        for item in self.items {
            let (kind, name, members) = if let Some(name) = item.strip_prefix('@') {
                let book = catalog
                    .books
                    .get(name)
                    .ok_or_else(|| Error::Unavailable(format!("missing book {item}")))?;
                (Kind::Skillbook, name.to_owned(), book.skills.clone())
            } else {
                (Kind::Skill, item.clone(), vec![item.clone()])
            };
            if let Some(old) = state
                .requests
                .iter()
                .find(|r| r.source == *root && r.label() == item)
            {
                if old.mode != self.mode {
                    return Err(Error::Unavailable(format!(
                        "mode conflict for {item}: already requested as {:?}",
                        old.mode
                    )));
                }
                pending.extend(old.members.clone());
                continue;
            }
            pending.extend(members.clone());
            state.requests.push(Request {
                source: root.clone(),
                kind,
                name,
                mode: self.mode,
                members,
            });
        }
        let mut seen = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            review.affected.insert(name.clone());
            if let Some(existing) = state.installations.iter().find(|i| i.name == name) {
                if existing.source != *root || existing.mode != self.mode {
                    return Err(Error::Unavailable(format!(
                        "conflict for {name}: {} ({:?}) and {} ({:?})",
                        existing.source.display(),
                        existing.mode,
                        root.display(),
                        self.mode
                    )));
                }
                // An add never silently updates a linked book or dependency graph.
                pending.extend(existing.dependencies.clone());
                continue;
            }
            let skill = catalog.skills.get(&name).ok_or_else(|| {
                Error::Unavailable(format!("missing skill {name} in {}", root.display()))
            })?;
            let source = if skill.directory.as_os_str().is_empty() {
                root.clone()
            } else {
                root.join(&skill.directory)
            };
            let destination = paths.skills.join(&name);
            check_overlap(&source, &paths.skills)?;
            let dependencies = catalog.dependencies.get(&name).cloned().unwrap_or_default();
            pending.extend(dependencies.clone());
            let (inventory, target) = if let Some(snapshot) = &snapshot {
                let (files, excluded) = &snapshot.skills[&name];
                review.exclusions.insert(name.clone(), excluded.clone());
                (Some(files.clone()), None)
            } else {
                // Do not descend into repository internals just to preview a live link.
                inventory::listing(&source, skill.directory.as_os_str().is_empty(), true)?;
                if skill.directory.as_os_str().is_empty() {
                    review.warnings.push(format!("Linking {} exposes the entire checkout, including Git metadata and environment files. Use --copy for a filtered installation.",root.display()));
                }
                (None, Some(source))
            };
            state.installations.push(Installation {
                source: root.clone(),
                name,
                mode: self.mode,
                dependencies,
                destination,
                target,
                inventory,
            });
        }
        Ok(())
    }
}

fn check_overlap(source: &Path, destination: &Path) -> Result<(), Error> {
    if source.starts_with(destination) || destination.starts_with(source) {
        return Err(Error::Unavailable(format!(
            "source {} overlaps installation directory {}",
            source.display(),
            destination.display()
        )));
    }
    Ok(())
}
