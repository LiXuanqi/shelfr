use serde_json::{Value, json};
use shelfr::{Error, discover};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn run(home: &TempDir, args: &[&str], code: i32) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_shelfr"))
        .args(args)
        .current_dir(home.path())
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?}: {stdout} {stderr}");
    assert!(!home.path().join(".agents").exists());
    (stdout, stderr)
}

fn json_result(home: &TempDir, args: &[&str]) -> Value {
    let mut flags = vec!["--json"];
    flags.extend_from_slice(args);
    let (out, err) = run(home, &flags, 0);
    assert!(err.is_empty(), "{err}");
    serde_json::from_str(&out).unwrap()
}

fn connect(home: &TempDir, name: &str, alias: &str) {
    let path = fixture(name);
    let response = json_result(
        home,
        &["registry", "add", path.to_str().unwrap(), "--as", alias],
    );
    assert_eq!(response["alias"], alias);
    assert_eq!(response["source"], json!(path.canonicalize().unwrap()));
}

#[test]
fn catalog_lifecycle_preserves_config_and_checkout() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".shelfr/config.toml");
    assert_eq!(json_result(&home, &["registry", "list"]), json!([]));
    assert!(!config.exists());
    fs::create_dir(config.parent().unwrap()).unwrap();
    let preferences = "# keep this\n[preferences]\ncolor = true\n";
    fs::write(&config, preferences).unwrap();
    connect(&home, "xstack", "demo");
    let saved = fs::read_to_string(&config).unwrap();
    assert!(saved.contains(preferences));
    connect(&home, "xstack", "demo");
    assert_eq!(saved, fs::read_to_string(&config).unwrap());
    let rows = json_result(&home, &["search"]);
    assert_eq!(rows.as_array().unwrap().len(), 4);
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .all(|row| row["kind"] == "skill")
    );
    assert_eq!(
        json_result(&home, &["registry", "list"])[0]["skillbooks"],
        0
    );
    let path = fixture("writing");
    for alias in ["demo", "bad/name", "@book", "..", ""] {
        run(
            &home,
            &["registry", "add", path.to_str().unwrap(), "--as", alias],
            2,
        );
    }
    assert_eq!(saved, fs::read_to_string(&config).unwrap());
    run(&home, &["registry", "remove", "demo"], 0);
    assert_eq!(json_result(&home, &["search"]), json!([]));
    assert!(fs::read_to_string(config).unwrap().contains(preferences));
}

#[test]
fn books_and_router_explain_distinct_reasons() {
    let home = tempfile::tempdir().unwrap();
    connect(&home, "writing", "dev");
    let book = json_result(&home, &["show", "@writing"]);
    assert_eq!(book["members"], json!(["unslop", "technical-writing"]));
    assert_eq!(book["reasons"]["unslop"], json!(["member of @writing"]));
    assert_eq!(book["files"].as_array().unwrap().len(), 2);
    let router = json_result(&home, &["show", "dev/x-mode"]);
    assert_eq!(router["dependencies"]["x-mode"], book["members"]);
    assert_eq!(router["reasons"]["unslop"], json!(["required by x-mode"]));
    assert_eq!(router["files"].as_array().unwrap().len(), 3);
    assert!(router["instructions"].as_str().unwrap().contains("x-mode"));
    assert_eq!(
        json_result(&home, &["search", "PROSE"])[0]["qualified_name"],
        "dev/@writing"
    );
    assert!(
        run(&home, &["show", "dev/@writing"], 0)
            .0
            .contains("member of @writing")
    );
    assert!(
        run(&home, &["search", "unslop"], 0)
            .0
            .contains("dev/unslop")
    );
}

#[test]
fn ambiguous_references_require_a_choice() {
    let home = tempfile::tempdir().unwrap();
    connect(&home, "writing", "a");
    connect(&home, "xstack", "b");
    let (out, err) = run(&home, &["show", "unslop", "--json"], 2);
    assert!(out.is_empty() && err.contains("a/unslop") && err.contains("b/unslop"));
    assert_eq!(
        json_result(&home, &["show", "b/unslop"])["qualified_name"],
        "b/unslop"
    );
    run(&home, &["show", "a/no-such-skill"], 1);
    run(&home, &["show", "a/@"], 2);
    run(&home, &["show", "unknown/unslop"], 2);
}

fn registry() -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["a", "b", "c"] {
        let dir = tmp.path().join("skills").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: test\n---\n"),
        )
        .unwrap();
    }
    fs::create_dir(tmp.path().join("skillbooks")).unwrap();
    tmp
}

#[test]
fn malformed_declarations_cannot_be_registered() {
    let tmp = registry();
    let home = tempfile::tempdir().unwrap();
    let manifest = tmp.path().join("registry.toml");
    for bad in [
        "format=2\nname='test'",
        "format=1\nname='Bad Name'",
        "format=1\nname='test'\n[dependencies]\na=['missing']",
        "format=1\nname='test'\n[dependencies]\nmissing=['a']",
        "format=1\nname='test'\n[dependencies]\na=['b','b']",
        "format=1\nname='test'\n[dependencies]\na=['b']\nb=['c']\nc=['a']",
    ] {
        fs::write(&manifest, bad).unwrap();
        let err = discover(tmp.path()).unwrap_err();
        assert!(matches!(err, Error::Manifest { .. }));
        if bad.ends_with("c=['a']") {
            assert!(err.to_string().contains("a -> b -> c -> a"));
        }
    }
    run(
        &home,
        &[
            "registry",
            "add",
            tmp.path().to_str().unwrap(),
            "--as",
            "bad",
        ],
        1,
    );
    assert!(!home.path().join(".shelfr").exists());
    fs::remove_file(manifest).unwrap();
    let book = tmp.path().join("skillbooks/example.toml");
    for bad in ["[]", "['missing']", "['a','a']", "['@book']", "[1]"] {
        fs::write(
            &book,
            format!("format=1\nname='example'\ndescription='test'\nskills={bad}"),
        )
        .unwrap();
        assert!(
            discover(tmp.path())
                .unwrap_err()
                .to_string()
                .contains("example.toml")
        );
    }
}

#[test]
fn transitive_members_are_deduplicated_without_losing_owners() {
    let tmp = registry();
    fs::write(
        tmp.path().join("registry.toml"),
        "format=1\nname='test'\n[dependencies]\na=['b','c']\nb=['c']",
    )
    .unwrap();
    let details = discover(tmp.path())
        .unwrap()
        .inspect(tmp.path(), "a")
        .unwrap();
    assert_eq!(details.files.len(), 3);
    assert_eq!(details.reasons["c"], ["required by a", "required by b"]);
}

#[test]
fn stale_source_reports_diagnostics_and_can_be_disconnected() {
    let home = tempfile::tempdir().unwrap();
    let tmp = registry();
    run(
        &home,
        &[
            "registry",
            "add",
            tmp.path().to_str().unwrap(),
            "--as",
            "gone",
        ],
        0,
    );
    drop(tmp);
    let (out, err) = run(&home, &["search", "--json"], 1);
    assert!(err.contains("gone"));
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), json!([]));
    run(&home, &["registry", "remove", "gone"], 0);
}

#[test]
fn aliases_keep_the_resolved_path_and_reject_invalid_config() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("dev");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("SKILL.md"),
        "---\nname: sample\ndescription: skill\n---\n",
    )
    .unwrap();
    run(&home, &["registry", "add", "./dev"], 0);
    run(&home, &["registry", "add", "./dev/."], 0);
    let rows = json_result(&home, &["registry", "list"]);
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["alias"], "dev");
    assert_eq!(rows[0]["source"], json!(root.canonicalize().unwrap()));
    let config = home.path().join(".shelfr/config.toml");
    for broken in ["[registries", "registries = 1", "[registries]\ntest = 1"] {
        fs::write(&config, broken).unwrap();
        run(&home, &["registry", "add", "./dev"], 1);
        assert_eq!(fs::read_to_string(&config).unwrap(), broken);
    }
}

#[cfg(unix)]
#[test]
fn linked_config_preserves_link_and_settings() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".shelfr/config.toml");
    let target = home.path().join("dotfiles.toml");
    fs::create_dir(config.parent().unwrap()).unwrap();
    fs::write(&target, "# user preference\ncolor = true\n").unwrap();
    std::os::unix::fs::symlink(&target, &config).unwrap();
    connect(&home, "writing", "dev");
    assert!(config.is_symlink());
    let data = fs::read_to_string(&target).unwrap();
    assert!(
        data.contains("# user preference")
            && data.contains("color = true")
            && data.contains("dev =")
    );
}

#[test]
fn skillbook_requires_version_name_and_nonempty_description() {
    let tmp = registry();
    let path = tmp.path().join("skillbooks/test.toml");
    for fields in [
        "format=2\nname='test'\ndescription='a'",
        "format=1\nname='different'\ndescription='a'",
        "format=1\nname='test'\ndescription=' '",
        "format=1\nname='test'\nauthor=4\ndescription='a'",
    ] {
        fs::write(&path, format!("{fields}\nskills=['a']")).unwrap();
        assert!(matches!(discover(tmp.path()), Err(Error::Manifest { .. })));
    }
}

#[test]
fn piped_search_and_inspection_keep_complete_plain_content() {
    let home = tempfile::tempdir().unwrap();
    connect(&home, "writing", "dev");
    let (out, err) = run(&home, &["search", "prose"], 0);
    assert_eq!(
        out,
        "dev/@writing\tEdit prose and write technical documentation.\n"
    );
    assert_eq!(err, "");
    let show = run(&home, &["show", "unslop"], 0).0;
    assert!(show.contains("Instructions\n---\nname: unslop"));
    assert_eq!(run(&home, &["show", "unslop", "--full"], 0).0, show);
    let colored = run(&home, &["search", "--color=always", "prose"], 0).0;
    assert!(colored.contains("\x1b["));
    assert_eq!(
        run(&home, &["--color", "never", "search", "prose"], 0).0,
        out
    );
    let (out, err) = run(&home, &["search", "-v"], 0);
    assert!(err.contains("Searching dev") && err.contains("Elapsed"));
    assert!(!out.contains("Elapsed"));
    run(&home, &["search", "-q", "-v"], 2);
}

#[test]
fn presentation_flags_do_not_change_json() {
    let home = tempfile::tempdir().unwrap();
    connect(&home, "writing", "dev");
    for args in [
        &["search"][..],
        &["show", "x-mode"],
        &["registry", "list"],
        &["add", "@writing", "--dry-run"],
        &["list"],
    ] {
        let baseline = json_result(&home, args);
        for verbosity in ["-q", "-v"] {
            let flags = [&["--color", "always", "--full", verbosity][..], args].concat();
            assert_eq!(json_result(&home, &flags), baseline);
        }
    }
    let (out, err) = run(
        &home,
        &["--color", "always", "--json", "show", "missing"],
        1,
    );
    assert!(out.is_empty() && !err.contains('\x1b') && err.contains("shelfr search"));
}

#[test]
fn empty_registry_and_missing_result_are_distinct() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(run(&home, &["search"], 0).0, "No connected registries.\n");
    connect(&home, "writing", "dev");
    assert_eq!(
        run(&home, &["search", "missing"], 0).0,
        "No matching skills or skillbooks.\n"
    );
}
