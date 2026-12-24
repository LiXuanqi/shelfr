use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::{TempDir, tempdir};

struct Sandbox {
    home: TempDir,
    source: TempDir,
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/writing")
}

// Compare file bytes, directory presence and raw link targets, including dangling links.
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut result = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(path) = pending.pop() {
        let meta = path.symlink_metadata().unwrap();
        let bytes = if meta.is_symlink() {
            fs::read_link(&path)
                .unwrap()
                .as_os_str()
                .as_encoded_bytes()
                .to_vec()
        } else if meta.is_dir() {
            pending.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            Vec::new()
        } else {
            fs::read(&path).unwrap()
        };
        result.insert(path, bytes);
    }
    result
}

impl Sandbox {
    fn new() -> Self {
        let home = tempdir().unwrap();
        let source = tempdir().unwrap();
        let root = fixture();
        for (file, data) in tree(&root) {
            let path = source.path().join(file.strip_prefix(&root).unwrap());
            if file.is_dir() {
                fs::create_dir_all(path).unwrap()
            } else {
                fs::write(path, data).unwrap()
            }
        }
        fs::create_dir(home.path().join(".shelfr")).unwrap();
        let sb = Self { home, source };
        sb.configure(false);
        sb
    }
    fn configure(&self, multiple: bool) {
        let mut text = format!(
            "[registries]\ndev={:?}\n",
            self.source.path().canonicalize().unwrap()
        );
        if multiple {
            text += &format!("other={:?}\n", fixture().canonicalize().unwrap());
        }
        fs::write(self.home.path().join(".shelfr/config.toml"), text).unwrap();
    }
    fn state(&self) -> PathBuf {
        self.home.path().join(".shelfr/state.json")
    }
    fn dest(&self, name: &str) -> PathBuf {
        self.home.path().join(".agents/skills").join(name)
    }
    fn run(&self, args: &[&str], code: i32) -> (String, String) {
        let before = (tree(self.home.path()), tree(self.source.path()));
        let result = self.command(&[&["add", "--dry-run"][..], args].concat(), code);
        assert_eq!(before, (tree(self.home.path()), tree(self.source.path())));
        result
    }
    fn command(&self, args: &[&str], code: i32) -> (String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_shelfr"))
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .current_dir(self.home.path())
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}: {stdout} {stderr}");
        (stdout, stderr)
    }
    fn plan(&self, args: &[&str], code: i32) -> Value {
        let mut flags = vec!["--json"];
        flags.extend_from_slice(args);
        serde_json::from_str(&self.run(&flags, code).0).unwrap()
    }
}

#[test]
fn named_requests_keep_shared_owners_and_never_write() {
    let sb = Sandbox::new();
    let plan = sb.plan(&["dev/@writing", "unslop", "x-mode", "unslop"], 0);
    assert_eq!(plan["proposed"]["requests"].as_array().unwrap().len(), 3);
    assert_eq!(plan["proposed"]["copy_revisions"], json!({}));
    assert_eq!(plan["changes"].as_array().unwrap().len(), 3);
    assert_eq!(
        plan["changes"][1]["owners"],
        json!(["@writing", "unslop", "x-mode"])
    );
    assert_eq!(
        plan["changes"][2]["dependencies"],
        json!(["unslop", "technical-writing"])
    );
    assert_eq!(plan["changes"][0]["mode"], "link");
    assert_eq!(plan["changes"][0]["action"], "add");
    assert!(!sb.dest("").exists());
    assert!(!sb.state().exists());
    let text = sb.run(&["@writing"], 0).0;
    assert!(
        text.contains("@writing") && text.contains("Link") && text.contains("technical-writing")
    );
}

#[test]
fn snapshot_selects_only_skills_and_requires_unambiguous_source() {
    let sb = Sandbox::new();
    let plan = sb.plan(&["--all"], 0);
    let requests = plan["proposed"]["requests"].as_array().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(requests.iter().all(|r| r["kind"] == "skill"));
    sb.configure(true);
    sb.run(&["--all"], 2);
    sb.run(&["unslop"], 2);
    sb.run(&["dev/unslop", "other/unslop"], 1);
    sb.run(&["--all", "--registry", "dev"], 0);
}

#[test]
fn filtered_copy_inventory_and_source_revision_are_stable() {
    let sb = Sandbox::new();
    let skill = sb.source.path().join("skills/unslop");
    let first = sb.plan(&["--copy", "@writing"], 0);
    let revisions = &first["proposed"]["copy_revisions"];
    assert_eq!(revisions.as_object().unwrap().len(), 1);
    fs::write(skill.join(".ENV.local"), "secret").unwrap();
    let next = sb.plan(&["--copy", "@writing"], 0);
    assert_eq!(&next["proposed"]["copy_revisions"], revisions);
    let preview = &next["changes"][1];
    assert_eq!(preview["excluded"], json!([".ENV.local"]));
    assert_eq!(
        preview["inventory"]["SKILL.md"]["sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    assert_eq!(preview["inventory"].as_object().unwrap().len(), 1);
    assert!(!next.to_string().contains("secret"));
    fs::write(
        sb.source.path().join("skills/sharpen/file"),
        "change outside selection",
    )
    .unwrap();
    assert_ne!(
        &sb.plan(&["--copy", "@writing"], 0)["proposed"]["copy_revisions"],
        revisions
    );
}

#[test]
fn root_warning_and_copy_exclusions() {
    let sb = Sandbox::new();
    let root = sb.source.path();
    fs::remove_dir_all(root.join("skills")).unwrap();
    fs::remove_dir_all(root.join("skillbooks")).unwrap();
    fs::write(root.join("registry.toml"), "format=1\nname='demo'").unwrap();
    fs::write(
        root.join("SKILL.md"),
        "---\nname: solo\ndescription: A skill\n---\n",
    )
    .unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    fs::create_dir(root.join("refs")).unwrap();
    fs::write(root.join("refs/.env"), "sensitive").unwrap();
    assert!(sb.run(&["solo"], 0).0.contains("entire checkout"));
    let plan = sb.plan(&["solo", "--copy"], 0);
    let row = &plan["changes"][0];
    assert_eq!(row["excluded"].as_array().unwrap().len(), 3);
    assert!(row["inventory"].get("refs").is_some());
}

#[test]
fn adoption_requires_an_exact_inventory_even_with_yes() {
    let sb = Sandbox::new();
    let dest = sb.dest("unslop");
    fs::create_dir_all(&dest).unwrap();
    fs::copy(
        sb.source.path().join("skills/unslop/SKILL.md"),
        dest.join("SKILL.md"),
    )
    .unwrap();
    let plan = sb.plan(&["unslop", "--copy"], 0);
    assert_eq!(plan["changes"][0]["action"], "adopt");
    fs::write(dest.join(".env"), "extra").unwrap();
    let blocked = sb.plan(&["@writing", "--copy", "--adopt", "--yes"], 1);
    assert_eq!(blocked["blocked"], true);
    assert!(
        blocked["changes"][1]["reason"]
            .as_str()
            .unwrap()
            .contains(".env")
    );
    assert!(!sb.state().exists());
}

#[cfg(unix)]
#[test]
fn only_expected_links_are_candidates_and_unsafe_parents_are_rejected() {
    use std::os::unix::fs::symlink;
    let sb = Sandbox::new();
    let dest = sb.dest("unslop");
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    for (target, expected) in [
        ("unslop", "adopt"),
        ("x-mode", "blocked"),
        ("missing", "blocked"),
    ] {
        symlink(sb.source.path().join("skills").join(target), &dest).unwrap();
        let code = if expected == "adopt" { 0 } else { 1 };
        assert_eq!(sb.plan(&["unslop"], code)["changes"][0]["action"], expected);
        fs::remove_file(&dest).unwrap();
    }
    fs::remove_dir(dest.parent().unwrap()).unwrap();
    symlink(sb.source.path(), dest.parent().unwrap()).unwrap();
    assert!(sb.run(&["unslop"], 1).1.contains("unsafe destination"));
}

#[test]
fn existing_subscription_survives_all_and_copy_edits_block_replacement() {
    let sb = Sandbox::new();
    let plan = sb.plan(&["@writing", "--copy"], 0);
    for name in ["unslop", "technical-writing"] {
        let dest = sb.dest(name);
        fs::create_dir_all(&dest).unwrap();
        fs::copy(
            sb.source.path().join("skills").join(name).join("SKILL.md"),
            dest.join("SKILL.md"),
        )
        .unwrap();
    }
    fs::write(sb.state(), serde_json::to_vec(&plan["proposed"]).unwrap()).unwrap();
    let next = sb.plan(&["--all", "--copy"], 0);
    assert_eq!(next["proposed"]["requests"].as_array().unwrap().len(), 5);
    assert_eq!(next["changes"][2]["action"], "unchanged");
    assert_eq!(
        next["changes"][2]["owners"],
        json!(["@writing", "unslop", "x-mode"])
    );
    sb.run(&["unslop", "--link"], 1);
    fs::write(sb.source.path().join("skills/unslop/new"), "new").unwrap();
    assert_eq!(
        sb.plan(&["sharpen", "--copy"], 0)["changes"][2]["action"],
        "replace"
    );
    fs::write(sb.dest("unslop/SKILL.md"), "edited").unwrap();
    assert_eq!(
        sb.plan(&["sharpen", "--copy"], 1)["changes"][2]["action"],
        "blocked"
    );
}

#[test]
fn malformed_state_never_counts_as_an_empty_installation() {
    let sb = Sandbox::new();
    fs::write(sb.state(), "{}").unwrap();
    assert!(sb.run(&["--all"], 1).1.contains("state.json"));
}

#[cfg(unix)]
#[test]
fn relative_adoption_targets_are_resolved_from_the_destination() {
    use std::os::unix::fs::symlink;
    let sb = Sandbox::new();
    let dest = sb.dest("unslop");
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    symlink(sb.source.path(), sb.home.path().join("checkout")).unwrap();
    let target = "../../checkout/skills/unslop";
    symlink(target, &dest).unwrap();
    let plan = sb.plan(&["unslop"], 0);
    assert_eq!(plan["changes"][0]["target"], target);
    assert_eq!(plan["changes"][0]["action"], "adopt");
    fs::write(sb.state(), serde_json::to_vec(&plan["proposed"]).unwrap()).unwrap();
    let repeated = sb.plan(&["unslop"], 0);
    assert_eq!(repeated["changes"][0]["action"], "unchanged");
}

#[test]
fn independent_sources_cannot_share_a_destination() {
    let sb = Sandbox::new();
    sb.configure(true);
    let plan = sb.plan(&["dev/unslop", "other/unslop"], 1);
    assert_eq!(plan["blocked"], true);
    assert!(
        plan["error"]
            .as_str()
            .unwrap()
            .contains("conflict for unslop")
    );
}

#[cfg(unix)]
#[test]
fn live_links_share_ownership_and_remove_offline() {
    let sb = Sandbox::new();
    let skill = sb.source.path().join("skills/unslop");
    let instructions = sb.home.path().join("AGENTS.md");
    fs::write(&instructions, "personal instructions").unwrap();
    let add = ["add", "dev/@writing", "unslop", "--yes"];
    sb.command(&add, 0);
    let before = tree(sb.home.path());
    sb.command(&add, 0);
    assert_eq!(before, tree(sb.home.path()));
    assert_eq!(
        fs::read_link(sb.dest("unslop")).unwrap(),
        skill.canonicalize().unwrap()
    );
    fs::write(skill.join("note"), "live edit").unwrap();
    assert_eq!(
        fs::read_to_string(sb.dest("unslop/note")).unwrap(),
        "live edit"
    );
    let listed: Value =
        serde_json::from_str(&sb.command(&["list", "--offline", "--json"], 0).0).unwrap();
    assert_eq!(listed["owners"]["unslop"], json!(["@writing", "unslop"]));
    sb.command(&["registry", "remove", "dev"], 0);
    let before = tree(sb.home.path());
    sb.command(&["remove", "@writing", "--dry-run"], 0);
    sb.command(&["remove", "@writing"], 2);
    assert_eq!(before, tree(sb.home.path()));
    let checkout = tree(sb.source.path());
    let output = sb
        .command(&["remove", "@writing", "--offline", "--yes"], 0)
        .0;
    assert!(output.contains("Owners: unslop"));
    assert!(sb.dest("unslop").is_symlink());
    assert!(!sb.dest("technical-writing").is_symlink());
    sb.command(&["remove", "unslop", "--yes"], 0);
    assert!(!sb.dest("unslop").is_symlink());
    assert_eq!(checkout, tree(sb.source.path()));
    assert_eq!(
        fs::read_to_string(instructions).unwrap(),
        "personal instructions"
    );
}

#[cfg(unix)]
#[test]
fn remove_dangling_links_only_when_recorded_target_matches() {
    let sb = Sandbox::new();
    sb.command(&["add", "@writing", "x-mode", "--yes"], 0);
    let root = sb.source.path();
    fs::rename(root.join("skills"), root.join("moved")).unwrap();
    sb.command(&["remove", "@writing", "--yes"], 0);
    assert!(sb.dest("unslop").is_symlink());
    let link = sb.dest("unslop");
    let target = fs::read_link(&link).unwrap();
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(root.join("other"), &link).unwrap();
    let before = tree(sb.home.path());
    sb.command(&["remove", "x-mode", "--yes"], 1);
    assert_eq!(before, tree(sb.home.path()));
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(target, &link).unwrap();
    sb.command(&["remove", "x-mode", "--yes"], 0);
    assert!(!link.is_symlink());
    assert!(root.join("moved/unslop/SKILL.md").exists());
}

#[test]
fn copied_snapshot_is_independent_and_protects_user_edits() {
    let sb = Sandbox::new();
    let src = sb.source.path().join("skills/unslop");
    fs::create_dir(src.join("refs")).unwrap();
    fs::write(src.join("refs/data"), "one").unwrap();
    fs::write(src.join(".env"), "private").unwrap();
    sb.command(&["add", "--copy", "--all", "--yes", "--json"], 0);
    let file = sb.dest("unslop/refs/data");
    assert!(!sb.dest("unslop/.env").exists());
    fs::write(src.join("refs/data"), "two").unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "one");
    sb.command(&["add", "sharpen", "--copy", "--yes"], 0);
    assert_eq!(fs::read_to_string(&file).unwrap(), "two");
    assert!(sb.command(&["list"], 0).0.contains("Copy revision"));
    fs::write(&file, "edited").unwrap();
    let before = tree(sb.home.path());
    sb.command(&["remove", "unslop", "x-mode", "--yes"], 1);
    assert_eq!(before, tree(sb.home.path()));
}

#[test]
fn read_only_commands_leave_interrupted_work_alone() {
    let sb = Sandbox::new();
    let dir = sb.home.path().join(".shelfr/transactions");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("current.json"), "{").unwrap();
    let before = tree(sb.home.path());
    sb.command(&["list"], 0);
    sb.run(&["unslop"], 0);
    assert_eq!(before, tree(sb.home.path()));
    assert!(
        sb.command(&["add", "unslop", "--yes"], 1)
            .1
            .contains("invalid journal")
    );
    assert!(!sb.state().exists());
    assert!(!sb.dest("unslop").exists());
}

#[cfg(unix)]
#[test]
fn mixed_link_adoption_requires_consent_and_preserves_raw_link_and_external_records() {
    use std::os::unix::fs::{MetadataExt, symlink};
    let sb = Sandbox::new();
    let dest = sb.dest("unslop");
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    symlink(sb.source.path(), sb.home.path().join("checkout")).unwrap();
    let raw = "../../checkout/skills/unslop";
    symlink(raw, &dest).unwrap();
    let inode = dest.symlink_metadata().unwrap().ino();
    let lock = sb.home.path().join(".agents/.skill-lock.json");
    let external = r#"{"skills":{"unslop":{"source":"other"}}}"#;
    fs::write(&lock, external).unwrap();
    let plan = sb.plan(&["@writing", "--adopt", "--yes"], 0);
    assert!(plan["warnings"].to_string().contains(".skill-lock.json"));
    for flags in ["--yes", "--adopt"] {
        sb.command(&["add", "@writing", flags], 2);
        assert!(!sb.state().exists());
        assert!(!sb.dest("technical-writing").is_symlink());
    }
    let output = sb.command(&["add", "@writing", "--adopt", "--yes"], 0).0;
    assert!(output.contains("Eligible for adoption"));
    assert_eq!(dest.symlink_metadata().unwrap().ino(), inode);
    assert_eq!(fs::read_link(&dest).unwrap().as_os_str(), raw);
    assert!(sb.dest("technical-writing").is_symlink());
    let state: Value = serde_json::from_slice(&fs::read(sb.state()).unwrap()).unwrap();
    assert_eq!(state, plan["proposed"]);
    sb.command(&["remove", "@writing", "--yes"], 0);
    assert!(!dest.is_symlink());
    assert_eq!(fs::read_to_string(lock).unwrap(), external);
    assert!(sb.source.path().join("skills/unslop/SKILL.md").exists());
}

#[test]
fn adoption_only_records_the_reviewed_copy_and_dependencies() {
    let sb = Sandbox::new();
    let add = ["add", "--copy", "x-mode", "--yes"];
    sb.command(&add, 0);
    let state = fs::read(sb.state()).unwrap();
    fs::remove_file(sb.state()).unwrap();
    let skills = sb.dest("");
    let before = tree(&skills);
    #[cfg(unix)]
    let inodes = || {
        use std::os::unix::fs::MetadataExt;
        before
            .keys()
            .map(|p| p.symlink_metadata().unwrap().ino())
            .collect::<Vec<_>>()
    };
    #[cfg(unix)]
    let original = inodes();
    let plan = sb.plan(&["x-mode", "--copy"], 0);
    assert_eq!(plan["changes"].as_array().unwrap().len(), 3);
    assert!(
        plan["changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["action"] == "adopt")
    );
    let output = sb
        .command(
            &["add", "--copy", "x-mode", "--adopt", "--yes", "--json"],
            0,
        )
        .0;
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), plan);
    assert_eq!(fs::read(sb.state()).unwrap(), state);
    assert_eq!(tree(&skills), before);
    #[cfg(unix)]
    assert_eq!(original, inodes());
}

#[cfg(unix)]
#[test]
fn one_conflict_blocks_adoption_and_new_installs() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    for case in [
        "wrong",
        "dangling",
        "extra",
        "edited",
        "missing",
        "nested",
        "mode",
        "executable",
    ] {
        let sb = Sandbox::new();
        let dest = sb.dest("unslop");
        let source = sb.source.path().join("skills/unslop");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        let mut args = vec!["add", "--all", "--adopt", "--yes"];
        if matches!(case, "wrong" | "dangling" | "mode") {
            let target = match case {
                "wrong" => "x-mode",
                "dangling" => "gone",
                _ => "unslop",
            };
            symlink(sb.source.path().join("skills").join(target), &dest).unwrap();
            if case == "mode" {
                args.push("--copy");
            }
        } else {
            args.push("--copy");
            fs::create_dir(&dest).unwrap();
            let file = dest.join("SKILL.md");
            fs::copy(source.join("SKILL.md"), &file).unwrap();
            match case {
                "extra" => fs::write(dest.join(".env"), "extra").unwrap(),
                "edited" => fs::write(file, "changed").unwrap(),
                "missing" => fs::remove_file(file).unwrap(),
                "nested" => symlink(&source, dest.join("extra")).unwrap(),
                "executable" => {
                    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap()
                }
                _ => unreachable!(),
            }
        }
        let before = tree(&sb.dest(""));
        sb.command(&args, 1);
        assert_eq!(before, tree(&sb.dest("")));
        assert!(!sb.state().exists());
    }
}
