use super::{
    Command,
    output::{DIM, OK, STRONG, Ui, WARN, clean, count},
};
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

fn registry(action: Registry, mut config: Registries, ui: &Ui) -> Result<(), Error> {
    let json = ui.json;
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
            let mut table = vec![];
            for (alias, root) in config.sources()? {
                let (status, skills, books) = match catalog(&root) {
                    Ok(c) => ("available", c.skills.len(), c.books.len()),
                    Err(err) => {
                        ui.diagnostic(WARN, "warning:", &format!("{alias}: {err}"));
                        ("unavailable", 0, 0)
                    }
                };
                if json {
                    rows.push(json!({"alias":alias,"source":root,"status":status,"skills":skills,"skillbooks":books}));
                } else {
                    table.push([
                        alias,
                        ui.path(&root),
                        skills.to_string(),
                        books.to_string(),
                        status.into(),
                    ]);
                }
            }
            if json {
                return emit(&rows);
            }
            if table.is_empty() {
                println!("No connected registries.");
                ui.hint("Run shelfr registry add <directory> to connect one.");
            } else {
                ui.table(["REGISTRY", "SOURCE", "SKILLS", "BOOKS", "STATUS"], &table);
            }
            return Ok(());
        }
    };
    if json {
        emit(&json!({"action":action,"alias":name,"source":root}))
    } else {
        if !ui.quiet {
            println!(
                "{} {action} {}  {}",
                ui.style(OK, "✓"),
                ui.style(STRONG, &name),
                ui.path(&root)
            );
        }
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

fn search(config: &Registries, query: Option<String>, ui: &Ui) -> Result<(), Error> {
    let query = query.unwrap_or_default().to_lowercase();
    let mut rows = vec![];
    let mut incomplete = false;
    let sources = config.sources()?;
    for (alias, root) in &sources {
        if ui.verbose && !ui.json {
            eprintln!("Searching {alias}  {}", ui.path(root));
        }
        let catalog = match catalog(root) {
            Ok(c) => c,
            Err(err) => {
                ui.diagnostic(WARN, "warning:", &format!("{alias}: {err}"));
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
    if ui.json {
        emit(&rows)?;
    } else if rows.is_empty() {
        if sources.is_empty() {
            println!("No connected registries.");
            ui.hint("Run shelfr registry add <directory> to start searching.");
        } else {
            println!("No matching skills or skillbooks.");
            if !query.is_empty() {
                ui.hint("Run shelfr search to see all entries.");
            }
        }
    } else {
        let books = rows.iter().filter(|r| r.kind == "skillbook").count();
        if ui.tty && !ui.quiet {
            let mut totals = vec![];
            if books > 0 {
                totals.push(count(books, "skillbook"));
            }
            if rows.len() > books {
                totals.push(count(rows.len() - books, "skill"));
            }
            let n = rows
                .iter()
                .map(|r| &r.source)
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            totals.push(if n == 1 {
                "1 registry".into()
            } else {
                format!("{n} registries")
            });
            println!("{}", totals.join(" · "));
        }
        for (kind, title) in [("skillbook", "SKILLBOOKS"), ("skill", "SKILLS")] {
            let group: Vec<_> = rows
                .iter()
                .filter(|r| r.kind == kind)
                .map(|r| (r.qualified_name.clone(), r.description.clone()))
                .collect();
            ui.section(title, &group, &query);
        }
        ui.hint("Run shelfr show <name> for details.");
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

fn show(config: &Registries, item: &str, ui: &Ui, paths: &Paths) -> Result<(), Error> {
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
        return Err(Error::Unavailable(format!(
            "item '{item}' not found. Run shelfr search to see available names."
        )));
    }
    let names: Vec<_> = matches.iter().map(|m| m.0.clone()).collect();
    let (qualified, source, catalog, description) =
        matches.swap_remove(choose(&names, ui.interactive)?);
    let info = catalog.inspect(&source, name)?;
    let kind = if name.starts_with('@') {
        "skillbook"
    } else {
        "skill"
    };
    if ui.json {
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
    let state = shelfr::state::State::load(paths)?;
    use shelfr::state::Mode;
    let book = name.starts_with('@');
    let mode = if book {
        state
            .requests
            .iter()
            .find(|r| r.source == source && r.label() == name)
            .map(|r| r.mode)
    } else {
        state
            .installations
            .iter()
            .find(|i| i.source == source && i.name == name)
            .map(|i| i.mode)
    };
    let status = match (book, mode) {
        (_, None) => "no",
        (true, Some(Mode::Link)) => "subscribed (live links)",
        (true, Some(Mode::Copy)) => "subscribed (copies)",
        (false, Some(Mode::Link)) => "live link",
        (false, Some(Mode::Copy)) => "copy",
    };
    println!(
        "{}  {}\n",
        ui.style(STRONG, &qualified),
        ui.style(DIM, kind)
    );
    ui.paragraph(&description);
    println!();
    ui.field("Registry", qualified.split_once('/').unwrap().0);
    ui.location("Source", &source);
    ui.field("Revision", "live");
    ui.field("Installed", status);
    if let Some(rev) = state.copy_revisions.get(&source)
        && mode == Some(Mode::Copy)
    {
        ui.field("Copy revision", rev);
    }
    if let Some(license) = info.license {
        ui.field("License", &license);
    }
    if !info.reasons.is_empty() {
        println!(
            "\n{}",
            ui.style(STRONG, &format!("Included skills ({})", info.reasons.len()))
        );
        let rows = info
            .reasons
            .into_iter()
            .map(|(member, reasons)| {
                let desc = catalog.description(&member).unwrap_or_default();
                (member.clone(), format!("{} · {desc}", reasons.join(", ")))
            })
            .collect::<Vec<_>>();
        print!("{}", ui.results(&rows, ""));
    }
    let total = info.files.len();
    println!("\n{}", ui.style(STRONG, &format!("Files ({total})")));
    let limit = if ui.full { total } else { 5 };
    for path in info.files.iter().take(limit) {
        println!("  {}", ui.path(path));
    }
    if total > limit {
        println!("  … {} more", total - limit);
    }
    for path in info.excluded {
        println!("  Excluded  {}", ui.path(&path));
    }
    if ui.full
        && let Some(text) = info.instructions
    {
        println!("\n{}", ui.style(STRONG, "Instructions"));
        for line in text.lines() {
            println!("{}", clean(line));
        }
    } else if !ui.full && (total > limit || kind == "skill") {
        ui.hint(&format!(
            "Run shelfr show {qualified} --full for full details."
        ));
    }
    if mode.is_none() {
        ui.hint(&format!("Run shelfr add {qualified} to install."));
    }
    Ok(())
}

pub(super) fn execute(command: Command, ui: &Ui) -> Result<(), Error> {
    let home = std::env::home_dir()
        .ok_or_else(|| Error::Unavailable("home directory unavailable".into()))?;
    let paths = Paths::for_home(&home);
    let config = Registries::load(&paths)?;
    match command {
        Command::Registry(action) => registry(action, config, ui),
        Command::Search { query } => search(&config, query, ui),
        Command::Show { item } => show(&config, &item, ui, &paths),
        _ => unreachable!("only catalog commands reach local dispatch"),
    }
}
