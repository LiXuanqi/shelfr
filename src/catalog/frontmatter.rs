use super::read_error;
use crate::Error;
use serde::Deserialize;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

const MAX_HEADER_BYTES: u64 = 64 * 1024;

#[derive(Deserialize)]
pub(super) struct Header {
    pub name: String,
    pub description: String,
    pub license: Option<String>,
}

pub(super) fn read(path: &Path) -> Result<Header, Error> {
    let invalid = |reason: String| Error::InvalidSkill {
        path: path.to_owned(),
        reason,
    };
    let file = File::open(path).map_err(read_error(path))?;
    // Limit the reader itself so a missing delimiter or a single huge line stays bounded.
    let mut lines = BufReader::new(file.take(MAX_HEADER_BYTES + 1));
    let mut yaml = String::new();
    loop {
        let start = yaml.len();
        let count = lines.read_line(&mut yaml).map_err(read_error(path))?;
        if count == 0 {
            return Err(invalid("expected YAML front matter enclosed by ---".into()));
        }
        if yaml.len() as u64 > MAX_HEADER_BYTES {
            return Err(invalid("front matter exceeds 64 KiB".into()));
        }
        let line = yaml[start..].trim_end();
        if start == 0 {
            if line.trim_start_matches('\u{feff}') != "---" {
                return Err(invalid("expected opening ---".into()));
            }
        } else if line == "---" {
            yaml.truncate(start);
            break;
        }
    }
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_depth: 32,
            flow_nesting_limit: 32,
            max_aliases: 0,
            max_documents: 1,
        },
    };
    let (_, body) = yaml
        .split_once('\n')
        .expect("opening delimiter precedes closing line");
    let header: Header = serde_saphyr::from_str_with_options(body, options)
        .map_err(|err| invalid(err.to_string()))?;
    if !super::valid_name(&header.name) {
        return Err(invalid(
            "name must use lowercase letters, digits, and single internal hyphens".into(),
        ));
    }
    if header.description.trim().is_empty() {
        return Err(invalid("description must not be blank".into()));
    }
    Ok(header)
}
