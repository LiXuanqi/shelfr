//! End-to-end tests start with an empty home. Only the CLI creates Shelfr records.
mod common;
use common::{Sandbox, tree};
use serde_json::{Value, json};
use std::fs;

impl Sandbox {
    fn connected() -> Self {
        let sb = Self::unconfigured();
        let root = sb.source.path().to_str().unwrap();
        sb.command(&["registry", "add", root, "--as", "demo"], 0);
        sb
    }

    fn json(&self, args: &[&str]) -> Value {
        let (output, _) = self.command(&[&["--json"][..], args].concat(), 0);
        serde_json::from_str(&output).unwrap()
    }
}

#[cfg(unix)]
#[test]
fn discover_install_and_remove_a_book_with_a_shared_live_skill() {
    let sb = Sandbox::connected();
    let home = sb.home.path();
    let instructions = home.join(".codex/AGENTS.md");
    fs::create_dir(home.join(".codex")).unwrap();
    fs::write(&instructions, b"keep this\n").unwrap();

    assert_eq!(
        sb.json(&["search", "@writing"])[0]["qualified_name"],
        "demo/@writing"
    );
    let before = tree(home);
    let plan = sb.json(&["add", "demo/@writing", "unslop", "--dry-run"]);
    assert_eq!(plan["changes"].as_array().unwrap().len(), 2);
    assert_eq!(tree(home), before);
    sb.command(&["add", "demo/@writing", "unslop", "--yes"], 0);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(sb.state()).unwrap()).unwrap(),
        plan["proposed"]
    );
    for name in ["unslop", "technical-writing"] {
        assert_eq!(
            fs::read_link(sb.dest(name)).unwrap(),
            sb.source
                .path()
                .canonicalize()
                .unwrap()
                .join("skills")
                .join(name)
        );
    }
    assert_eq!(
        sb.json(&["list"])["owners"]["unslop"],
        json!(["@writing", "unslop"])
    );
    fs::write(sb.source.path().join("skills/unslop/edit"), "live").unwrap();
    assert_eq!(fs::read_to_string(sb.dest("unslop/edit")).unwrap(), "live");
    let checkout = tree(sb.source.path());
    sb.command(&["registry", "remove", "demo"], 0);
    sb.command(&["remove", "@writing", "--offline", "--yes"], 0);
    assert_eq!(sb.json(&["list"])["owners"], json!({"unslop":["unslop"]}));
    assert!(!sb.dest("technical-writing").is_symlink());
    sb.command(&["remove", "unslop", "--offline", "--yes"], 0);
    assert_eq!(fs::read_dir(sb.dest("")).unwrap().count(), 0);
    assert_eq!(tree(sb.source.path()), checkout);
    assert_eq!(fs::read(instructions).unwrap(), b"keep this\n");
}

#[test]
fn snapshot_is_independent_and_one_edited_copy_blocks_the_whole_removal() {
    let sb = Sandbox::connected();
    let source = sb.source.path().join("skills/unslop/data");
    fs::write(&source, "first").unwrap();
    let add = ["add", "--all", "--registry", "demo", "--copy", "--yes"];
    sb.command(&add, 0);
    assert!(sb.state().is_file());
    let installed = tree(sb.home.path());
    sb.command(&add, 0);
    assert_eq!(installed, tree(sb.home.path()));
    let list = sb.json(&["list"]);
    assert_eq!(list["requests"].as_array().unwrap().len(), 4);
    assert_eq!(list["copy_revisions"].as_object().unwrap().len(), 1);

    let copy = sb.dest("unslop/data");
    fs::write(&source, "second").unwrap();
    assert_eq!(fs::read_to_string(&copy).unwrap(), "first");
    fs::write(&copy, "personal edits").unwrap();
    let before = tree(sb.home.path());
    let remove = [
        "remove",
        "--yes",
        "sharpen",
        "technical-writing",
        "unslop",
        "x-mode",
    ];
    sb.command(&remove, 1);
    assert_eq!(tree(sb.home.path()), before);
    fs::write(&copy, "first").unwrap();
    sb.command(&remove, 0);
    assert_eq!(sb.json(&["list"])["installations"], json!([]));
    assert_eq!(fs::read_to_string(source).unwrap(), "second");
    assert!(!sb.home.path().join(".codex").exists());
}
