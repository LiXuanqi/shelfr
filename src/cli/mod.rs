mod local;
mod manage;
use clap::{CommandFactory, Parser, Subcommand, error::ErrorKind};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
    process::ExitCode,
};

#[derive(Parser)]
#[command(version, about = "Manage local registries and inspect agent skills")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Request machine-readable output. Incompatible with interactive browsing.
    #[arg(long, global = true)]
    json: bool,
    /// Work entirely from local data.
    #[arg(long, global = true)]
    offline: bool,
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

fn usage_error(message: &str) -> ! {
    Cli::command()
        .error(ErrorKind::InvalidValue, message)
        .exit()
}

pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    match cli.command {
        None => {
            Cli::command().print_help().expect("cannot print help");
            ExitCode::SUCCESS
        }
        Some(command @ (Command::Registry(_) | Command::Show { .. } | Command::Search { .. })) => {
            match local::execute(command, cli.json, terminal && !cli.json) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("error: {}", local::clean(&err.to_string()));
                    if matches!(err, shelfr::Error::Input(_)) {
                        ExitCode::from(2)
                    } else {
                        ExitCode::FAILURE
                    }
                }
            }
        }
        Some(Command::Browse { directory }) => {
            if cli.json || !terminal {
                usage_error("browse requires a terminal and cannot be used with --json");
            }
            let directory = directory.unwrap_or_else(|| PathBuf::from("."));
            match shelfr::discover(&directory) {
                Ok(catalog) => {
                    if catalog.skipped_root {
                        eprintln!("warning: skipped root SKILL.md because a collection exists");
                    }
                    if catalog.skills.is_empty() {
                        println!("No skills found.");
                    }
                    for (name, description) in catalog.entries() {
                        println!("{}\t{}", name, local::clean(description));
                    }
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("error: {}", err.to_string().escape_debug());
                    ExitCode::FAILURE
                }
            }
        }
        Some(cmd) => match manage::run(cmd, cli.json, terminal && !cli.json) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {}", local::clean(&err.to_string()));
                if matches!(err, shelfr::Error::Input(_)) {
                    ExitCode::from(2)
                } else {
                    ExitCode::FAILURE
                }
            }
        },
    }
}
