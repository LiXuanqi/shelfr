mod local;
mod manage;
mod output;

use clap::{ColorChoice, CommandFactory, FromArgMatches, Parser, Subcommand, error::ErrorKind};
use output::{BAD, Ui, WARN};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    version,
    after_help = "Examples:\n  shelfr registry add ./skills-repo\n  shelfr search writing\n  shelfr show unslop --full\n  shelfr add --all --dry-run",
    about = "Find, install and manage agent skills and skillbooks"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Request machine-readable output. Incompatible with interactive browsing.
    #[arg(long, global = true)]
    json: bool,
    /// Work entirely from local data.
    #[arg(long, global = true)]
    offline: bool,
    /// Expand descriptions, instructions and installation details.
    #[arg(long, global = true)]
    full: bool,
    /// Hide routine messages while keeping results, safety reviews and prompts.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    quiet: bool,
    /// Show operational details, full paths and elapsed time.
    #[arg(short, long, global = true)]
    verbose: bool,
    /// Control ANSI styling. Auto respects NO_COLOR.
    #[arg(long, global = true, value_enum, default_value = "auto")]
    color: clap::ColorChoice,
}

#[derive(Subcommand)]
enum Command {
    /// Connect or disconnect a local catalog.
    #[command(subcommand)]
    Registry(local::Registry),
    /// List skills and books, optionally filtering by name or description.
    Search { query: Option<String> },
    /// Inspect a skill or @book, optionally qualified by registry.
    Show { item: String },
    /// Preview a local skill catalog in the terminal.
    Browse { directory: Option<PathBuf> },
    /// Install local skills and skillbooks.
    Add(manage::Args),
    /// Show installed skills and their owners.
    List,
    /// Remove requests and skills no longer required.
    Remove(manage::RemoveArgs),
}

// Clap renders help and parsing errors before the typed flags are available.
fn command() -> clap::Command {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .take_while(|arg| arg != "--")
        .collect();
    let mut color = ColorChoice::Auto;
    for (i, arg) in args.iter().enumerate() {
        if arg == "--json" {
            color = ColorChoice::Never;
            break;
        }
        let value = if arg == "--color" {
            args.get(i + 1).and_then(|v| v.to_str())
        } else {
            arg.to_str().and_then(|v| v.strip_prefix("--color="))
        };
        if let Some(v) = value.and_then(|v| v.parse().ok()) {
            color = v;
        }
    }
    Cli::command().color(color)
}
fn usage_error(message: &str) -> ! {
    command().error(ErrorKind::InvalidValue, message).exit()
}

pub fn run() -> ExitCode {
    let cli = Cli::from_arg_matches(&command().get_matches()).unwrap_or_else(|e| e.exit());
    let ui = Ui::new(&cli);
    let start = std::time::Instant::now();
    let result = match cli.command {
        None => {
            command().print_help().expect("cannot print help");
            return ExitCode::SUCCESS;
        }
        Some(command @ (Command::Registry(_) | Command::Show { .. } | Command::Search { .. })) => {
            local::execute(command, &ui)
        }
        Some(Command::Browse { directory }) => {
            if !ui.interactive {
                usage_error("browse requires a terminal and cannot be used with --json");
            }
            let directory = directory.unwrap_or_else(|| PathBuf::from("."));
            shelfr::discover(&directory).map(|catalog| {
                if catalog.skipped_root {
                    ui.diagnostic(
                        WARN,
                        "warning:",
                        "skipped root SKILL.md because a collection exists",
                    );
                }
                if catalog.skills.is_empty() {
                    println!("No skills found.");
                }
                let (books, skills): (Vec<_>, Vec<_>) = catalog
                    .entries()
                    .map(|(n, d)| (n, d.to_string()))
                    .partition(|(n, _)| n.starts_with('@'));
                ui.section("SKILLBOOKS", &books, "");
                ui.section("SKILLS", &skills, "");
            })
        }
        Some(cmd) => manage::run(cmd, &ui),
    };
    if cli.verbose && !cli.json {
        eprintln!("Elapsed {:.1} ms", start.elapsed().as_secs_f64() * 1000.);
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            ui.diagnostic(BAD, "error:", &err.to_string());
            if matches!(err, shelfr::Error::Input(_)) {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
