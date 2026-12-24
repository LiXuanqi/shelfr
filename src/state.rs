use crate::{
    Error, Paths,
    catalog::{entry_type, read_error},
    inventory::Inventory,
    valid_name,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Link,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Skill,
    Skillbook,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub source: PathBuf,
    pub kind: Kind,
    pub name: String,
    pub mode: Mode,
    pub members: Vec<String>,
}

impl Request {
    pub fn label(&self) -> String {
        if self.kind == Kind::Skillbook {
            format!("@{}", self.name)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installation {
    pub source: PathBuf,
    pub name: String,
    pub mode: Mode,
    pub dependencies: Vec<String>,
    pub destination: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inventory: Option<Inventory>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct State {
    pub format: u32,
    pub copy_revisions: BTreeMap<PathBuf, String>,
    pub requests: Vec<Request>,
    pub installations: Vec<Installation>,
}

impl State {
    pub fn load(paths: &Paths) -> Result<Self, Error> {
        let path = paths.storage.join("state.json");
        let invalid = |reason: String| Error::Config {
            path: path.clone(),
            reason,
        };
        let Some(ty) = entry_type(&path)? else {
            return Ok(Self {
                format: 1,
                copy_revisions: BTreeMap::new(),
                requests: vec![],
                installations: vec![],
            });
        };
        if !ty.is_file() {
            return Err(invalid("expected a regular state file".into()));
        }
        let bytes = fs::read(&path).map_err(read_error(&path))?;
        let state: Self = serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
        state.validate(paths)?;
        Ok(state)
    }

    pub(crate) fn validate(&self, paths: &Paths) -> Result<(), Error> {
        let invalid = |reason: String| Error::Config {
            path: paths.storage.join("state.json"),
            reason,
        };
        let state = self;
        if state.format != 1 {
            return Err(invalid(format!(
                "unsupported state format {}",
                state.format
            )));
        }
        let mut seen = BTreeSet::new();
        for item in &state.installations {
            if !valid_name(&item.name)
                || item.destination != paths.skills.join(&item.name)
                || !seen.insert(&item.name)
                || match item.mode {
                    Mode::Copy => {
                        item.inventory.is_none()
                            || item.target.is_some()
                            || !state.copy_revisions.contains_key(&item.source)
                    }
                    Mode::Link => item.target.is_none() || item.inventory.is_some(),
                }
            {
                return Err(invalid(format!("invalid installation for {}", item.name)));
            }
        }
        state.owners().map_err(|e| invalid(e.to_string()))?;
        Ok(())
    }

    // Reconstruct ownership from direct members and the recorded edges, even offline.
    pub fn owners(&self) -> Result<BTreeMap<String, BTreeSet<String>>, Error> {
        let owners = self.reachable()?;
        if owners.len() != self.installations.len() {
            return Err(Error::Unavailable("unowned installation record".into()));
        }
        Ok(owners)
    }

    pub(crate) fn reachable(&self) -> Result<BTreeMap<String, BTreeSet<String>>, Error> {
        let installed: BTreeMap<_, _> = self.installations.iter().map(|i| (&i.name, i)).collect();
        let mut owners = BTreeMap::<String, BTreeSet<String>>::new();
        for req in &self.requests {
            if !valid_name(&req.name)
                || req.members.is_empty()
                || (req.kind == Kind::Skill
                    && req.members.as_slice() != std::slice::from_ref(&req.name))
            {
                return Err(Error::Unavailable(format!("invalid request {}", req.name)));
            }
            let mut pending: Vec<_> = req.members.iter().collect();
            while let Some(name) = pending.pop() {
                let item = installed
                    .get(name)
                    .filter(|i| i.source == req.source && i.mode == req.mode)
                    .ok_or_else(|| {
                        Error::Unavailable(format!(
                            "missing or conflicting installation for {name}"
                        ))
                    })?;
                if owners.entry(name.clone()).or_default().insert(req.label()) {
                    pending.extend(&item.dependencies);
                }
            }
        }
        Ok(owners)
    }
}
