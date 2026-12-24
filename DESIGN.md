# Shelfr technical design

**Draft 0.8 · Rust CLI · v1**

Shelfr installs agent skills for one user in `~/.agents/skills/`. Local directories default to live symlinks. Public GitHub repositories default to independent copies. These defaults apply to individual skills, skillbooks, and registry snapshots.

The installation policy and product scope are agreed. The internal modules, storage formats, and crate choices below are proposed for implementation.

## Installation policy

| Source | Default | With `--link` | With `--copy` |
| --- | --- | --- | --- |
| Local directory | Symlink to the source skill directory | Symlink | Copy the reviewed contents |
| Public GitHub repository | Copy from a resolved commit | Reject before downloading | Copy from the same commit |

There is no intermediate skill store. Clearing the download cache or uninstalling the executable leaves skills usable. Removing Shelfr's state loses ownership information. Shelfr treats unrecorded destinations as unmanaged, even when their contents match.

For example, a reader who installs `github:LiXuanqi/xstack/unslop` gets a directory at `~/.agents/skills/unslop/`. An author who registers `~/dev/xstack` and runs `shelfr add xstack/unslop` gets a link at that same destination pointing to `~/dev/xstack/skills/unslop`. These are alternative installations on a given machine.

| Operation | Copy | Local link |
| --- | --- | --- |
| Edit the source | No change until update | Visible immediately, including branch switches and uncommitted edits |
| Edit through the destination | Protect the edited copy on update and removal | Edits the author's checkout |
| Update a registry | Review book changes and advance all copies together | Reconcile membership and dependencies. Link new members from the same checkout |
| Source goes offline or moves | Installed files remain usable | A moved source can break the link. Report it in `doctor` |
| Remove the last request | Delete only an unchanged managed copy | Unlink only the recorded link, even if dangling. Never delete its target |

Resolve the mode for each source in the shared planner before fetching payloads. Reject conflicting flags and reject the entire selection if `--link` includes a remote item. Persist the resolved mode on each request. Updates reuse that mode for existing skills, new book members, and dependencies. A local book installed with `--copy` stays independent of checkout edits.

A destination can have only one source and mode. If a requested mode conflicts with an installed one, show the existing owners and stop. For v1, switching modes requires removing the owning requests and adding them again. Never silently fall back to copying when link creation fails. Explain the platform error and suggest retrying with `--copy`.

Shelfr never edits agent configuration, shell profiles, or personal instructions. It never initializes a project, writes project state, runs publisher scripts, or invokes Git to modify a checkout.

## Rust package and module boundaries

Start with one Cargo package named `shelfr`, one executable, and an internal library. Keep the pinned Rust toolchain in `rust-toolchain.toml`. Track the application's `Cargo.lock` once Cargo is initialized. The library gives integration tests access to the same operations as the executable. A workspace can wait until a component needs an independent release.

| Proposed location | Responsibility |
| --- | --- |
| `src/main.rs` | Select the interface, initialize process resources, and map outcomes to exit codes. |
| `src/lib.rs` | Expose application operations and their input and result types. Keep implementation details private. |
| `src/cli/` | Parse arguments, dispatch commands, and render human or JSON output. |
| `src/tui/` | Own browser state, keyboard events, views, and terminal restoration. |
| `src/registry/` | Resolve local and GitHub sources into snapshots. Handle HTTP, caching, and archive validation. |
| `src/catalog/` | Discover skills, parse front matter and TOML, validate references, and search entries. |
| `src/install/resolve.rs` | Expand requests into a dependency graph with ownership reasons. |
| `src/install/plan.rs` | Compare desired and observed state. Produce ordered changes and conflicts without writing files. |
| `src/install/apply.rs` | Revalidate, stage, apply, save records, and recover from failure. |
| `src/config.rs`, `src/state.rs`, `src/paths.rs` | Read configuration, persist versioned records, and resolve user directories. |
| `src/error.rs` | Define errors that carry the relevant item, operation, source, and path. |
| `tests/` | Exercise the executable and library against isolated homes and registry fixtures. |

Introduce each module when its first behavior lands. Keep terminal types, HTTP responses, and serialized storage records out of the planner. Pass paths into operations so tests never depend on the developer's real home directory.

### Shared execution model

Both interfaces submit the same requests. The library returns structured results or a reviewable plan. The CLI, TUI, JSON output, and dry run all describe that same plan. Only the apply operation changes installed files.

Use synchronous Rust for command execution. In the browser, run blocking work on a bounded set of background threads. Send results to the UI thread through standard library channels. Tag responses with the initiating search or selection so stale results cannot replace a newer view. Restore the terminal on errors, cancellation, and normal exit.

The browser tracks explicitly selected skills separately from selected books. Pressing **A** toggles visible skills without subscribing to books. Excluding a member from a pending book converts the remaining selection into individual requests. Show that conversion before confirmation.

Without an interactive terminal, bare `shelfr` prints help. JSON output uses stdout, sends diagnostics to stderr, and disables prompts. Exit 0 covers success and no change, 1 covers operational failures, and 2 covers invalid input or unresolved choices. Neither `--yes` nor JSON mode bypasses conflicts.

### CLI dispatch

Handle help and version before loading registries or starting the terminal. Bare `shelfr` opens the browser in a terminal and prints help otherwise. Bare `add` starts the same browser in installation selection. An omitted search query matches every entry.

For `add --all`, use the specified alias or infer a single connected registry. Prompt for exactly one when several exist. With none, return a registration hint. Reject named items alongside `--all` and reject `add --registry` without `--all`. Exit 2 for missing decisions and for interactive-only commands without a terminal or with `--json`, including `browse --json`. Validate arguments before network access or recovery.

### Static terminal rendering (M3e)

Keep formatting in `src/cli/`. Construct one presentation context per invocation from the global flags, stream capabilities, terminal width and home path. Check stdout and stderr independently. Keep prompt eligibility separate from output styling. Render text from the same catalog, inspection, state and plan objects used for JSON. Preserve existing serializers. The interactive browser remains a separate M6 concern.

Measure visible cells before applying styles. Render compact tables only when their columns fit. Otherwise stack fields, wrap prose, and preserve identifiers and paths. Trim a home directory only at a path boundary. Treat control sequences from catalogs as data. Mark actions with both symbols and words. Summarize shared plan metadata once, keep safety details visible, and provide the original per-entry paths in expanded output. Derive installation status from local records using the canonical source and request kind, including subscribed books.

Use deterministic snapshots of plain layouts and process tests for pipes, ANSI settings, quiet and verbose modes, JSON parity and diagnostics. Verify real terminal rendering with disposable homes at multiple widths. Keep CLI styles independent of the future full-screen browser.

## Proposed dependencies

| Purpose | Crates | Why |
| --- | --- | --- |
| CLI | `clap` with derive | Subcommands, help, and argument conflicts |
| Data formats | `serde`, `toml`, `serde_json` | Typed registry documents, local records, GitHub responses, and JSON output |
| Skill front matter | `serde-saphyr` | YAML parsing with explicit input and nesting limits |
| Errors | `thiserror` | Match errors by kind and preserve underlying causes |
| Static CLI | Clap styles, `terminal_size`, `unicode-width`, `textwrap` | Detect stream width, measure cells and wrap text before styling |
| Terminal browser | `ratatui`, `crossterm` | Split views, previews, keyboard events, and terminal control |
| HTTP | `ureq` with rustls | Blocking HTTPS with timeouts and no external HTTP client |
| GitHub archives | `flate2`, `tar` | Stream gzip and inspect each archive entry before writing it |
| Staging and integrity | `tempfile`, `sha2` | Temporary directories on the destination filesystem and SHA-256 file digests |
| Tests only | `assert_cmd`, `predicates`, `insta` | Process assertions and selected terminal snapshots |

Use the standard library for file locking, threads, channels, and graph traversal. Start with two source variants and a common snapshot representation. Defer a plugin API, async runtime, database, and general version solver. During implementation, check crate features against the pinned toolchain and target platforms before locking versions.

## Registry access and discovery

A registry alias is a local shortcut. A source identity is a GitHub owner and repository or a resolved local root. Save the identity with each request. A direct GitHub reference works without registering the repository. Disconnecting or reassigning an alias cannot redirect existing installations.

**GitHub.** When current content is needed, resolve the default branch once per operation. Fetch archives by exact commit SHA, including older installed revisions. Cache validated snapshots by repository and commit. Use the selected snapshot consistently for resolution, preview, and staging. Report rate limits and unreachable sources without treating stale data as a successful update.

**Local.** Read the checkout directly, including uncommitted edits. For copies, compute a stable digest over sorted registry-relative paths and contents of the catalog manifests and skill trees. Recheck before applying. If the checkout has changed, the old digest alone cannot reproduce the old files. Offer a reviewed upgrade when adding a new copy requires unavailable content. Links always follow the checkout. Validate their targets and record their last reconciled membership separately.

**Validation.** Limit download size, expanded bytes, entry count, and metadata size. Reject absolute paths, traversal, duplicate or platform-colliding destinations, archive links, and special files. Process entries inside an isolated staging directory. Reject nested symlinks in skill payloads for v1. The top-level link created explicitly by Shelfr is the only managed link. Treat registry text as untrusted data when rendering terminal previews.

**Discovery.** Apply the same traversal to local and validated GitHub snapshots. Walk `skills/` in deterministic path order. Skip symlink entries during discovery and never follow them. Stop at each directory with a regular `SKILL.md`, even if its metadata later fails validation. With no collection candidates, inspect the repository root for a single skill. If both layouts exist, issue a warning and use only the collection. Never search unrelated trees.

**Catalog.** Parse YAML front matter separately from Markdown. Index each name with its registry-relative directory. For collection skills, verify the final directory name. For a root skill, accept the declared name independently of the snapshot directory name. Report duplicate names with both paths. Use the stored path for copying and linking, and the declared name for the destination. A local root link exposes the whole checkout, so show the exact source directory in the preview.

Read optional `registry.toml` dependencies and `skillbooks/<name>.toml` membership. Categories do not create namespaces or books. Validate format versions, missing references, duplicate members, and cycles. All references stay within one registry snapshot. Skillbooks cannot nest. Never infer dependencies from prose.

**Copy boundaries.** Build one inventory for preview, hashing, staging, and comparison with adoption candidates. Before descending into any directory, exclude path components named `.git`, `.github`, `.env`, or beginning with `.env.`, including templates. Match these exclusions case-insensitively. For a repository-root skill also omit the root registry manifest and skillbook directory. Hash catalog metadata separately for local revision tracking. Keep archive safety checks independent of payload filtering.

Compare the full existing destination with the filtered source inventory. An extra destination file, even one excluded from copying, blocks adoption or destructive replacement. Links expose the whole target. Show the resolved root and an explicit full-checkout warning before linking a root skill.

### Catalog cache and refresh

Keep two independent records for each GitHub source. The catalog index points to the latest validated discovery snapshot and records its last successful upstream check. Installation state identifies the revision shared by managed copies. Neither record depends on a mutable registry alias. Local directories bypass the cache.

- Cache immutable validated snapshots by canonical repository and commit SHA. Write to a temporary location and publish only after validation. A successful unchanged upstream check renews freshness. A failed check preserves the previous index and timestamp. Treat missing, corrupt, or incomplete snapshots as unavailable.
- A catalog age of one hour or more triggers refresh. The browser renders cached results first and schedules stale or missing sources on bounded workers. No daemon survives the session. Preserve selections by source, kind, and name. Discard late responses from superseded requests. Flag disappeared items for reselection.
- CLI search waits for stale or missing catalogs. Inspection may use stale entries with a visible age. On failure expose per-source diagnostics and stale or incomplete status in both human and JSON results. Explicit refresh, outdated checks, and updates bypass freshness. Only a confirmed installation transaction can advance the installed revision.
- Enforce `--offline` before scheduling network work and at the transport boundary. Offline additions use the installed SHA when present or the validated catalog SHA for a first install. Resolve the entire graph from that snapshot, including `--all`. Refuse missing inputs and remote freshness checks before any changes. Local operations remain available.
- Serialize publication and cleanup with a cache lock. Readers must retain a validated snapshot through staging or fail safely if it disappears. A clean operation removes only disposable data. It cannot touch transaction backups, installed files, or the ownership graph.

Freeze source revisions, inventories, and request identities when rendering an installation plan. Revalidate against those inputs under the writer lock. A newer catalog pointer alone cannot change the approved plan. If required data disappears, fetch only the reviewed SHA when online or abort. Any change to the proposed files or ownership requires new consent.

## Local storage and ownership

| Location | Contents | Recovery rule |
| --- | --- | --- |
| `~/.shelfr/config.toml` | User-editable aliases and source locations | Validate before use. Preserve unrelated entries on changes. |
| `~/.shelfr/state.json` | Versioned requests, resolved members, dependencies, and installed file records | Reject unknown versions or corrupt state. Never infer permission to overwrite existing files. |
| `~/.shelfr/cache/` | Catalog indexes, freshness timestamps, and validated GitHub snapshots | Disposable. No installed link points here. |
| `~/.shelfr/locks/install.lock` | Shared writer coordination | Use an OS file lock. An existing filename alone does not imply an active writer. |
| `~/.shelfr/transactions/` | Incomplete operation records and recovery paths | Retain until commit or successful recovery. |
| `~/.agents/skills/<name>` | Managed directory, source link, or pre-existing unmanaged item | Touch only verified Shelfr-owned entries. |

Store one copy revision per canonical source in state, independent of aliases. Use the GitHub commit SHA or local registry digest. Drop the revision after removing the last copy. Live links never pin or advance it.

Track **requests** separately from **installations**. A request records the item kind, source identity, requested name, mode, and resolved membership. An installation records its destination, source, mode, and either the expected link target or a per-file inventory. Derive ownership from the request graph. A reference count alone cannot explain why a skill is installed.

For example, suppose a user requests `unslop`, `@writing`, and `x-mode` from the same source. In the proposed xstack catalog, both the book and the router require `unslop` and `technical-writing`. Only three skill directories exist. Removing the book frees none. Removing the router then frees the router and `technical-writing`. The independent request keeps `unslop` installed.

### Example local records

These examples illustrate the proposed formats. The user configuration in `~/.shelfr/config.toml` maps aliases to sources. A direct reference can appear in installation state without a corresponding alias.

```toml
[registries]
xstack = "github:LiXuanqi/xstack"
dev = "/home/alex/dev/xstack"
```

The following `~/.shelfr/state.json` example represents a single local link. The request and the installation share a resolved source identity. There is no copy revision because no copies are installed.

```json
{
  "format": 1,
  "copy_revisions": {},
  "requests": [
    {
      "source": "/home/alex/dev/xstack",
      "kind": "skill",
      "name": "unslop",
      "mode": "link",
      "members": ["unslop"]
    }
  ],
  "installations": [
    {
      "source": "/home/alex/dev/xstack",
      "name": "unslop",
      "mode": "link",
      "dependencies": [],
      "destination": "/home/alex/.agents/skills/unslop",
      "target": "/home/alex/dev/xstack/skills/unslop"
    }
  ]
}
```

During parser implementation, use these records and the publisher examples in the product specification as test fixtures. Verify round trips and dependency resolution. Exercise malformed fields, unsupported format versions, and missing references separately.

## Resolve, plan, and apply

### 1. Resolve

Group requests by source identity. Resolve an update selector against installed sources, including disconnected sources. Reject positional update targets. For each selected registry, plan every copied request against one current snapshot and reconcile linked requests against the live checkout. Unselected registries retain their recorded state.

Build one plan per add or update invocation across every selected source. Collect failures and identify the affected registries. A missing required input or conflict blocks the whole plan. Offer a narrower retry. Successful catalog fetches may remain cached independently.

For additions, expand `--all` against the current online catalog or the selected offline snapshot as individual requests. Preserve existing subscriptions. Prefer the installed snapshot for all requested copies if every requested item exists there. Online, if a new item requires a later snapshot or the old snapshot is unavailable, validate the full request set against the current source and include the upgrade in the same approval. Block if any explicit request cannot resolve. A link-only addition leaves copies untouched.

On every revision change, recalculate all copied book memberships and dependencies together. Advance the shared revision in the same transaction as the files and ownership graph. Avoid rewriting identical files. Report a revision-only change even if no installed file changed.

Resolve dependencies with a depth-first traversal. Report a cycle with the full reference chain. Deduplicate compatible requests and reject name collisions between sources or modes. Show every affected owner of a changed shared skill. Never advance a subset of the copies within one registry.

### 2. Plan

Compare the desired graph with recorded ownership and the observed filesystem. Classify each destination as unchanged, added, adopted, replaced, removed, or blocked. Include changes to ownership even if no file changes. Detect added, edited, and missing files, changed link targets, and unmanaged paths. Inspect links without following them for destructive operations.

**Explicit adoption.** Only an add operation can propose adopting an unmanaged entry. Match the planned mode and source snapshot. For a link, verify that the existing target resolves to the expected local skill root and retain its original link text. For a copy, compare the complete inventory of relative paths, entry types, file digests, and executable flags where supported. Reject extra or missing entries, nested links, and mismatches. Missing state is not evidence of ownership. Recovery through adoption reconstructs only the requests selected now.

Show eligible paths separately from new installs. Warn about known external ownership and leave external records untouched. Require one explicit opt-in for the reviewed set, either an interactive confirmation defaulting to no or `--adopt`. Noninteractive application also requires `--yes`. Dry runs only report eligibility. Declining or finding any conflict prevents the entire transaction.

Show source, revision, destination, mode, affected owners, and membership differences. A dry run stops here. An unchanged plan performs no installation writes. A blocked plan cannot proceed, even with `--yes`.

### 3. Transaction lifecycle

1. Before planning a mutating installation command, acquire the writer lock, check for interrupted work, recover if safe, and release the lock. After approval, reacquire the lock and recheck the journal, state, source inputs, and destinations, including adoption candidates. If interrupted work appeared or the approved plan changed, stop and replan before writing.
2. Stage new and replacement entries on the destination filesystem outside the agent’s discovery path. Check staged contents against the reviewed inventory. Fail before replacement if safe staging is unavailable. Adoption changes only ownership records. Never stage, move, or delete adopted paths during application or rollback.
3. Persist one journal for the whole invocation before moving existing entries. Record the previous state, expected new state, per-path inventories or link targets, staged paths, and backup locations. Record progress so interrupted recovery can safely resume.
4. Replace entries by rename where supported. Persist new state through a temporary file beside the state file. Mark the transaction committed before cleaning up backups.
5. Before commit, reverse completed moves across all registries and restore previous state on failure. After commit, a cleanup error leaves the new state in effect. Retain recovery data and report incomplete work.

### Interrupted transactions

A single rename cannot cover multiple directories and the state file. Rollback covers the whole operation. Other processes may see intermediate changes. Under the writer lock, inspect the durable journal and verify every affected path before acting.

| Evidence | Automatic action |
| --- | --- |
| Uncommitted operation with verifiable prior contents or intact required backups | Reverse recorded moves and restore prior state. |
| Committed operation with matching installed state | Finish cleanup of verified transaction artifacts only. |
| Incomplete journal, missing required backup, or unexpected edits | Preserve all evidence and block installation writes. Show affected paths, backup locations, and manual recovery guidance. |

Report any automatic recovery. Never guess at ownership or roll back a committed operation. Read-only commands, dry runs, and cache maintenance do not trigger repairs. `doctor` only reports findings. Defer `doctor --fix`.

Removal uses local ownership records and works offline. If another request still needs a skill, retain it and explain why. For a dangling managed link, compare its recorded target before unlinking. Never recursively remove the target directory.

## Verification and delivery

Cover all v1 acceptance scenarios in the product spec. Use temporary homes and fixture registries. Keep routine tests independent of live GitHub.

| Layer | Checks |
| --- | --- |
| Catalog and resolution | Root fallback, nested categories, mixed layouts, traversal boundaries, duplicate paths in errors, invalid documents, cycles, ambiguous names, snapshots, subscriptions, shared dependencies |
| Filesystem | Root exclusions, link visibility, adoption consent, changed targets, multi-registry rollback, edited copies, dangling links, concurrent writers, interruptions before and after commit, ambiguous recovery |
| Transport | Fake clock at the one-hour boundary, unchanged revisions, refresh failures, cache cleanup during review, zero offline requests, missing pinned revisions, timeouts, rate limits, unsafe entries, expansion limits, corrupt cache |
| CLI and browser | Help and version, empty arguments, registry inference, incompatible flags, JSON isolation, exit codes, dry runs, selection parity, refresh during review, terminal restoration |
| Platforms | Copy and link behavior on macOS, Linux, and Windows, including denied link creation |

Build precompiled binaries for ARM64 and x86-64 macOS and Linux, plus x86-64 Windows. Publish checksums with release archives. Start with direct downloads and a Homebrew tap. Keep the native executable independent of Git, Node.js, Python, and a Rust installation.

### Implementation order

1. Establish the package, typed errors, isolated paths, and local discovery.
2. Add registry commands, search, inspection, and skillbook validation.
3. Deliver local copies and links, shared ownership, safe removal, and rollback.
4. Add GitHub snapshots, bounded archive handling, and caching.
5. Implement updates, membership changes, diagnostics, and interruption recovery.
6. Connect the interactive browser to the tested operations.
7. Validate release targets and package the executable.

Before release, measure startup time, binary size, and peak extraction memory on representative registries. Use those measurements to choose documented archive limits and cache retention. Test recovery on each target filesystem before promising support.
