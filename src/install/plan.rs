use super::resolve::{Review, Selection};
use crate::{
    Error, Paths,
    catalog::{entry_type, read_error},
    inventory::inventory,
    state::{Installation, Mode, State},
};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Add,
    Unchanged,
    Adopt,
    Replace,
    Remove,
    Blocked,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Change {
    pub action: Action,
    // Path equality normalizes separators and ".". Freeze the actual link text as well.
    #[serde(skip)]
    pub(super) adopted_link: Option<(std::ffi::OsString, PathBuf)>,
    #[serde(flatten)]
    pub installation: Installation,
    pub owners: BTreeSet<String>,
    pub previous_owners: BTreeSet<String>,
    pub excluded: Vec<PathBuf>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Plan {
    pub blocked: bool,
    pub changes: Vec<Change>,
    pub warnings: Vec<String>,
    pub proposed: State,
    #[serde(skip)]
    pub(super) before: State,
}

pub(super) fn check_parents(skills: &Path) -> Result<(), Error> {
    for parent in skills.parent().into_iter().chain([skills]) {
        if let Some(kind) = entry_type(parent)?
            && !kind.is_dir()
        {
            return Err(Error::Unavailable(format!(
                "unsafe destination parent {}: expected a real directory",
                parent.display()
            )));
        }
    }
    Ok(())
}

fn classify(
    old: Option<&Installation>,
    new: Option<&Installation>,
    removing: bool,
    adopted_link: &mut Option<(std::ffi::OsString, PathBuf)>,
) -> Result<Action, Error> {
    let expected = old
        .or(new)
        .expect("affected path has a prior or proposed installation");
    let path = &expected.destination;
    let Some(kind) = entry_type(path)? else {
        return if old.is_some() {
            Err(Error::Unavailable("managed destination missing".into()))
        } else {
            Ok(Action::Add)
        };
    };
    match expected.mode {
        Mode::Link if kind.is_symlink() => {
            let target = expected.target.as_ref().unwrap();
            let actual = fs::read_link(path).map_err(read_error(path))?;
            if removing && actual.as_os_str() == target.as_os_str() {
                return Ok(if new.is_none() {
                    Action::Remove
                } else {
                    Action::Unchanged
                });
            }
            // Relative symlinks resolve from the link's parent, not the CLI working directory.
            let intended = path.parent().unwrap().join(target);
            let resolved = path.canonicalize().map_err(read_error(path))?;
            if (old.is_some() && actual.as_os_str() != target.as_os_str())
                || resolved != intended.canonicalize().map_err(read_error(&intended))?
            {
                return Err(Error::Unavailable(format!(
                    "link points elsewhere: {}",
                    actual.display()
                )));
            }
            if old.is_none() {
                *adopted_link = Some((actual.into_os_string(), resolved));
            }
        }
        Mode::Copy if kind.is_dir() => {
            let (actual, _) = inventory(path, false, false)?;
            let wanted = expected.inventory.as_ref().unwrap();
            if actual != *wanted {
                let differences = actual
                    .keys()
                    .chain(wanted.keys())
                    .filter(|k| actual.get(*k) != wanted.get(*k))
                    .map(|k| k.display().to_string())
                    .collect::<BTreeSet<_>>();
                return Err(Error::Unavailable(format!(
                    "copy differs: {}",
                    differences.into_iter().collect::<Vec<_>>().join(", ")
                )));
            }
        }
        _ => {
            return Err(Error::Unavailable(
                "destination type conflicts with requested mode".into(),
            ));
        }
    }
    Ok(match (old, new) {
        (None, _) => Action::Adopt,
        (_, None) => Action::Remove,
        (Some(a), Some(b)) if a.inventory != b.inventory || a.target != b.target => Action::Replace,
        _ => Action::Unchanged,
    })
}

/// Compare one proposed graph to the observed home. No state, lock or journal writes.
pub fn preview(paths: &Paths, selections: Vec<Selection>) -> Result<Plan, Error> {
    check_parents(&paths.skills)?;
    let before = State::load(paths)?;
    let mut proposed = before.clone();
    let mut review = Review::default();
    for selection in selections {
        selection.merge(paths, &mut proposed, &mut review)?;
    }
    compare(paths, before, proposed, review, false)
}

/// Use recorded edges, including those from disconnected sources. No source reads.
pub fn removal(paths: &Paths, items: &[String]) -> Result<Plan, Error> {
    check_parents(&paths.skills)?;
    let before = State::load(paths)?;
    let mut proposed = before.clone();
    let mut review = Review::default();
    let previous = before.owners()?;
    for item in items.iter().collect::<BTreeSet<_>>() {
        let (qualifier, label) = item
            .rsplit_once('/')
            .map_or((None, item.as_str()), |(a, b)| (Some(a), b));
        let source = if let Some(alias) = qualifier {
            if Path::new(alias).is_absolute() {
                Some(PathBuf::from(alias))
            } else {
                Some(
                    crate::Registries::load(paths)?
                        .sources()?
                        .remove(alias)
                        .ok_or_else(|| Error::Input(format!("unknown registry '{alias}'")))?,
                )
            }
        } else {
            None
        };
        let matches = |path: &Path| source.as_deref().is_none_or(|s| s == path);
        let mut requests = before
            .requests
            .iter()
            .filter(|r| matches(&r.source) && r.label() == label);
        let Some(request) = requests.next() else {
            if let Some(skill) = before
                .installations
                .iter()
                .find(|i| matches(&i.source) && i.name == label)
            {
                review.affected.insert(skill.name.clone());
                review.warnings.push(format!(
                    "{label} is only required by other requests. No individual request to remove."
                ));
                continue;
            }
            return Err(Error::Input(format!("no installed request for '{item}'")));
        };
        if requests.next().is_some() {
            return Err(Error::Input(format!(
                "ambiguous request '{item}', qualify with a registry alias or source path"
            )));
        }
        proposed.requests.retain(|r| r != request);
        for i in &before.installations {
            if i.source == request.source && previous[&i.name].contains(label) {
                review.affected.insert(i.name.clone());
            }
        }
    }
    let remaining = proposed.reachable()?;
    proposed
        .installations
        .retain(|i| remaining.contains_key(&i.name));
    proposed.copy_revisions.retain(|root, _| {
        proposed
            .installations
            .iter()
            .any(|i| i.source == *root && i.mode == Mode::Copy)
    });
    compare(paths, before, proposed, review, true)
}

fn compare(
    paths: &Paths,
    before: State,
    proposed: State,
    mut review: Review,
    removing: bool,
) -> Result<Plan, Error> {
    let previous = before.owners()?;
    let owners = proposed.owners()?;
    let mut plan = Plan {
        blocked: false,
        changes: vec![],
        warnings: review.warnings,
        proposed,
        before,
    };
    for name in review.affected {
        let old = plan.before.installations.iter().find(|i| i.name == name);
        let new = plan.proposed.installations.iter().find(|i| i.name == name);
        let mut installation = new.or(old).unwrap().clone();
        let mut adopted_link = None;
        let (action, reason) = match classify(old, new, removing, &mut adopted_link) {
            Ok(Action::Adopt) => {
                if let Some((raw, _)) = &adopted_link {
                    installation.target = Some(PathBuf::from(raw));
                    plan.proposed
                        .installations
                        .iter_mut()
                        .find(|i| i.name == name)
                        .unwrap()
                        .target = installation.target.clone();
                }
                (
                    Action::Adopt,
                    Some("matching unmanaged entry, explicit adoption required".into()),
                )
            }
            Ok(action) => (action, None),
            Err(e) => {
                plan.blocked = true;
                (Action::Blocked, Some(e.to_string()))
            }
        };
        plan.changes.push(Change {
            installation,
            action,
            adopted_link,
            reason,
            owners: owners.get(&name).cloned().unwrap_or_default(),
            previous_owners: previous.get(&name).cloned().unwrap_or_default(),
            excluded: review.exclusions.remove(&name).unwrap_or_default(),
        });
    }
    if plan.adoptions().next().is_some() {
        plan.warnings.push("Adoption gives Shelfr control of future updates and removal. Other managers' records will remain unchanged.".into());
        let lock = paths.skills.parent().unwrap().join(".skill-lock.json");
        if entry_type(&lock)?.is_some_and(|t| t.is_file()) {
            let data = fs::read(&lock).map_err(read_error(&lock))?;
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&data) {
                let names: Vec<_> = plan
                    .adoptions()
                    .map(|c| c.installation.name.as_str())
                    .filter(|n| value["skills"].get(*n).is_some())
                    .collect();
                if !names.is_empty() {
                    plan.warnings.push(format!(
                        "Another skill manager lists {} in {}. Check for conflicting updates.",
                        names.join(", "),
                        lock.display()
                    ));
                }
            }
        }
    }
    Ok(plan)
}

impl Plan {
    pub fn adoptions(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|c| c.action == Action::Adopt)
    }
}
