use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::{TempDir, tempdir};

pub struct Sandbox {
    pub home: TempDir,
    pub source: TempDir,
}

pub fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/writing")
}

// Compare file bytes, directory presence and raw link targets, including dangling links.
pub fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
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
    pub fn unconfigured() -> Self {
        let home = tempdir().unwrap();
        let source = tempdir().unwrap();
        let root = fixture();
        for (file, data) in tree(&root) {
            let path = source.path().join(file.strip_prefix(&root).unwrap());
            assert!(!file.is_symlink(), "unexpected link in fixture");
            if file.is_dir() {
                fs::create_dir_all(path).unwrap()
            } else {
                fs::write(path, data).unwrap()
            }
        }
        Self { home, source }
    }
    pub fn state(&self) -> PathBuf {
        self.home.path().join(".shelfr/state.json")
    }
    pub fn dest(&self, name: &str) -> PathBuf {
        self.home.path().join(".agents/skills").join(name)
    }
    pub fn command(&self, args: &[&str], code: i32) -> (String, String) {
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
}
