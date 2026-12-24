use std::path::{Path, PathBuf};

/// Resolve destinations without reading process globals or creating directories.
#[derive(Debug)]
pub struct Paths {
    pub storage: PathBuf,
    pub skills: PathBuf,
}

impl Paths {
    pub fn for_home(home: &Path) -> Self {
        Self {
            storage: home.join(".shelfr"),
            skills: home.join(".agents/skills"),
        }
    }
}
