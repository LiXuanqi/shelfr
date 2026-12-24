# Shelfr

Shelfr manages local agent skills and skillbooks. It installs live links by default and supports independent copies with `--copy`. GitHub sources are planned for M4.

## Try it in a disposable home

From this repository on macOS or Linux, with mise, Bash and the pinned Rust toolchain available, run

```sh
mise run playground
```

The playground builds Shelfr and opens a shell at the `shelfr-playground$` prompt. It has a temporary home, a private copy of the binary and a copy of the bundled writing registry registered as `xstack`. **Run the following commands inside that shell.** Outside the playground, Shelfr uses your actual home.

```sh
shelfr search
shelfr show @writing
shelfr add @writing unslop --dry-run
shelfr add @writing unslop
shelfr list
shelfr remove @writing
shelfr list
exit
```

The second list should still show `unslop` because you also requested it individually. During the session, inspect `~/.agents/skills` and try editing the copied skills in `./xstack/skills`.

To try a local collection instead, run `mise run playground -- ../xstack` from the Shelfr checkout. The launcher copies `skills/`, plus `registry.toml` and `skillbooks/` when present. It rejects symlinks in these inputs. Available books depend on the source.

Exit discards the temporary home and registry. The shell still has your normal filesystem permissions. Use trusted inputs and stay inside the temporary directory. Cargo keeps its usual build cache.

## Reading the output

In a terminal, `shelfr search` groups books and skills and shows a short description for each hit. Narrow windows switch to stacked results. Use `shelfr search --full` for unabridged descriptions or `shelfr show x-mode --full` to read the instructions. Add `--full` to a dry run for individual paths and targets.

Use `-q` to hide routine messages while retaining prompts, warnings and reviews. Use `-v` for paths and timing. Color follows the terminal and `NO_COLOR` by default. Override it with `--color always` or `--color never`.

Pipes receive complete plain text by default. Use `--json` for scripts. It disables prompts and keeps presentation flags out of the data.

## Development checks

| Task | What it runs |
| --- | --- |
| `mise run check` | Rust formatting check and Clippy with warnings denied |
| `mise run test` | All unit and integration tests, including the end-to-end suite |
| `mise run e2e` | Two CLI workflows in disposable homes with copied fixtures |

The focused tests can also run with `cargo test --locked --test e2e`. They invoke the compiled binary from an empty home, register a local source, and verify the installed files and ownership after each workflow. They require neither Docker nor a personal xstack checkout.

See [PLAN.md](PLAN.md) for milestone progress and [DESIGN.md](DESIGN.md) for the implementation design.
