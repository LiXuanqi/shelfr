use shelfr::{Error, discover};
use std::{fs, path::Path};
use tempfile::tempdir;

fn write_skill(root: &Path, relative: &str, name: &str) {
    let directory = root.join(relative);
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Example skill\n---\n# Instructions\n"),
    )
    .unwrap();
}

#[test]
fn baseline_xstack_has_four_skills_in_stable_order() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xstack");
    let catalog = discover(&fixture).unwrap();
    let names: Vec<_> = catalog.skills.keys().map(String::as_str).collect();
    assert_eq!(names, ["sharpen", "technical-writing", "unslop", "x-mode"]);
    assert!(!catalog.skipped_root);
}

#[test]
fn root_uses_declared_name_and_only_reads_bounded_front_matter() {
    let tmp = tempdir().unwrap();
    let mut data = b"---\r\nname: solo-1\r\ndescription: >-\r\n  A long\r\n  description\r\nmetadata:\r\n  author: Test\r\n---\r\n".to_vec();
    data.extend(vec![0xff; 100_000]);
    fs::write(tmp.path().join("SKILL.md"), data).unwrap();
    let catalog = discover(tmp.path()).unwrap();
    let skill = &catalog.skills["solo-1"];
    assert_eq!(skill.description, "A long description");
    assert_eq!(skill.directory, Path::new(""));
}

#[test]
fn collection_wins_and_nested_examples_are_opaque() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    write_skill(root, "", "root");
    write_skill(root, "plugins/other", "other");
    write_skill(root, "skills/writing/edit", "edit");
    write_skill(root, "skills/writing/edit/examples/demo", "demo");
    let catalog = discover(root).unwrap();
    assert!(catalog.skipped_root);
    assert_eq!(catalog.skills.len(), 1);
    assert_eq!(
        catalog.skills["edit"].directory,
        Path::new("skills/writing/edit")
    );
}

#[test]
fn duplicate_names_report_both_paths_in_stable_order() {
    let tmp = tempdir().unwrap();
    for group in ["z", "a"] {
        write_skill(tmp.path(), &format!("skills/{group}/edit"), "edit");
    }
    let Error::Duplicate {
        name,
        first,
        second,
    } = discover(tmp.path()).unwrap_err()
    else {
        panic!("expected a duplicate")
    };
    assert_eq!(name, "edit");
    assert_eq!(first, tmp.path().join("skills/a/edit/SKILL.md"));
    assert_eq!(second, tmp.path().join("skills/z/edit/SKILL.md"));
}

#[test]
fn invalid_collection_never_falls_back_to_root() {
    let tmp = tempdir().unwrap();
    write_skill(tmp.path(), "", "root");
    write_skill(tmp.path(), "skills/edit", "wrong");
    assert!(matches!(
        discover(tmp.path()),
        Err(Error::InvalidSkill { .. })
    ));
}

#[test]
fn malformed_or_excessive_headers_report_the_path() {
    let tmp = tempdir().unwrap();
    let file = tmp.path().join("SKILL.md");
    for header in [
        "plain markdown".to_string(),
        "---\nname: test\n".into(),
        "---\nname: bad--name\ndescription: a\n---".into(),
        "---\nname: test\ndescription: '  '\n---".into(),
        "---\nname: test\n---".into(),
        "---\nname: [broken\ndescription: a\n---".into(),
        format!("---\nname: test\ndescription: {}\n---", "x".repeat(65536)),
        format!(
            "---\nname: test\ndescription: a\nextra: {}0{}\n---",
            "[".repeat(40),
            "]".repeat(40)
        ),
    ] {
        fs::write(&file, header).unwrap();
        let err = discover(tmp.path()).unwrap_err();
        assert!(matches!(err,Error::InvalidSkill{path,..} if path==file));
    }
}

#[cfg(unix)]
#[test]
fn ignores_linked_collections_directories_and_manifests() {
    use std::os::unix::fs::symlink;
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let outside = tempdir().unwrap();
    write_skill(outside.path(), "external", "external");
    let skills = root.join("skills");
    symlink(outside.path(), &skills).unwrap();
    assert!(discover(root).unwrap().skills.is_empty());
    fs::remove_file(&skills).unwrap();
    fs::create_dir_all(skills.join("other")).unwrap();
    symlink(outside.path(), skills.join("linked")).unwrap();
    symlink(root, skills.join("loop")).unwrap();
    symlink(
        outside.path().join("external/SKILL.md"),
        skills.join("other/SKILL.md"),
    )
    .unwrap();
    assert!(discover(root).unwrap().skills.is_empty());
}

#[test]
fn missing_registry_is_an_io_error() {
    let tmp = tempdir().unwrap();
    assert!(matches!(
        discover(&tmp.path().join("missing")),
        Err(Error::Read { .. })
    ));
}
