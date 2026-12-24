//! Local registries and catalog operations shared by Shelfr's interfaces.
mod catalog;
mod config;
mod error;
pub mod install;
mod inventory;
mod paths;
pub mod state;

pub use catalog::{Catalog, Inspection, Skill, Skillbook, discover, valid_name};
pub use config::{Registries, validate_alias};
pub use error::Error;
pub use paths::Paths;
