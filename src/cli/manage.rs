use super::local::{catalog, choose, clean, emit};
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

fn render(plan: &Plan) {
    for warning in &plan.warnings {
        println!("Warning: {}", clean(warning));
    }
    for change in plan
        .changes
        .iter()
        .filter(|c| c.action != install::Action::Adopt)
    {
        render_change(plan, change);
    }
    if plan.adoptions().next().is_some() {
        println!("Eligible for adoption:");
        for change in plan.adoptions() {
            render_change(plan, change);
        }
    }
}

fn render_change(plan: &Plan, change: &install::Change) {
    let item = &change.installation;
    println!("{:?} {} ({:?})", change.action, item.name, item.mode);
    println!("  Source: {}", clean(&item.source.to_string_lossy()));
    println!(
        "  Destination: {}",
        clean(&item.destination.to_string_lossy())
    );
    if let Some(target) = &item.target {
        println!("  Target: {}", clean(&target.to_string_lossy()));
    }
    if change.owners != change.previous_owners && !change.previous_owners.is_empty() {
        println!(
            "  Previous owners: {}",
            change
                .previous_owners
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    println!(
        "  Owners: {}",
        change.owners.iter().cloned().collect::<Vec<_>>().join(", ")
    );
    if !item.dependencies.is_empty() {
        println!("  Requires: {}", item.dependencies.join(", "));
    }
    if let Some(files) = &item.inventory {
        if let Some(revision) = plan.proposed.copy_revisions.get(&item.source) {
            println!("  Revision: {revision}");
        }
        for path in files.keys() {
            println!("  File: {}", clean(&path.to_string_lossy()));
        }
    }
    for path in &change.excluded {
        println!("  Excluded: {}", clean(&path.to_string_lossy()));
    }
    if let Some(reason) = &change.reason {
        println!("  {}", clean(reason));
    }
}

#[derive(clap::Args)]
pub(super) struct RemoveArgs {
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    yes: bool,
    #[arg(short = 'g', long)]
    global: bool,
    #[arg(required = true)]
    items: Vec<String>,
}

fn list(paths: &Paths, json: bool) -> Result<(), Error> {
    let state = shelfr::state::State::load(paths)?;
    let owners = state.owners()?;
    if json {
        return emit(
            &serde_json::json!({"requests":state.requests, "installations":state.installations,
        "copy_revisions":state.copy_revisions, "owners":owners}),
        );
    }
    if state.installations.is_empty() {
        println!("No installed skills.");
    }
    for source in state
        .installations
        .iter()
        .map(|i| &i.source)
        .collect::<BTreeSet<_>>()
    {
        println!("{}", clean(&source.to_string_lossy()));
        if let Some(revision) = state.copy_revisions.get(source) {
            println!("  Copy revision: {}", clean(revision));
        }
        for item in state.installations.iter().filter(|i| &i.source == source) {
            let mode = match item.mode {
                Mode::Link => "live link",
                Mode::Copy => "copy",
            };
            println!(
                "  {} ({mode}) — required by {}",
                item.name,
                owners[&item.name]
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    Ok(())
}

pub(super) fn run(mut cmd: super::Command, json: bool, interactive: bool) -> Result<(), Error> {
    use super::Command::*;
    let home = std::env::home_dir()
        .ok_or_else(|| Error::Unavailable("home directory unavailable".into()))?;
    let paths = Paths::for_home(&home);
    let (dry_run, yes) = match &cmd {
        List => return list(&paths, json),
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
        if dry_run {
            println!("Dry run — no files changed");
        }
        render(&plan);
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
    if !yes && !confirm("Apply these changes?")? {
        eprintln!("Cancelled.");
        return Ok(());
    }
    install::apply(&paths, &plan, adoption, || build(false))?;
    if json {
        emit(&plan)?;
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
