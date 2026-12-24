use std::{
    fs,
    process::{Command, Stdio},
};

#[test]
fn help_version_and_invalid_requests_have_no_side_effects() {
    let home = tempfile::tempdir().unwrap();
    let paths = shelfr::Paths::for_home(home.path());
    for (args, code, expected) in [
        (&[][..], 0, "Usage:"),
        (&["--help"], 0, "browse"),
        (&["--version"], 0, env!("CARGO_PKG_VERSION")),
        (&["add", "unslop", "-p"], 2, "-p"),
        (&["add", "--project", "unslop"], 2, "--project"),
        (&["add", "--copy", "--link", "unslop"], 2, "--link"),
        (&["add", "--all", "unslop"], 2, "--all"),
        (&["add", "--registry", "dev"], 2, "--all"),
        (&["add", "github:example/repo/item", "--link"], 2, "local"),
        (&["browse", "--json"], 2, "--json"),
        (&["browse", "./missing", "--json"], 2, "--json"),
        (&["--json", "browse", "./missing"], 2, "--json"),
        (&["add", "unslop"], 2, "--yes"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_shelfr"))
            .args(args)
            .current_dir(home.path())
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{args:?}: {result:?}");
        let output = if code == 0 {
            result.stdout
        } else {
            result.stderr
        };
        assert!(
            String::from_utf8_lossy(&output)
                .to_lowercase()
                .contains(&expected.to_lowercase()),
            "{args:?}: {}",
            String::from_utf8_lossy(&output)
        );
        assert!(!paths.storage.exists() && !paths.skills.exists());
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }
}
