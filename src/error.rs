use std::{io, path::PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid manifest {path}: {reason}")]
    Manifest { path: PathBuf, reason: String },
    #[error("configuration error at {path}: {reason}")]
    Config { path: PathBuf, reason: String },
    #[error("{0}")]
    Input(String),
    #[error("{0}")]
    Unavailable(String),
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("expected a local directory, got {0}")]
    InvalidRoot(PathBuf),
    #[error("invalid skill at {path}: {reason}")]
    InvalidSkill { path: PathBuf, reason: String },
    #[error("duplicate skill '{name}' at {first} and {second}")]
    Duplicate {
        name: String,
        first: PathBuf,
        second: PathBuf,
    },
}
