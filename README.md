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

## Development checks

| Task | What it runs |
| --- | --- |
| `mise run check` | Rust formatting check and Clippy with warnings denied |
| `mise run test` | All unit and integration tests, including the end-to-end suite |
| `mise run e2e` | Two CLI workflows in disposable homes with copied fixtures |

The focused tests can also run with `cargo test --locked --test e2e`. They invoke the compiled binary from an empty home, register a local source, and verify the installed files and ownership after each workflow. They require neither Docker nor a personal xstack checkout.

See [PLAN.md](PLAN.md) for milestone progress and [DESIGN.md](DESIGN.md) for the implementation design.
