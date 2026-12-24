use super::{
    local::{catalog, choose, emit},
    output::{BAD, DIM, OK, PATH, STRONG, Ui, WARN, clean, count},
};
use shelfr::install::Action;
use shelfr::{
    Catalog, Error, Paths, Registries,
    install::{self, Plan, Selection},
    state::Mode,
    valid_name,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(clap::Args)]
pub(super) struct Args {
    /// Resolve and inspect destinations without applying changes.
    #[arg(long)]
    dry_run: bool,
    /// Request live links (local default).
    #[arg(long, conflicts_with = "copy")]
    link: bool,
    /// Install independent copies.
    #[arg(long)]
    copy: bool,
    /// Snapshot each skill individually.
    #[arg(long, conflicts_with = "items")]
    all: bool,
    #[arg(long, requires = "all")]
    registry: Option<String>,
    /// Take ownership of matching unmanaged skills without rewriting them.
    #[arg(long)]
    adopt: bool,
    /// Confirm ordinary changes. Adoption needs separate consent.
    #[arg(long)]
    yes: bool,
    #[arg(short = 'g', long)]
    global: bool,
    items: Vec<String>,
}

fn selections(args: &mut Args, paths: &Paths, interactive: bool) -> Result<Vec<Selection>, Error> {
    let sources = Registries::load(paths)?.sources()?;
    if sources.is_empty() {
        return Err(Error::Input(
            "connect a source with shelfr registry add <directory>".into(),
        ));
    }
    let mode = if args.copy { Mode::Copy } else { Mode::Link };
    let mut catalogs = BTreeMap::<String, Catalog>::new();
    let mut selected = BTreeMap::<String, BTreeSet<String>>::new();
    if args.all {
        let aliases: Vec<_> = sources.keys().cloned().collect();
        let alias = match &args.registry {
            Some(a) => a,
            None => &aliases[choose(&aliases, interactive)?],
        };
        let alias = args.registry.insert(alias.clone());
        let root = sources
            .get(alias)
            .ok_or_else(|| Error::Input(format!("unknown registry '{alias}'")))?;
        let cat = catalog(root)?;
        selected.insert(alias.clone(), cat.skills.keys().cloned().collect());
        catalogs.insert(alias.clone(), cat);
    } else {
        for item in &mut args.items {
            let (qualifier, name) = item
                .split_once('/')
                .map_or((None, item.as_str()), |(a, n)| (Some(a), n));
            if !valid_name(name.strip_prefix('@').unwrap_or(name)) {
                return Err(Error::Input(format!("invalid item '{item}'")));
            }
            if let Some(alias) = qualifier
                && !sources.contains_key(alias)
            {
                return Err(Error::Input(format!("unknown registry '{alias}'")));
            }
            let mut choices = vec![];
            for (alias, root) in &sources {
                if qualifier.is_some_and(|a| a != alias) {
                    continue;
                }
                if !catalogs.contains_key(alias) {
                    catalogs.insert(alias.clone(), catalog(root)?);
                }
                if catalogs[alias].description(name).is_some() {
                    choices.push(alias.clone());
                }
            }
            if choices.is_empty() {
                return Err(Error::Unavailable(format!("item '{item}' not found")));
            }
            let labels: Vec<_> = choices.iter().map(|a| format!("{a}/{name}")).collect();
            let alias = choices.swap_remove(choose(&labels, interactive)?);
            let resolved = format!("{alias}/{name}");
            selected.entry(alias).or_default().insert(name.to_owned());
            *item = resolved;
        }
    }
    Ok(selected
        .into_iter()
        .map(|(alias, items)| Selection {
            source: sources[&alias].clone(),
            catalog: catalogs.remove(&alias).unwrap(),
            items,
            mode,
        })
        .collect())
}

fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Link => "symlink",
        Mode::Copy => "copy",
    }
}

fn summary(plan: &Plan, removing: bool) -> String {
    let mut parts = Vec::new();
    let changed = plan
        .changes
        .iter()
        .filter(|c| !removing && c.action == Action::Unchanged && c.owners != c.previous_owners)
        .count();
    for (action, label) in [
        (Action::Add, "to install"),
        (Action::Replace, "to replace"),
        (Action::Remove, "to remove"),
        (Action::Adopt, "to adopt"),
        (
            Action::Unchanged,
            if removing { "retained" } else { "unchanged" },
        ),
        (Action::Blocked, "blocked"),
    ] {
        let mut n = plan.changes.iter().filter(|c| c.action == action).count();
        if action == Action::Unchanged {
            n -= changed;
        }
        if n > 0 {
            parts.push(format!("{n} {label}"));
        }
    }
    if changed > 0 {
        parts.push(count(changed, "ownership change"));
    }
    parts.join(" · ")
}

fn render(ui: &Ui, plan: &Plan, paths: &Paths, removing: bool, dry: bool) {
    let title = if removing {
        "Removal plan"
    } else {
        "Installation plan"
    };
    println!(
        "{}{}",
        ui.style(STRONG, title),
        if dry {
            ui.style(WARN, "  DRY RUN")
        } else {
            String::new()
        }
    );
    for warning in &plan.warnings {
        println!("{} {}", ui.style(WARN, "Warning:"), clean(warning));
    }
    ui.location("Destination", &paths.skills);
    let sources = plan
        .changes
        .iter()
        .map(|c| &c.installation.source)
        .collect::<BTreeSet<_>>();
    for adopting in [false, true] {
        if adopting && plan.adoptions().next().is_some() {
            println!("\n{}", ui.style(STRONG, "Eligible for adoption"));
        }
        for source in &sources {
            for mode in [Mode::Link, Mode::Copy] {
                let group = plan
                    .changes
                    .iter()
                    .filter(|c| {
                        c.installation.source == **source
                            && c.installation.mode == mode
                            && (c.action == Action::Adopt) == adopting
                    })
                    .collect::<Vec<_>>();
                if group.is_empty() {
                    continue;
                }
                ui.location("Source", source);
                ui.field("Mode", mode_label(mode));
                if mode == Mode::Copy
                    && let Some(rev) = plan.proposed.copy_revisions.get(*source)
                {
                    ui.field("Revision", rev);
                }
                let common = source.join("skills");
                if mode == Mode::Link
                    && group.iter().any(|c| {
                        c.installation.target.as_ref() == Some(&common.join(&c.installation.name))
                    })
                {
                    ui.location("Link targets", &common);
                }
                println!();
                for change in group {
                    render_change(ui, change, removing);
                }
                println!();
            }
        }
    }
    println!("{}", ui.style(STRONG, &summary(plan, removing)));
    if dry || plan.blocked {
        println!("No changes made.");
    }
    if plan.blocked {
        ui.hint("Inspect the conflicting paths and resolve differences before retrying.");
    }
}

fn render_change(ui: &Ui, change: &install::Change, removing: bool) {
    let item = &change.installation;
    let ownership = change.previous_owners != change.owners;
    let (style, label) = match change.action {
        Action::Add => (OK, "+ Install"),
        Action::Remove => (BAD, "− Remove"),
        Action::Replace => (WARN, "~ Replace"),
        Action::Adopt => (PATH, "↳ Adopt"),
        Action::Blocked => (BAD, "! Blocked"),
        Action::Unchanged if removing => (DIM, "· Retain"),
        Action::Unchanged if ownership => (PATH, "~ Owners"),
        Action::Unchanged => (DIM, "· Unchanged"),
    };
    println!(
        "  {}  {}",
        ui.style(style, &format!("{label:<11}")),
        ui.style(STRONG, &item.name)
    );
    let detail = ui.full || ui.verbose || matches!(change.action, Action::Adopt | Action::Blocked);
    if detail {
        ui.location("Destination", &item.destination);
    }
    if let Some(target) = &item.target
        && (detail || target != &item.source.join("skills").join(&item.name))
    {
        ui.location("Target", target);
    }
    if ownership && !change.previous_owners.is_empty() && (detail || !removing) {
        ui.field(
            "Was owned by",
            &change
                .previous_owners
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    if removing && !detail && change.action == Action::Unchanged {
        let why = change
            .owners
            .iter()
            .map(|o| {
                if *o == item.name {
                    "direct request"
                } else {
                    o.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        println!("    Required by {why}");
    } else if !change.owners.is_empty()
        && (detail
            || !change.previous_owners.is_empty() && ownership
            || removing
            || change.owners.len() != 1
            || !change.owners.contains(&item.name))
    {
        println!(
            "    Owners: {}",
            change.owners.iter().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    if !item.dependencies.is_empty() {
        ui.field("Requires", &item.dependencies.join(", "));
    }
    if let Some(files) = &item.inventory {
        for path in files.keys() {
            ui.location("File", path);
        }
    }
    for path in &change.excluded {
        ui.location("Excluded", path);
    }
    if let Some(reason) = &change.reason {
        ui.paragraph(reason);
    }
}

#[derive(clap::Args)]
pub(super) struct RemoveArgs {
    /// Preview removals and retained skills without changing anything.
    #[arg(long)]
    dry_run: bool,
    /// Confirm the removal plan.
    #[arg(long)]
    yes: bool,
    #[arg(short = 'g', long)]
    global: bool,
    #[arg(required = true)]
    items: Vec<String>,
}

fn list(paths: &Paths, ui: &Ui) -> Result<(), Error> {
    let state = shelfr::state::State::load(paths)?;
    let owners = state.owners()?;
    if ui.json {
        return emit(
            &serde_json::json!({"requests":state.requests, "installations":state.installations,
        "copy_revisions":state.copy_revisions, "owners":owners}),
        );
    }
    if state.installations.is_empty() {
        println!("No installed skills.");
        ui.hint("Run shelfr search to find skills.");
        return Ok(());
    }
    if !ui.quiet {
        println!("{} installed", count(state.installations.len(), "skill"));
    }
    let aliases = Registries::load(paths)
        .and_then(|r| r.sources())
        .unwrap_or_default();
    for source in state
        .installations
        .iter()
        .map(|i| &i.source)
        .collect::<BTreeSet<_>>()
    {
        let alias = aliases
            .iter()
            .find(|(_, p)| *p == source)
            .map(|(a, _)| a.as_str())
            .unwrap_or("Local source");
        println!(
            "\n{}  {}",
            ui.style(STRONG, alias),
            ui.style(PATH, &ui.path(source))
        );
        if let Some(revision) = state.copy_revisions.get(source) {
            ui.field("Copy revision", revision);
        }
        let rows = state
            .installations
            .iter()
            .filter(|i| &i.source == source)
            .map(|item| {
                let labels = owners[&item.name]
                    .iter()
                    .map(|s| {
                        if *s == item.name {
                            "direct"
                        } else {
                            s.as_str()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                [item.name.clone(), mode_label(item.mode).into(), labels]
            })
            .collect::<Vec<_>>();
        ui.table(["SKILL", "MODE", "REQUIRED BY"], &rows);
        if ui.verbose {
            for item in state.installations.iter().filter(|i| &i.source == source) {
                ui.location("Destination", &item.destination);
                if let Some(target) = &item.target {
                    ui.location("Target", target);
                }
            }
        }
    }
    Ok(())
}

pub(super) fn run(mut cmd: super::Command, ui: &Ui) -> Result<(), Error> {
    use super::Command::*;
    let (json, interactive) = (ui.json, ui.interactive);
    let removing = matches!(cmd, Remove(_));
    let home = std::env::home_dir()
        .ok_or_else(|| Error::Unavailable("home directory unavailable".into()))?;
    let paths = Paths::for_home(&home);
    let (dry_run, yes) = match &cmd {
        List => return list(&paths, ui),
        Add(args) => {
            if args.link && args.items.iter().any(|item| item.starts_with("github:")) {
                return Err(Error::Input("--link requires a local source".into()));
            }
            if !args.all && args.items.is_empty() {
                return Err(Error::Input("specify an item or --all".into()));
            }
            (args.dry_run, args.yes)
        }
        Remove(args) => (args.dry_run, args.yes),
        _ => unreachable!(),
    };
    if !dry_run {
        if !interactive && !yes {
            return Err(Error::Input(
                "pass --yes to confirm noninteractive changes".into(),
            ));
        }
        if let Some(report) = install::recover(&paths)? {
            eprintln!("Recovered interrupted transaction: {}", clean(&report));
        }
    }
    let explicit_adopt = matches!(&cmd,Add(args) if args.adopt);
    let mut build = |prompt| match &mut cmd {
        Add(args) => install::preview(&paths, selections(args, &paths, prompt)?),
        Remove(args) => install::removal(&paths, &args.items),
        _ => unreachable!(),
    };
    let plan = match build(interactive) {
        Ok(plan) => plan,
        Err(err) => {
            if json {
                emit(&serde_json::json!({"blocked":true,"changes":[],"error":err.to_string()}))?;
            }
            return Err(err);
        }
    };
    if !json {
        render(ui, &plan, &paths, removing, dry_run);
    } else if dry_run || plan.blocked {
        emit(&plan)?;
    }
    if plan.blocked {
        return Err(Error::Unavailable(
            "installation blocked by destination conflicts".into(),
        ));
    }
    if dry_run {
        return Ok(());
    }
    let mut adoption = install::Adoption::Deny;
    if plan.adoptions().next().is_some() {
        if !explicit_adopt && !interactive {
            if json {
                emit(&plan)?;
            }
            return Err(Error::Input(
                "pass --adopt and --yes to transfer ownership of matching entries".into(),
            ));
        }
        if !explicit_adopt
            && !confirm("Let Shelfr manage updates and removal for all eligible paths?")?
        {
            eprintln!("Cancelled.");
            return Ok(());
        }
        adoption = install::Adoption::Allow;
    }
    let question = if removing {
        "Apply this removal plan?"
    } else {
        "Apply this installation plan?"
    };
    if !yes && !confirm(question)? {
        eprintln!("Cancelled.");
        return Ok(());
    }
    install::apply(&paths, &plan, adoption, || build(false))?;
    if json {
        emit(&plan)?;
    } else if !ui.quiet {
        let n = plan
            .changes
            .iter()
            .filter(|c| c.action != Action::Unchanged || c.owners != c.previous_owners)
            .count();
        let message = if n > 0 && plan.changes.iter().all(|c| c.action == Action::Add) {
            format!("Installed {}.", count(n, "skill"))
        } else if n > 0 && plan.changes.iter().all(|c| c.action == Action::Remove) {
            format!("Removed {}.", count(n, "skill"))
        } else if n == 0 && !plan.warnings.is_empty() {
            "Plan complete.".into()
        } else if n == 0 {
            "Already up to date.".into()
        } else {
            format!("Applied {}.", count(n, "change"))
        };
        println!("{} {message}", ui.style(OK, "✓"));
    }
    Ok(())
}

fn confirm(question: &str) -> Result<bool, Error> {
    use std::io::{self, Write};
    eprint!("{question} [y/N] ");
    let mut answer = String::new();
    io::stderr()
        .flush()
        .and_then(|_| io::stdin().read_line(&mut answer))
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}
