use super::*;
use crate::install::{Selection, preview, removal};
use tempfile::TempDir;

struct Fixture {
    home: TempDir,
    paths: Paths,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let paths = Paths::for_home(home.path());
        let fixture = Self { home, paths };
        fixture.change("first");
        assert!(recover(&fixture.paths).unwrap().is_none());
        fixture
    }

    fn change(&self, content: &str) {
        for name in ["alpha", "beta"] {
            let root = self.home.path().join(name);
            fs::create_dir_all(root.join("assets")).unwrap();
            fs::write(
                root.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: example\n---\n"),
            )
            .unwrap();
            fs::write(root.join("assets/data"), content).unwrap();
        }
    }

    fn plan(&self) -> Result<Plan> {
        let selections = ["alpha", "beta"].map(|name| {
            let source = self.home.path().join(name);
            Selection {
                catalog: crate::discover(&source).unwrap(),
                source,
                mode: Mode::Copy,
                items: [name.into()].into(),
            }
        });
        preview(&self.paths, selections.into())
    }

    fn upgrade(&self) -> Plan {
        apply(&self.paths, &self.plan().unwrap(), Adoption::Deny, || {
            self.plan()
        })
        .unwrap();
        self.change("second");
        let plan = self.plan().unwrap();
        assert!(plan.changes.iter().all(|c| c.action == Action::Replace));
        plan
    }

    fn interrupt(&self, plan: &Plan, point: &str) {
        let result = std::panic::catch_unwind(|| {
            transact(&self.paths, plan, |at| {
                assert_ne!(at, point, "simulated interruption");
                Ok(())
            })
        });
        assert!(result.is_err());
        assert!(journal::location(&self.paths).exists());
    }

    fn check(&self, state: &State) {
        assert_eq!(&State::load(&self.paths).unwrap(), state);
        assert_eq!(
            fs::read_dir(&self.paths.skills).unwrap().count(),
            state.installations.len()
        );
        for item in &state.installations {
            verify(&item.destination, item).unwrap();
        }
        assert!(!journal::location(&self.paths).exists());
        assert_eq!(
            fs::read_dir(self.paths.skills.parent().unwrap())
                .unwrap()
                .count(),
            1
        );
    }
}

#[test]
fn failures_across_two_registries_preserve_all_or_none() {
    for operation in ["add", "replace", "remove"] {
        let fixture = Fixture::new();
        let paths = &fixture.paths;
        let plan = match operation {
            "add" => fixture.plan().unwrap(),
            "replace" => fixture.upgrade(),
            _ => {
                apply(paths, &fixture.plan().unwrap(), Adoption::Deny, || {
                    fixture.plan()
                })
                .unwrap();
                removal(paths, &["alpha".into(), "beta".into()]).unwrap()
            }
        };
        let file = paths.storage.join("state.json");
        let prior = fs::read(&file).ok();
        let mut steps = vec!["prepared"];
        for _ in 0..2 {
            if operation != "add" {
                steps.extend(["before backup", "after backup"]);
            }
            if operation != "remove" {
                steps.extend(["before publish", "after publish"]);
            }
        }
        steps.extend(["before state", "after state", "committed"]);
        for stop in 0..steps.len() {
            let mut index = 0;
            let err = transact(paths, &plan, |point| {
                assert_eq!(point, steps[index]);
                if index == stop {
                    return Err(failure("injected"));
                }
                index += 1;
                Ok(())
            })
            .unwrap_err();
            assert!(err.to_string().contains("injected"), "{err}");
            if steps[stop] == "committed" {
                fixture.check(&plan.proposed);
            } else {
                fixture.check(&plan.before);
                assert_eq!(fs::read(&file).ok(), prior);
            }
        }
    }
}

#[test]
fn recovery_obeys_marker_and_reads_do_not_repair() {
    for point in [
        "after backup",
        "after publish",
        "before state",
        "after state",
        "committed",
    ] {
        let fixture = Fixture::new();
        let plan = fixture.upgrade();
        fixture.interrupt(&plan, point);
        let paths = &fixture.paths;
        let _ = fixture.plan().unwrap();
        assert!(apply(paths, &plan, Adoption::Deny, || fixture.plan()).is_err());
        assert!(recover(paths).unwrap().is_some());
        fixture.check(if point == "committed" {
            &plan.proposed
        } else {
            &plan.before
        });
        assert!(recover(paths).unwrap().is_none());
    }
}

#[test]
fn unexpected_edits_preserve_both_backups_and_block_recovery() {
    for point in ["after state", "committed"] {
        let fixture = Fixture::new();
        let plan = fixture.upgrade();
        fixture.interrupt(&plan, point);
        let paths = &fixture.paths;
        let file = journal::location(paths);
        let record = fs::read(&file).unwrap();
        let data: serde_json::Value = serde_json::from_slice(&record).unwrap();
        let dir = Path::new(data["workspace"].as_str().unwrap());
        fs::write(paths.skills.join("beta/assets/data"), "edited").unwrap();
        assert!(recover(paths).unwrap_err().to_string().contains("manually"));
        assert_eq!(fs::read(file).unwrap(), record);
        for name in ["alpha", "beta"] {
            assert_eq!(
                fs::read_to_string(dir.join(format!("old-{name}/assets/data"))).unwrap(),
                "first"
            );
        }
        assert_eq!(
            fs::read_to_string(paths.skills.join("alpha/assets/data")).unwrap(),
            "second"
        );
    }
}

#[test]
fn lock_and_changed_approval_prevent_writes() {
    let fixture = Fixture::new();
    let paths = &fixture.paths;
    let plan = fixture.plan().unwrap();
    let guard = lock(paths).unwrap();
    assert!(recover(paths).is_err());
    drop(guard);
    fixture.change("second");
    assert!(
        apply(paths, &plan, Adoption::Deny, || fixture.plan())
            .unwrap_err()
            .to_string()
            .contains("plan changed")
    );
    assert!(!paths.skills.exists());
    assert!(!paths.storage.join("state.json").exists());
}

#[test]
fn cleanup_resumes_only_with_complete_evidence() {
    let fixture = Fixture::new();
    let plan = fixture.upgrade();
    fixture.interrupt(&plan, "committed");
    let paths = &fixture.paths;
    let file = journal::location(paths);
    let record = fs::read(&file).unwrap();
    let mut data: serde_json::Value = serde_json::from_slice(&record).unwrap();
    data["names"] = serde_json::json!(["alpha"]);
    fs::write(&file, serde_json::to_vec(&data).unwrap()).unwrap();
    assert!(recover(paths).is_err());
    fs::write(&file, record).unwrap();
    let dir = Path::new(data["workspace"].as_str().unwrap());
    fs::write(dir.join("unknown"), "user file").unwrap();
    assert!(recover(paths).is_err());
    assert!(dir.join("old-alpha").exists());
    assert!(dir.join("old-beta").exists());
    fs::remove_file(dir.join("unknown")).unwrap();
    // Simulate a stop after cleaning just the first verified backup.
    fs::remove_dir_all(dir.join("old-alpha")).unwrap();
    assert!(recover(paths).unwrap().unwrap().contains("committed"));
    fixture.check(&plan.proposed);
}

#[test]
fn mixed_adoption_survives_rollback_and_interrupted_cleanup() {
    for point in ["after publish", "after state", "committed"] {
        let fixture = Fixture::new();
        let paths = &fixture.paths;
        fs::create_dir_all(&paths.skills).unwrap();
        let alpha = paths.skills.join("alpha");
        stage(&fixture.plan().unwrap().changes[0].installation, &alpha).unwrap();
        let plan = fixture.plan().unwrap();
        assert_eq!(plan.adoptions().count(), 1);
        assert!(apply(paths, &plan, Adoption::Deny, || fixture.plan()).is_err());
        fixture.interrupt(&plan, point);
        let entry = &plan.adoptions().next().unwrap().installation;
        verify(&alpha, entry).unwrap();
        let file = journal::location(paths);
        let data: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        let dir = Path::new(data["workspace"].as_str().unwrap());
        assert!(!dir.join("old-alpha").exists() && !dir.join("new-alpha").exists());
        assert!(recover(paths).unwrap().is_some());
        verify(&alpha, entry).unwrap();
        if point == "committed" {
            fixture.check(&plan.proposed);
        } else {
            assert!(!paths.skills.join("beta").exists());
            assert!(!paths.storage.join("state.json").exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn changed_link_text_or_target_requires_fresh_consent() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let paths = &fixture.paths;
    fs::create_dir_all(&paths.skills).unwrap();
    let dest = paths.skills.join("alpha");
    let source = fixture.home.path().join("alpha");
    let build = || {
        preview(
            paths,
            vec![Selection {
                catalog: crate::discover(&source).unwrap(),
                source: source.clone(),
                mode: Mode::Link,
                items: ["alpha".into()].into(),
            }],
        )
    };
    symlink(&source, &dest).unwrap();
    let plan = build().unwrap();
    for target in [source.join("."), fixture.home.path().join("beta")] {
        fs::remove_file(&dest).unwrap();
        symlink(&target, &dest).unwrap();
        assert!(apply(paths, &plan, Adoption::Allow, build).is_err());
        assert_eq!(
            fs::read_link(&dest).unwrap().as_os_str(),
            target.as_os_str()
        );
        assert!(!paths.storage.join("state.json").exists());
    }
}

#[test]
fn competing_writer_cannot_apply_during_adoption() {
    let fixture = Fixture::new();
    let paths = &fixture.paths;
    fs::create_dir_all(&paths.skills).unwrap();
    stage(
        &fixture.plan().unwrap().changes[0].installation,
        &paths.skills.join("alpha"),
    )
    .unwrap();
    let plan = fixture.plan().unwrap();
    apply(paths, &plan, Adoption::Allow, || {
        std::thread::scope(|scope| {
            let other = scope.spawn(|| apply(paths, &plan, Adoption::Allow, || fixture.plan()));
            assert!(
                other
                    .join()
                    .unwrap()
                    .unwrap_err()
                    .to_string()
                    .contains("lock")
            );
        });
        fixture.plan()
    })
    .unwrap();
    fixture.check(&plan.proposed);
}
