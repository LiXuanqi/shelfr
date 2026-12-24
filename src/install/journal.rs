//! A single writer owns one active journal. A rename's two endpoints record
//! progress even when the process stops immediately after the rename.
use super::plan::check_parents;
use crate::{
    Error, Paths,
    catalog::entry_type,
    inventory::inventory,
    state::{Installation, Mode, State},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) type Result<T> = std::result::Result<T, Error>;
pub(super) fn failure(message: impl ToString) -> Error {
    Error::Unavailable(message.to_string())
}
pub(super) fn io<T>(path: &Path, result: std::io::Result<T>) -> Result<T> {
    result.map_err(|err| failure(format!("{}: {err}", path.display())))
}

pub(super) fn directory(path: &Path) -> Result<()> {
    match entry_type(path)? {
        Some(kind) if kind.is_dir() => Ok(()),
        None => io(path, fs::create_dir(path)),
        _ => Err(failure(format!(
            "expected a real directory at {}",
            path.display()
        ))),
    }
}

pub(super) fn sync(path: &Path) -> Result<()> {
    #[cfg(unix)]
    io(path, fs::File::open(path).and_then(|f| f.sync_all()))?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap();
    let mut temp = io(parent, tempfile::NamedTempFile::new_in(parent))?;
    io(path, temp.write_all(bytes))?;
    io(path, temp.as_file().sync_all())?;
    temp.persist(path)
        .map_err(|e| failure(format!("{}: {e}", path.display())))?;
    sync(parent)
}

pub(super) fn move_entry(from: &Path, to: &Path) -> Result<()> {
    if entry_type(to)?.is_some() {
        return Err(failure(format!("unexpected entry at {}", to.display())));
    }
    io(from, fs::rename(from, to))?;
    sync(from.parent().unwrap())?;
    sync(to.parent().unwrap())
}

pub(super) fn verify(path: &Path, item: &Installation) -> Result<()> {
    let kind = entry_type(path)?;
    let matches = match item.mode {
        Mode::Link => {
            kind.is_some_and(|t| t.is_symlink())
                && io(path, fs::read_link(path))?.as_os_str()
                    == item.target.as_ref().unwrap().as_os_str()
        }
        Mode::Copy => {
            kind.is_some_and(|t| t.is_dir())
                && inventory(path, false, false)?.0 == *item.inventory.as_ref().unwrap()
        }
    };
    if matches {
        Ok(())
    } else {
        Err(failure(format!(
            "unexpected contents at {}",
            path.display()
        )))
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Phase {
    Pending,
    Committed,
    Restored,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    phase: Phase,
    workspace: PathBuf,
    prior: Option<String>,
    after: State,
    names: Vec<String>,
    #[serde(default)]
    adopted: Vec<String>,
}

fn state_text(paths: &Paths) -> Result<Option<String>> {
    let file = paths.storage.join("state.json");
    match entry_type(&file)? {
        Some(t) if t.is_file() => io(&file, fs::read_to_string(&file)).map(Some),
        None => Ok(None),
        _ => Err(failure("state.json is not a regular file")),
    }
}

pub(super) fn location(paths: &Paths) -> PathBuf {
    paths.storage.join("transactions/current.json")
}

impl Journal {
    pub fn new(
        paths: &Paths,
        workspace: PathBuf,
        after: State,
        names: Vec<String>,
        adopted: Vec<String>,
    ) -> Result<Self> {
        Ok(Self {
            phase: Phase::Pending,
            workspace,
            prior: state_text(paths)?,
            after,
            names,
            adopted,
        })
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        atomic(
            &location(paths),
            &serde_json::to_vec(self).map_err(failure)?,
        )
    }

    pub fn write_state(&self, paths: &Paths) -> Result<()> {
        atomic(
            &paths.storage.join("state.json"),
            &serde_json::to_vec_pretty(&self.after).map_err(failure)?,
        )
    }

    pub fn commit(&mut self, paths: &Paths) -> Result<()> {
        self.phase = Phase::Committed;
        self.save(paths)
    }

    fn finish(&mut self, paths: &Paths) -> Result<()> {
        check_parents(&paths.skills)?;
        self.after.validate(paths)?;
        let prior: Option<State> = self
            .prior
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(failure)?;
        if let Some(state) = &prior {
            state.validate(paths)?;
        }
        let current = state_text(paths)?;
        let is_old = current == self.prior;
        let is_new = current.as_deref()
            == Some(&serde_json::to_string_pretty(&self.after).map_err(failure)?);
        if !(match self.phase {
            Phase::Pending => is_old || is_new,
            Phase::Committed => is_new,
            Phase::Restored => is_old,
        }) {
            return Err(failure("state.json changed outside this transaction"));
        }
        let dir = &self.workspace;
        if dir.parent() != paths.skills.parent()
            || !dir
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(".shelfr-"))
            || entry_type(dir)?.is_some_and(|ty| !ty.is_dir())
        {
            return Err(failure("invalid transaction workspace"));
        }
        // An incomplete list must never turn a partial rollback into a successful one.
        let before = prior
            .as_ref()
            .map_or(&[][..], |s| s.installations.as_slice());
        fn files(items: &[Installation]) -> std::collections::BTreeMap<&String, &Installation> {
            items.iter().map(|i| (&i.name, i)).collect()
        }
        let old_files = files(before);
        let new_files = files(&self.after.installations);
        let changes: BTreeSet<_> = old_files
            .keys()
            .chain(new_files.keys())
            .copied()
            .filter(|name| match (old_files.get(*name), new_files.get(*name)) {
                (Some(old), Some(new)) => {
                    old.target != new.target || old.inventory != new.inventory
                }
                _ => true,
            })
            .collect();
        if changes.len() != self.names.len() + self.adopted.len()
            || changes != self.names.iter().chain(&self.adopted).collect()
        {
            return Err(failure("incomplete transaction entry list"));
        }
        // Adopted paths have no staged or backup endpoints. Only committed state owns them.
        for name in &self.adopted {
            if old_files.contains_key(name) {
                return Err(failure("invalid adoption in transaction"));
            }
            let item = new_files[name];
            if self.phase == Phase::Committed {
                verify(&item.destination, item)?;
            }
        }
        if entry_type(dir)?.is_some() {
            let expected: BTreeSet<_> = self
                .names
                .iter()
                .flat_map(|n| [dir.join(format!("old-{n}")), dir.join(format!("new-{n}"))])
                .collect();
            for entry in io(dir, fs::read_dir(dir))? {
                let path = io(dir, entry)?.path();
                if !expected.contains(&path) {
                    return Err(failure(format!(
                        "unexpected workspace entry {}",
                        path.display()
                    )));
                }
            }
        }
        let mut undo = Vec::new();
        let mut cleanup = Vec::new();
        // Check *every* affected entry before moving anything during recovery.
        for name in &self.names {
            if !crate::valid_name(name) {
                return Err(failure("invalid journal entry"));
            }
            let dest = paths.skills.join(name);
            let backup = dir.join(format!("old-{name}"));
            let staged = dir.join(format!("new-{name}"));
            let old = prior
                .as_ref()
                .and_then(|s| s.installations.iter().find(|i| i.name == *name));
            let new = self.after.installations.iter().find(|i| i.name == *name);
            let saved = entry_type(&backup)?.is_some();
            let waiting = entry_type(&staged)?.is_some();
            let live = entry_type(&dest)?.is_some();
            if saved {
                verify(&backup, old.ok_or_else(|| failure("unexpected backup"))?)?;
            }
            if waiting {
                verify(
                    &staged,
                    new.ok_or_else(|| failure("unexpected staged entry"))?,
                )?;
            }
            match self.phase {
                Phase::Pending => {
                    // A prior destination is either still in place or in its backup.
                    // A new entry is either still staged or was published.
                    let old_live = old.is_some() && !saved;
                    let new_live = new.is_some() && !waiting;
                    if (old_live && new_live) || live != (old_live || new_live) {
                        return Err(failure(format!(
                            "cannot establish prior contents of {}",
                            dest.display()
                        )));
                    }
                    if old_live {
                        verify(&dest, old.unwrap())?;
                    }
                    if new_live {
                        verify(&dest, new.unwrap())?;
                        undo.push((dest.clone(), staged.clone()));
                    }
                    if saved {
                        undo.push((backup.clone(), dest));
                    }
                    if new.is_some() {
                        cleanup.push(staged);
                    }
                }
                Phase::Committed | Phase::Restored => {
                    let committed = self.phase == Phase::Committed;
                    let expected = if committed { new } else { old };
                    if live != expected.is_some() || (committed && waiting) || (!committed && saved)
                    {
                        return Err(failure(format!("unexpected transaction entry for {name}")));
                    }
                    if let Some(item) = expected {
                        verify(&dest, item)?;
                    }
                    if saved {
                        cleanup.push(backup);
                    }
                    if waiting {
                        cleanup.push(staged);
                    }
                }
            }
        }
        if self.phase == Phase::Pending {
            for (from, to) in undo {
                move_entry(&from, &to)?;
            }
            if !is_old {
                let file = paths.storage.join("state.json");
                if let Some(text) = &self.prior {
                    atomic(&file, text.as_bytes())?;
                } else {
                    io(&file, fs::remove_file(&file))?;
                    sync(&paths.storage)?;
                }
            }
            self.phase = Phase::Restored;
            self.save(paths)?;
        }
        for path in cleanup {
            if path.is_symlink() {
                #[cfg(windows)]
                io(&path, fs::remove_dir(&path))?;
                #[cfg(not(windows))]
                io(&path, fs::remove_file(&path))?;
            } else {
                io(&path, fs::remove_dir_all(&path))?;
            }
        }
        if entry_type(dir)?.is_some() {
            io(dir, fs::remove_dir(dir))?;
            sync(dir.parent().unwrap())?;
        }
        let file = location(paths);
        io(&file, fs::remove_file(&file))?;
        sync(file.parent().unwrap())
    }
}

pub(super) fn finish(paths: &Paths) -> Result<Option<String>> {
    let file = location(paths);
    let Some(ty) = entry_type(&file)? else {
        return Ok(None);
    };
    if !ty.is_file() {
        return Err(failure("expected a regular transaction journal"));
    }
    let mut journal: Journal =
        serde_json::from_slice(&io(&file, fs::read(&file))?).map_err(|e| {
            failure(format!(
                "invalid journal {}: {e}. Preserve the journal and backups for manual review",
                file.display()
            ))
        })?;
    let committed = journal.phase == Phase::Committed;
    let action = if committed {
        "finished committed installation cleanup"
    } else {
        "restored the previous installation"
    };
    let affected = journal
        .names
        .iter()
        .chain(&journal.adopted)
        .map(|name| paths.skills.join(name).display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    journal.finish(paths).map_err(|e|{
        let status=if committed {"installation committed, cleanup incomplete"}else{"recovery stopped"};
        failure(format!("{status}: {e}. Inspect {affected}, {} and {} before retrying. Preserve backups and reconcile unexpected changes manually.",file.display(),journal.workspace.display()))
    })?;
    Ok(Some(format!("{action} ({affected})")))
}
