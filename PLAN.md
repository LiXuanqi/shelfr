# Shelfr implementation plan

**Draft 0.6 · Milestones for v1 · M1 through M3e complete**

This plan follows SPEC.md draft 0.9 and DESIGN.md draft 0.8. The first useful result is a local catalog that can inspect xstack without changing it. The first personal installation comes after the planner, rollback, and recovery tests pass.

## Milestones at a glance

| Milestone | Result a user can verify | Depends on |
| --- | --- | --- |
| M1. Foundation and discovery | Shelfr recognizes the four skills in a clean xstack fixture. | Pinned Rust toolchain |
| M2. Local catalog | Connect a directory, search it, and inspect a skillbook. | M1 |
| M3. Local installation | Preview, install, adopt, and remove local skills safely in a disposable playground. | M2 |
| M4. GitHub and cache | Browse and install a public skillbook by direct reference, then work offline. | M3 |
| M5. Updates and diagnostics | Update a registry as one revision and explain every change. | M3 and M4 |
| M6. Terminal browser | Select skills interactively and review the same plan as the CLI. | M2 through M5 |
| M7. Release readiness | Verify the native executable on all five target platforms. | M1 through M6 |

Keep the seven milestones in order for a single maintainer. Each can span several small changes. Add dependencies when the first feature needs them. Keep project installs, private GitHub authentication, agent activation, and cross-registry books outside v1.

## M1. Foundation and discovery

**Goal.** Establish the Rust package and prove the discovery rules before introducing persistent state.

- [x] Initialize one Cargo package with a thin executable and an internal library. Keep the pinned toolchain, track Cargo.lock, and keep SPEC.md locally excluded.
- [x] Establish typed errors, exit codes, help, version, and argument validation. Reject project flags and incompatible modes before filesystem changes or network access.
- [x] Inject home and storage paths for tests. Add temporary homes, fixture directories, formatting, Clippy, and tests to continuous integration.
- [x] Parse bounded YAML front matter. Discover ordinary and nested skills under `skills/`, stop at skill roots, and skip symlinks. Apply the root fallback and duplicate-name rules.

**Exit check.** A discovery test finds exactly `unslop`, `technical-writing`, `sharpen`, and `x-mode` in the baseline fixture. A differently named root checkout works. Duplicate names report both paths. Help and version leave the home directory untouched.

**M1 verification.** Formatting, Clippy with warnings denied, and nine integration tests passed locally on Apple Silicon. The read-only terminal preview also found all four skills in the real xstack checkout. CI is configured and has yet to run remotely. The preview supports local discovery only. Installation and the interactive browser remain scheduled for M3 and M6.

Front matter is limited to 64 KiB including delimiters, with a nesting limit of 32 and YAML aliases disabled.

## M2. Local catalog and skillbooks

**Goal.** Let a user explore a collection before installing anything.

- [x] Implement local registry add, list, remove, and alias validation. Preserve unrelated configuration and distinguish source identity from its alias.
- [x] Support qualified names, unqualified names, and `@book` references. Resolve collisions explicitly. Separate discovery errors from missing user choices.
- [x] Parse registry and skillbook TOML. Validate names, format versions, references, and cycles. Build the dependency graph and explain why each skill is included.
- [x] Deliver `search` with and without a query, `show`, human output, and JSON output. Keep diagnostics on stderr.
- [x] Create a second fixture using the proposed writing book and x-mode dependencies. Keep the baseline fixture manifest-free. Derive self-contained test inputs from the documents so CI never needs the private SPEC.md or a sibling checkout.

**Exit check.** Search lists four skills and no books in the baseline. In the second fixture, `show @writing` and `show x-mode` identify the same two writing skills for different reasons. Disconnecting a source removes it from future discovery. No agent directory has been created.

**M2 verification.** Formatting, Clippy with warnings denied, and all 18 integration tests passed locally. An isolated home connected to the real xstack checkout returned four skills and no books. In the writing fixture, the book and router each resolved both writing skills with distinct membership and dependency reasons. Disconnecting the fixture left search empty and created no agent directory.

Local inspection reports a live source. Installation state and copy revisions arrive in M3. GitHub registries remain scheduled for M4.

## M3. Local installation

**Goal.** Support the personal xstack workflow. Complete the following checkpoints in order.

### M3a. Preview without writing

- [x] Model requests independently from installed paths. Track owners, source, mode, membership, dependencies, and one digest per source for copied skills.
- [x] Plan named selections and `--all` snapshots. Infer a single registry or request an explicit choice. Preserve existing subscriptions.
- [x] Build one filtered copy inventory for preview, staging, and verification. Show the full-checkout warning for root links. Reject mode conflicts and unsafe destinations.
- [x] Add `--dry-run` and use the same plan for human and JSON output. Identify adoption candidates and blocking conflicts without taking ownership.

**Exit check.** Previewing a local book defaults to links. Adding `--copy` changes the inventory and mode. Neither preview mutates the checkout, installed skills, or ownership records.

**M3a verification.** All 28 tests passed locally, including 10 preview tests that compare disposable homes and checkout trees before and after each invocation. Formatting and Clippy with warnings denied passed. In an isolated home, the real xstack checkout produced four proposed links. A separate x-mode copy preview included its agent metadata and playbook. Neither preview created an agent directory or installation state.

Use `shelfr add --dry-run` with named items or `--all`. The proposed state in JSON describes the result of a successful plan. No changes are applied. Adoption candidates still require explicit consent when installation becomes available.

### M3b. Apply and recover

- [x] Implement the writer lock, plan revalidation, staging, durable journal, backups, state replacement, commit marker, and cleanup. Recheck the approved inputs after taking the lock.
- [x] Create direct local symlinks by default. Use independent copies only when requested. Never silently switch modes. Implement `list` and offline removal with shared ownership.
- [x] Test failures before and after each destructive step, including the second registry in one invocation. Restore all prior entries before commit. After commit, finish only verified cleanup.
- [x] Recover unambiguous interruptions before the next mutation. Preserve evidence and block writes on unexpected edits. Keep dry runs and diagnostics read-only.

**Exit check.** In an isolated home, install twice, edit a linked source, and remove a book while retaining an independently requested member. Compare file inventories and ownership records before and after injected failures. Verify that link removal preserves the checkout.

**M3b verification.** All 37 tests passed locally on macOS. Formatting and Clippy with warnings denied passed. Disposable homes covered repeat installs, live source edits, independent copies, offline removal, shared ownership, and preservation of linked checkouts. Injected failures across two registries verified inventories and prior state bytes. Simulated interruptions covered rollback, committed cleanup, and refusal to proceed on ambiguous evidence.

Use `shelfr add`, `shelfr list`, and `shelfr remove` for local installations. Noninteractive changes require `--yes`. M3c adds explicit consent for adoption.

### M3c. Adoption and personal trial

- [x] Verify complete copy inventories and exact link targets. Require explicit adoption consent. Exercise mixed adoption and installation, cancellation, and rollback without moving adopted files.
- [x] Test changed targets between preview and approval, dangling links, extra destination files, and concurrent writers.
- [x] Run the local xstack workflow against a disposable home first. Offer a real-home trial only as a separate user choice after these checks pass.

**Exit check.** Matching entries can become managed without being rewritten. One mismatch blocks the entire selection. Existing agent instructions remain byte-for-byte unchanged. This is the first usable local version.

**M3c verification.** All 43 automated tests passed locally on macOS, along with formatting and Clippy with warnings denied. Tests covered exact copy inventories, original link text, external records, conflicting destinations, competing writers, and recovery during mixed adoption and installation.

In a disposable home using the local xstack checkout, pressing Enter at the adoption prompt or declining the ordinary confirmation cancelled the whole plan. Approving both preserved the existing unslop link and installed three new links. Repeating the install and removing all four skills offline preserved checkout contents and agent instructions. The real home was left untouched.

Use `shelfr add --all --registry xstack --dry-run` to review candidates. Interactive adoption defaults to no. Noninteractive adoption requires both `--adopt` and `--yes`.

### M3d. Developer experience and local trials

**Goal.** Make local development and a complete CLI trial repeatable from a fresh checkout, without a personal registry or Docker.

- [x] Provide mise tasks for formatting and lint checks, the full test suite, the interactive playground, and focused end-to-end tests.
- [x] Launch a shell with a disposable home, a copied source, and the local binary. Support the writing fixture and a copy of xstack. Clean up on exit.
- [x] Drive the built CLI from registration through preview, installation, inspection and offline removal. Verify shared ownership, live links, independent copies and protection of edited files.
- [x] Review the implementation, consolidate duplicated test and CLI plumbing, and document how to repeat the checks.

**Exit check.** Run all four tasks. Verify that the playground cleans up, the original sources stay unchanged, and automated tests never need a personal checkout. Keep Docker optional.

**M3d verification.** All 45 tests passed locally on macOS through `mise run test`, including the two workflows in `mise run e2e`. Formatting and Clippy passed through `mise run check`. Interactive trials of `mise run playground` and `mise run playground -- ../xstack` verified preview, installation, live edits, unchanged source files and cleanup on exit. CI is configured for Linux and macOS. Remote runs are pending.

See [the playground instructions](README.md#try-it-in-a-disposable-home) for the session walkthrough and isolation limits.

### M3e. Terminal output and CLI polish

**Goal.** Make every local CLI operation readable in scrollback while preserving scripts and installation safety.

- [x] Share terminal detection, semantic styles, Unicode layout, and global presentation flags.
- [x] Align search and browse results, separate books, highlight matches, and improve inspection, registries and installed lists.
- [x] Group installation and removal reviews, show shared ownership, conflicts, adoption, confirmations and results.
- [x] Improve error guidance, warnings, empty states and help.
- [x] Test snapshots, narrow and wide output, color preferences, pipes and JSON compatibility.

**Exit check.** Try the local xstack catalog and writing book in disposable homes. Verify readable terminal output and complete piped data. Confirm quiet mode preserves review and consent. Keep the interactive browser in M6.

**M3e verification.** All 52 tests passed locally on macOS. Formatting, Clippy and diff checks passed. Plain-text snapshots cover aligned and stacked layouts. Process tests cover unabridged pipes, styling, JSON compatibility and quiet adoption. Trials in disposable homes used the writing fixture and a copy of xstack. Terminal checks at 40, 60, 80, 100 and 120 columns verified search, full inspection and color choices. Quiet mode preserved both consent prompts and cancelled safely on either decline.

## M4. Public GitHub sources and caching

**Goal.** Install from a direct GitHub reference without Git, sign-in, or permanent registry registration.

- [ ] Resolve a public source to a commit, fetch that archive over HTTPS, and feed the validated snapshot into the existing catalog. Set conservative limits before accepting remote archives.
- [ ] Test malformed archives, traversal, links, collisions, excessive expansion, timeouts, and rate limits with local fixtures. Reject remote `--link` before downloads.
- [ ] Separate the catalog index from immutable snapshots and installed revisions. Implement one-hour freshness, synchronous search refresh, stale inspection, explicit refresh, and cache cleanup.
- [ ] Enforce `--offline` at the transport boundary. Reuse exact installed revisions. Fail safely if a required snapshot is missing. Keep local sources independent of cache freshness.
- [ ] Support first installs and additions from the installed revision. Until M5 supports upgrades, block any addition requiring a revision change and explain why.

**Exit check.** A fixture GitHub source installs exactly two copied skills for the direct writing-book reference. Repeat from a complete offline cache with zero requests. Simulate an outage and a missing pinned snapshot. Cleaning the cache leaves ownership and installations unchanged.

## M5. Registry updates and diagnostics

**Goal.** Make changes across revisions predictable and recoverable.

- [ ] Implement `outdated`, `update`, and `update --registry` against recorded origins, including disconnected sources. Reject positional skill targets.
- [ ] Prefer the installed copy revision for additions. When a new item requires a later revision, preview the entire registry upgrade and addition in one transaction.
- [ ] Reconcile subscribed books and dependencies. Keep snapshot selections independent. Retain shared members, report revision-only changes, and preserve installation modes.
- [ ] Reconcile linked membership without modifying checkout contents. Extend interruption tests to mixed local and GitHub updates and registry-wide ownership changes.
- [ ] Deliver read-only `doctor` diagnostics for broken links, modified copies, unreachable sources, and unfinished transactions. Include affected paths and safe recovery guidance.

**Exit check.** With fixtures at revisions A and B, verify cancellation, full approval, and failure in a second registry. No successful operation leaves mixed copy revisions within one source. Previously installed files and records survive failed updates. A live link still follows its checkout.

## M6. Interactive browser

**Goal.** Browse and select skills without learning the command syntax.

- [ ] Connect bare `shelfr`, `browse`, and bare `add` to the existing operations. Support first-use discovery, registry filters, search, previews, and explicit confirmation.
- [ ] Track individual selections separately from book subscriptions. Exercise select-all, exclusions inside a book, partial installations, and overlapping ownership.
- [ ] Render cached results immediately. Refresh stale sources on bounded workers, retain selections by identity, discard obsolete responses, and flag missing selections.
- [ ] Freeze the reviewed plan. A refresh cannot substitute a new revision after review starts. Restore the terminal on cancellation and errors.

**Exit check.** Submit equivalent selections through the browser and CLI and compare their plans. During review of revision A, refresh the catalog to B. Approval must still install A or stop safely. Check keyboard navigation, resizing, and cancellation in a real terminal.

## M7. Release readiness

**Goal.** Produce a tested release candidate for each supported target.

- [ ] Run the full acceptance suite and regression checks from a clean checkout. Keep routine tests independent of live GitHub. Run a separate public-source smoke test before release.
- [ ] Verify macOS and Linux on ARM64 and x86-64, plus Windows x86-64. Check denied symlink creation, path collisions, rename behavior, writer locking, and recovery on each target.
- [ ] Measure cold and warm startup, binary size, and peak archive extraction memory. Document the results, limits, and cache retention policy.
- [ ] Build native release archives and checksums. Test clean-machine installation, upgrade, and removal through direct downloads and a Homebrew tap. Document the local-author and remote-reader workflows.
- [ ] Prepare release notes and record any platform gaps. Keep publishing separate from release candidate verification.

**Exit check.** All 46 scenarios below pass, supported platforms have recorded smoke-test results, and a user can run the packaged binary without a Rust, Node.js, Python, or Git installation.

## Acceptance coverage

IDs follow the order of the 46 rows in the release acceptance table of SPEC.md draft 0.9. Each row below names the first milestone that can verify the complete scenario. Test earlier pieces as soon as they exist. M7 reruns the entire set.

| Milestone | Scenario IDs | Coverage |
| --- | --- | --- |
| M1 | 02, 05–08, 18, 45 | Invalid flags, root and nested discovery, ambiguity, duplicate names, and incompatible browser output |
| M2 | 46 | Example manifests and shared writing dependencies |
| M3 | 01, 10–13, 16, 19, 22–25, 38, 40–41, 43 | Global destinations, ownership, ambiguity, snapshots, links, adoption, payload boundaries, recovery, and registry inference |
| M4 | 09, 17, 21, 26, 28, 34–37 | Direct references, copies, remote flag rejection, failed downloads, pinned additions, stale search, offline use, and cleanup |
| M5 | 03, 15, 20, 27, 29–31, 39, 42 | Updates, membership changes, revision upgrades, multi-registry rollback, and read-only diagnostics |
| M6 | 04, 14, 32–33, 44 | Interactive discovery, selection, refresh timing, frozen review, and bare commands |

## Working agreements

- Keep formatting, linting, and existing tests green at each checkpoint. Record the demonstrated behavior and any known gaps before moving on.
- Exercise filesystem operations under isolated homes. Test the real xstack layout with read-only inputs. Never run automated installation tests against personal skills.
- Keep configuration, state, and manifest examples aligned with parser fixtures. Give acceptance tests descriptive names so reordering the private spec cannot silently change their meaning.
- Introduce no background daemon, implicit agent activation, or automatic ownership transfer.
