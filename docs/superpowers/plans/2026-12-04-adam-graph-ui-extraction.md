# Adam graph UI extraction Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move graph visualization into `adam-graph-ui` with its assets, policy,
tests, and direct application consumers.

**Architecture:** Move the established graph implementation without redesigning
its protocol. Keep a one-way graph-to-`adam-web-ui` dependency for `Labels`,
construction, and diagnostics. The graph crate owns canonical assets; Begin
references those assets, while book/slides staging copies them for its static
bootstrap.

**Tech Stack:** Rust 2024, Dioxus 0.7.10, existing CEL/Adam geometry,
D3 7.9.0, existing Vitest 4.1.11 graph tests.

**Spec:** [Approved design](../specs/2026-12-04-adam-ui-simplification-design.md).

## Global Constraints

- Put graph visualization in a separate crate.
- `adam-web-ui` must not depend on or re-export `adam-graph-ui`.
- Move the canonical graph JavaScript, CSS, and D3 asset inputs out of Begin.
- Application build or staging steps can copy assets from the graph crate,
  but must not maintain independently edited copies.
- Graph legends specific to Begin remain in Begin.
- It selects no application renderer by default.
- Ordinary updates preserve layout; source replacement retires the preceding
  channel; unmount cancels owned work.
- Keep existing package versions, asset licenses, stylesheet scoping, protocol
  strings, and container ownership behavior. Do not add recovery mechanisms.

## Review Focus

- A plain control-only consumer must not initialize a graph or require graph
  scripts; preserve the graph-free bootstrap path in Step 5.
- Source replacement/unmount while replies are pending must retire the old
  channel, not update a replacement graph; preserve lifecycle tests in Step 5.
- The book's external container must not be deleted or decorated as an
  application-owned container on failure; preserve both ownership-mode tests.
- Static staging must read the crate's canonical bytes and replace stale
  output, including missing-input diagnostics; pin this in Steps 1 and 5.
- The D3 asset refresh command must update the graph-owned destination rather
  than recreate a hidden Begin copy; pin routing and filename safety in Step 5.

---

## Delivery and file map

This independently testable extraction can ship before the
[state/calculator plan](2026-12-04-adam-ui-state-and-calculator.md).
Do not edit their shared manifests/consumer files concurrently in one worktree.
All **Create** paths and new interfaces below are **PROPOSED**.

| Responsibility | Files |
| --- | --- |
| Public graph crate | Create `adam-graph-ui/Cargo.toml` and `adam-graph-ui/src/lib.rs`; modify root `Cargo.toml` and `Cargo.lock` through Cargo |
| Graph implementation | Move `adam-web-ui/src/graph/{bridge,constraints,data,failure,view}.rs`, `channel.js`, and `view_constraints.adm2` to `adam-graph-ui/src/` |
| Integration tests | Move `adam-web-ui/tests/view_constraints.rs` to `adam-graph-ui/tests/view_constraints.rs`; retain inline Rust graph tests |
| Canonical assets | Move `begin/assets/{graph.js,graph.css,d3.v7.min.js,versions.toml}` to `adam-graph-ui/assets/` |
| JavaScript tests | Move `begin/js/{graph,graph-channel}.test.js` to `adam-graph-ui/js/`; create graph `package.json`/lockfile using the existing Vitest harness |
| Direct consumers | Modify `begin/Cargo.toml`, `begin/src/app.rs`, `begin/src/graph_legend.rs`, `adam-lang-book-live/Cargo.toml`, and `adam-lang-book-live/src/lib.rs` |
| Asset maintenance/staging | Modify `xtask/src/main.rs`, `xtask/src/live_book_assets.rs`, and existing book/bootstrap asset tests |
| Shared-crate surface | Remove graph exports from `adam-web-ui/src/lib.rs` and graph-only dependencies from its manifest |

### Task 1: Extract the crate and migrate every asset/consumer edge

**Interfaces:**
- Move public graph exports unchanged to `adam_graph_ui`: `GraphView`,
  `GraphData`, `GraphDrive`, `graph_drive_script`, node/link types and
  `to_graph_data(&Sheet, &adam_web_ui::Labels) -> GraphData`;
  `BridgeState`, request/reply/message types, `GraphFailure`,
  and existing view-constraint types.
- Export crate-owned Dioxus asset handles
  `GRAPH_SCRIPT: dioxus::prelude::Asset`,
  `GRAPH_STYLES: dioxus::prelude::Asset`, and
  `D3_SCRIPT: dioxus::prelude::Asset`. Use `asset!` in the owning graph crate,
  not relative paths that make Begin the asset owner.
- Preserve `ViewConstraints::new()` and existing graph component props.
  Source-offset work in the other plan is not a prerequisite: the internal
  graph policy can remain its own `.adm2` document.
- `cargo xtask fetch-assets` refreshes the same pinned D3 version from
  `adam-graph-ui/assets/versions.toml`, using existing filename validation.
- `prepare_live_assets` keeps output names `graph.js`, `graph.css`, and
  `d3.v7.min.js`; only its canonical input directory changes.

- [ ] **Step 1: Add failing boundary tests.** Extend the existing
  `xtask/src/live_book_assets.rs` fixture to contain canonical graph files only
  at `adam-graph-ui/assets/`. Update
  `prepare_live_assets_overwrites_previous_output` to mutate the graph-owned
  file and assert the emitted bytes change. Assert absent graph input returns
  an error before overwriting an existing manifest:

  ```rust
  // In the existing staging fixture and cleanup harness:
  fs::write(root.join("adam-graph-ui/assets/graph.js"), "updated graph").unwrap();
  prepare_live_assets(&root, &destination).unwrap();
  assert_eq!(fs::read_to_string(destination.join("graph.js")).unwrap(),
      "updated graph");
  ```

  Change the existing view-constraint test imports to `adam_graph_ui`,
  leaving the file in its old package for the red check.
  Preserve their assertions rather than replacing them with constant or
  package-consumption tests.
- [ ] **Step 2: Verify red.** Run `cargo test -p xtask live_book_assets`.
  Confirm that canonical graph-only fixtures fail while staging still reads
  Begin. Run `cargo test -p adam-web-ui --test view_constraints`; confirm
  the changed imports fail to resolve the absent graph crate.
- [ ] **Step 3: Move ownership atomically.** Create the crate, move graph
  modules/policy/tests/assets, and update paths and module contracts.
  In `data.rs`, import `adam_web_ui::Labels`. In `constraints.rs`, use public
  `adam_web_ui::{RuntimeFailure, build, Renderer}` rather than parent-crate
  private paths. Retain the graph's embedded channel and public error types.
  Remove `adam-web-ui` graph exports without compatibility aliases.

  Copy only dependencies the moved code uses. Do not remove `cel-euclid`
  from the shared crate merely because graph policy uses geometry:
  `adam-web-ui/src/build.rs:196-215` also installs Euclid for ordinary sheet
  consumers. A dependency is graph-only only if no remaining shared code uses it.

  Set no default renderer feature. Forward desktop/web renderer features
  only where a consumer actually selects them. Add direct graph dependencies
  and imports in Begin and the live book. Replace Begin's asset paths with the
  three owning-crate handles; leave its own shell/inspector assets and legend.
- [ ] **Step 4: Move asset tooling and test ownership.** Point live book/slides
  staging and `fetch_assets()` at the graph-owned asset directory. Preserve
  manifest filename checks and the existing `[d3]` version/URL.
  Update relative JavaScript test imports for the moved `channel.js` and assets.

  Create the graph JavaScript package with the same established
  `vitest run` script, `vitest = 4.1.11`, Vite override `7.3.6`, and
  Node engine `^20.19.0 || >=22.12.0` as Begin. Generate its lockfile with npm,
  then use `npm ci` and `npm test` from `adam-graph-ui/`.
  Keep Begin's non-graph JavaScript tests and package intact.
  Preserve book bootstrap's graph-free path and static output URLs.
- [ ] **Step 5: Verify behavioral boundaries.** Run:

  ```bash
  cargo test -p adam-graph-ui -p xtask -p adam-lang-book-live -p begin
  cargo test --doc -p adam-graph-ui -p adam-web-ui
  cargo check -p adam-web-ui --no-default-features
  ```

  Run `npm test` from `adam-graph-ui/` and `begin/`. Preserve tests for delayed
  replies, generation retirement, unmount cancellation, ordinary layout
  preservation, and both external/application container failure modes.
  Add a graph-free live-root regression to the existing bootstrap/live-root
  harness: no graph descriptor means no graph script fetch or initialization.
  Extend xtask's existing tests so canonical asset lookup and unsafe
  filename rejection are covered without a network download.

  Use `verifying-begin-ui` to render Begin and exercise graph fit/pan/zoom,
  source replacement, and unmount. Exercise a book graph and a graph-free
  example in the browser. Confirm book/slides staging copies assets from the
  graph crate, not from stale Begin files.
- [ ] **Step 6: Run the PR gate and record handoff.** Run the workspace
  build/test/doctest/rustdoc and all five Clippy commands listed in the
  companion plan's final validation section. Formatting precedes every
  commit. No compiler warnings are allowed except the documented macOS
  `block v0.1.6` future-incompatibility warning.

  Create or update the proposed
  `docs/superpowers/2026-12-04-adam-ui-simplification-handoff.md` before a
  phase PR. Mark graph extraction complete only after rendered checks and
  staging tests; list the state/calculator plan as not yet implemented if
  that is still its status.
- [ ] **Step 7: Commit the coherent extraction.** Commit as
  `refactor: extract adam-graph-ui`, with the required Copilot co-author
  trailer. Include any uncommitted Scout memory files with this commit,
  without staging unrelated work. Do not push or open a PR until requested.

## Self-review coverage

Graph Rust exports, geometry policy, renderer independence, JavaScript channel,
canonical D3 ownership/update, static book/slides staging, direct consumers,
and moved tests belong to this single atomic extraction. The calculator
must remain graph-free; its model/history changes belong to the companion
plan. The dependency direction remains `adam-graph-ui -> adam-web-ui`, never
the reverse.
