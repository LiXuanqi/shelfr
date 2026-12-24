use super::{
    Action, Plan,
    journal::{self, Journal, Result, directory, failure, io, move_entry, sync, verify},
};
use crate::{
    Paths,
    catalog::entry_type,
    inventory::Fingerprint,
    state::{Installation, Mode, State},
};
use std::{
    fs::{self, File},
    path::Path,
};

fn lock(paths: &Paths) -> Result<File> {
    directory(&paths.storage)?;
    let locks = paths.storage.join("locks");
    directory(&locks)?;
    let file = locks.join("install.lock");
    if entry_type(&file)?.is_some_and(|t| !t.is_file()) {
        return Err(failure("invalid writer lock"));
    }
    let lock = io(
        &file,
        File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&file),
    )?;
    lock.try_lock()
        .map_err(|e| failure(format!("cannot acquire installation lock: {e}")))?;
    directory(&paths.storage.join("transactions"))?;
    sync(&paths.storage)?;
    Ok(lock)
}

/// Only invoke before planning a mutation. Read-only commands never repair state.
pub fn recover(paths: &Paths) -> Result<Option<String>> {
    let _guard = lock(paths)?;
    journal::finish(paths)
}

fn stage(item: &Installation, path: &Path) -> Result<()> {
    match item.mode {
        Mode::Link => {
            let target = item.target.as_ref().unwrap();
            #[cfg(unix)]
            let link = std::os::unix::fs::symlink(target, path);
            #[cfg(windows)]
            let link = std::os::windows::fs::symlink_dir(target, path);
            link.map_err(|e| {
                failure(format!(
                    "cannot link {}: {e}. Retry with --copy",
                    target.display()
                ))
            })?;
        }
        Mode::Copy => {
            let catalog = crate::discover(&item.source)?;
            let skill = catalog
                .skills
                .get(&item.name)
                .ok_or_else(|| failure("source skill disappeared"))?;
            let source = item.source.join(&skill.directory);
            directory(path)?;
            let mut dirs = vec![path.to_owned()];
            for (relative, kind) in item.inventory.as_ref().unwrap() {
                if relative
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                {
                    return Err(failure("invalid inventory path"));
                }
                let to = path.join(relative);
                let from = source.join(relative);
                match kind {
                    Fingerprint::Directory => {
                        directory(&to)?;
                        dirs.push(to);
                    }
                    Fingerprint::File { .. } => {
                        if !entry_type(&from)?.is_some_and(|t| t.is_file()) {
                            return Err(failure(format!("source changed: {}", from.display())));
                        }
                        io(&from, fs::copy(&from, &to))?;
                        io(&to, File::open(&to).and_then(|f| f.sync_all()))?;
                    }
                }
            }
            for dir in dirs.iter().rev() {
                sync(dir)?;
            }
        }
    }
    verify(path, item)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Adoption {
    Deny,
    Allow,
}

/// Rebuild the plan without prompting under the lock. A different plan needs fresh consent.
pub fn apply(
    paths: &Paths,
    approved: &Plan,
    adoption: Adoption,
    rebuild: impl FnOnce() -> Result<Plan>,
) -> Result<()> {
    let _guard = lock(paths)?;
    if entry_type(&journal::location(paths))?.is_some() {
        return Err(failure(
            "interrupted transaction detected. Retry to recover and review again",
        ));
    }
    let plan = rebuild()?;
    if plan != *approved {
        return Err(failure(
            "installation plan changed. Review the new plan before retrying",
        ));
    }
    if plan.blocked {
        return Err(failure("cannot apply a blocked plan"));
    }
    if adoption == Adoption::Deny && plan.adoptions().next().is_some() {
        return Err(crate::Error::Input(
            "explicit adoption consent required".into(),
        ));
    }
    if plan.before == plan.proposed {
        return Ok(());
    }
    transact(paths, &plan, |_| Ok(()))
}

// The checkpoint callback allows tests to simulate I/O failures and process interruption.
fn transact(
    paths: &Paths,
    plan: &Plan,
    mut checkpoint: impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    let parent = paths.skills.parent().unwrap();
    directory(parent)?;
    directory(&paths.skills)?;
    let workspace = io(
        parent,
        tempfile::Builder::new()
            .prefix(".shelfr-")
            .tempdir_in(parent),
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if io(parent, parent.metadata())?.dev() != io(&paths.skills, paths.skills.metadata())?.dev()
        {
            return Err(failure("cannot stage on the destination filesystem"));
        }
    }
    let edits: Vec<_> = plan
        .changes
        .iter()
        .filter(|c| matches!(c.action, Action::Add | Action::Replace | Action::Remove))
        .collect();
    for change in &edits {
        let item = &change.installation;
        if change.action != Action::Remove {
            stage(item, &workspace.path().join(format!("new-{}", item.name)))?;
        }
    }
    sync(workspace.path())?;
    sync(parent)?;
    if State::load(paths)? != plan.before {
        return Err(failure("state changed while staging"));
    }
    let names = edits.iter().map(|c| c.installation.name.clone()).collect();
    let adopted = plan
        .adoptions()
        .map(|c| c.installation.name.clone())
        .collect();
    let mut record = Journal::new(
        paths,
        workspace.path().into(),
        plan.proposed.clone(),
        names,
        adopted,
    )?;
    if let Err(err) = record.save(paths) {
        if journal::location(paths).exists() {
            let _ = workspace.keep();
        }
        return Err(err);
    }
    let workspace = workspace.keep();
    let result = (|| {
        checkpoint("prepared")?;
        for change in edits {
            let item = &change.installation;
            if change.action != Action::Add {
                let old = plan
                    .before
                    .installations
                    .iter()
                    .find(|i| i.name == item.name)
                    .unwrap();
                verify(&old.destination, old)?;
                checkpoint("before backup")?;
                move_entry(
                    &old.destination,
                    &workspace.join(format!("old-{}", item.name)),
                )?;
                checkpoint("after backup")?;
            }
            if change.action != Action::Remove {
                checkpoint("before publish")?;
                move_entry(
                    &workspace.join(format!("new-{}", item.name)),
                    &item.destination,
                )?;
                checkpoint("after publish")?;
            }
        }
        checkpoint("before state")?;
        // Adoption only transfers ownership. Recheck after staging and publishing other entries.
        for change in plan.adoptions() {
            let item = &change.installation;
            verify(&item.destination, item)?;
            if let Some((_, expected)) = &change.adopted_link
                && io(&item.destination, item.destination.canonicalize())? != *expected
            {
                return Err(failure(format!(
                    "adoption target changed: {}",
                    item.destination.display()
                )));
            }
        }
        record.write_state(paths)?;
        checkpoint("after state")?;
        record.commit(paths)?;
        checkpoint("committed")
    })();
    // The durable marker, not the last syscall result, determines the recovery direction.
    journal::finish(paths)?;
    result
}

#[cfg(test)]
mod tests;
