use super::Command;
use serde::Serialize;
use serde_json::json;
use shelfr::{Catalog, Error, Paths, Registries, discover, valid_name, validate_alias};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(clap::Subcommand)]
pub(super) enum Registry {
    /// Validate a local directory and save its resolved path.
    Add {
        source: PathBuf,
        #[arg(long = "as")]
        alias: Option<String>,
    },
    /// Show registered paths and their discovery status.
    List,
    /// Disconnect an alias without touching its checkout.
    Remove { alias: String },
}

pub(super) fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

pub(super) fn emit(data: &impl Serialize) -> Result<(), Error> {
    let encoded = serde_json::to_string(data).map_err(|e| Error::Unavailable(e.to_string()))?;
    println!("{encoded}");
    Ok(())
}

pub(super) fn catalog(root: &Path) -> Result<Catalog, Error> {
    if !root.is_absolute() {
        return Err(Error::Unavailable(
            "GitHub sources are not supported yet".into(),
        ));
    }
    let catalog = discover(root)?;
    if catalog.skipped_root {
        eprintln!(
            "warning: skipped root SKILL.md in {}",
            clean(&root.to_string_lossy())
        );
    }
    Ok(catalog)
}

fn registry(action: Registry, mut config: Registries, json: bool) -> Result<(), Error> {
    let (action, name, root) = match action {
        Registry::Add { source, alias } => {
            let (name, root) = config.add(&source, alias.as_deref())?;
            ("connected", name, root)
        }
        Registry::Remove { alias } => {
            let root = config.remove(&alias)?;
            ("disconnected", alias, root)
        }
        Registry::List => {
            let mut rows = vec![];
            for (alias, root) in config.sources()? {
                let (status, skills, books) = match catalog(&root) {
                    Ok(c) => ("available", c.skills.len(), c.books.len()),
                    Err(err) => {
                        eprintln!("warning: {alias}: {}", clean(&err.to_string()));
                        ("unavailable", 0, 0)
                    }
                };
                if json {
                    rows.push(json!({"alias":alias,"source":root,"status":status,"skills":skills,"skillbooks":books}));
                } else {
                    println!(
                        "{alias}\t{}\t{status}\t{skills} skills, {books} skillbooks",
                        clean(&root.to_string_lossy())
                    );
                }
            }
            return if json { emit(&rows) } else { Ok(()) };
        }
    };
    if json {
        emit(&json!({"action":action,"alias":name,"source":root}))
    } else {
        println!("{action} {name} ({})", clean(&root.to_string_lossy()));
        Ok(())
    }
}

#[derive(Serialize)]
struct Entry {
    qualified_name: String,
    kind: &'static str,
    description: String,
    source: PathBuf,
}

fn search(config: &Registries, query: Option<String>, json: bool) -> Result<(), Error> {
    let query = query.unwrap_or_default().to_lowercase();
    let mut rows = vec![];
    let mut incomplete = false;
    for (alias, root) in config.sources()? {
        let catalog = match catalog(&root) {
            Ok(c) => c,
            Err(err) => {
                eprintln!("warning: {alias}: {}", clean(&err.to_string()));
                incomplete = true;
                continue;
            }
        };
        for (name, description) in catalog.entries() {
            let qualified_name = format!("{alias}/{name}");
            if qualified_name.to_lowercase().contains(&query)
                || description.to_lowercase().contains(&query)
            {
                rows.push(Entry {
                    qualified_name,
                    kind: if name.starts_with('@') {
                        "skillbook"
                    } else {
                        "skill"
                    },
                    description: description.to_owned(),
                    source: root.clone(),
                });
            }
        }
    }
    if json {
        emit(&rows)?;
    } else if rows.is_empty() {
        println!("No matching skills or skillbooks.");
    } else {
        for row in rows {
            println!("{}\t{}", row.qualified_name, clean(&row.description));
        }
    }
    if incomplete {
        return Err(Error::Unavailable(
            "incomplete search: one or more registries unavailable".into(),
        ));
    }
    Ok(())
}

pub(super) fn choose(choices: &[String], interactive: bool) -> Result<usize, Error> {
    if choices.len() == 1 {
        return Ok(0);
    }
    let ambiguous = || Error::Input(format!("ambiguous item: choose {}", choices.join(", ")));
    if !interactive {
        return Err(ambiguous());
    }
    for (i, name) in choices.iter().enumerate() {
        eprintln!("{}  {name}", i + 1);
    }
    eprint!("Select a registry by number: ");
    io::stderr()
        .flush()
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    answer
        .trim()
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|&i| i < choices.len())
        .ok_or_else(ambiguous)
}

fn show(config: &Registries, item: &str, json: bool, interactive: bool) -> Result<(), Error> {
    let (registry, name) = item
        .split_once('/')
        .map_or((None, item), |(a, n)| (Some(a), n));
    if !valid_name(name.strip_prefix('@').unwrap_or(name)) {
        return Err(Error::Input(format!("invalid item '{item}'")));
    }
    let sources = config.sources()?;
    if let Some(alias) = registry {
        validate_alias(alias)?;
        if !sources.contains_key(alias) {
            return Err(Error::Input(format!("unknown registry '{alias}'")));
        }
    }
    let mut matches = Vec::new();
    for (alias, root) in sources {
        if registry.is_some_and(|r| r != alias) {
            continue;
        }
        let catalog = catalog(&root)?;
        let description = catalog.description(name).map(str::to_owned);
        if let Some(description) = description {
            matches.push((format!("{alias}/{name}"), root, catalog, description));
        }
    }
    if matches.is_empty() {
        return Err(Error::Unavailable(format!("item '{item}' not found")));
    }
    let names: Vec<_> = matches.iter().map(|m| m.0.clone()).collect();
    let (qualified, source, catalog, description) =
        matches.swap_remove(choose(&names, interactive)?);
    let info = catalog.inspect(&source, name)?;
    let kind = if name.starts_with('@') {
        "skillbook"
    } else {
        "skill"
    };
    if json {
        #[derive(Serialize)]
        struct Details<'a> {
            qualified_name: String,
            kind: &'a str,
            source: PathBuf,
            description: String,
            revision: &'a str,
            #[serde(flatten)]
            info: shelfr::Inspection,
        }
        return emit(&Details {
            qualified_name: qualified,
            kind,
            source,
            description,
            revision: "live",
            info,
        });
    }
    println!(
        "{qualified} ({kind})\n{}\nSource: {} (live)",
        clean(&description),
        clean(&source.to_string_lossy())
    );
    if let Some(license) = info.license {
        println!("License: {}", clean(&license));
    }
    if !info.reasons.is_empty() {
        println!("Included skills:");
    }
    for (member, reasons) in info.reasons {
        println!("  {member} ({})", reasons.join(", "));
    }
    println!("Files:");
    for path in info.files {
        println!("  {}", clean(&path.to_string_lossy()));
    }
    for path in info.excluded {
        println!("  excluded: {}", clean(&path.to_string_lossy()));
    }
    if let Some(text) = info.instructions {
        println!("Instructions:");
        for line in text.lines() {
            println!("{}", clean(line));
        }
    }
    Ok(())
}

pub(super) fn execute(command: Command, json: bool, interactive: bool) -> Result<(), Error> {
    let home = std::env::home_dir()
        .ok_or_else(|| Error::Unavailable("home directory unavailable".into()))?;
    let config = Registries::load(&Paths::for_home(&home))?;
    match command {
        Command::Registry(action) => registry(action, config, json),
        Command::Search { query } => search(&config, query, json),
        Command::Show { item } => show(&config, &item, json, interactive),
        _ => unreachable!("only catalog commands reach local dispatch"),
    }
}
