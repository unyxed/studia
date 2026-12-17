# Studia

A quiet desktop workspace for focused study, consistent habits, and course progress.

Studia is a standalone, Linux-first Rust application built with [GPUI](https://gpui.rs). It is the successor to the `unyxed.study` Omarchy plugin, not a wrapper around it. The original plugin remains untouched.

**Current status:** Phase 00 complete; all Phase 01 spikes complete; Phase 02 COMPLETE except one explicitly remaining item — the manual rehearsal against a COPY of real legacy data is still pending owner-run (not done; synthetic fixtures cover the synthetic cases, and real data/reports must never be committed). Phase 02 items 1–6 are merged to `main` (XDG paths, typed errors, strong IDs/domain dates, DST-safe UTC/local-date types, single-worker SQLite with WAL/foreign keys/migrations/pre-migration backups, full v1 durable schema including the roadmap DAG and typed session sources, schema v2 import support, repository commands, synthetic Study v1 golden fixtures with `EXPECTED.md` honesty tests, the read-only transactional importer, `studia import` CLI, and secret-safe redaction); no product UI beyond the placeholder window exists yet. The native GPUI window compiles and renders on Linux/Wayland; no product features are implemented yet. The theme/component gallery spike is verified (`docs/spikes/theme-gallery.md`), embedded playback feasibility is proven via the libmpv software-frame path (`docs/spikes/embedded-playback.md`), and the native roadmap canvas/outline interaction spike is verified (`docs/spikes/roadmap.md`, crate `spikes/roadmap/`); performance findings and production boundaries are recorded in the spike docs. ADR 0004 remains Proposed pending the owner's production decision (accept SW vs. fork GPUI), so the Phase 01 exit is only partially met. Next: Phase 03 (Today/tasks + production theme system); the owner-run real-data-copy rehearsal remains open (see `docs/ROADMAP.md`/`docs/HANDOFF.md`).

## Product direction

- Today: habits, tagged tasks, and a clear daily queue
- Timer: focus, break, and stopwatch modes with the signature dot-matrix hourglass
- Summary: editable time entries, totals, streaks, and a 14-week heatmap
- Library: local and web courses, lessons, links, files, and roadmaps
- Playback: embedded video, external mpv fallback, resume, bookmarks, downloads, and watch-time reporting
- Roadmaps: visual node-based planning with progress tracking and an accessible list view
- Appearance: light, dark, and system themes

The first complete release aims for feature parity with the plugin. “Minimal” describes the interface and architecture, not a reduced feature target.

## Run

Prerequisites: stable Rust and the Linux build dependencies required by GPUI. Product milestones will additionally use `mpv`, `ffprobe`, and `yt-dlp`.

```bash
cargo run
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

## Documentation map

| Document | Purpose |
| --- | --- |
| [`AGENTS.md`](AGENTS.md) | Mandatory working agreement for AI agents and contributors |
| [`DESIGN.md`](DESIGN.md) | Visual principles and standalone design tokens |
| [`docs/PRODUCT.md`](docs/PRODUCT.md) | Product principles, scope, and release criteria |
| [`docs/PLUGIN_PARITY.md`](docs/PLUGIN_PARITY.md) | Inventory of behavior to preserve or deliberately change |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Module boundaries, runtime model, and integrations |
| [`docs/DATA.md`](docs/DATA.md) | Standalone persistence design and invariants |
| [`docs/MIGRATION.md`](docs/MIGRATION.md) | Safe one-time import from the Omarchy plugin |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | Ordered milestones and progress tracker |
| [`docs/EXTENDING.md`](docs/EXTENDING.md) | Rules for safely adding future ideas |
| [`docs/REFERENCES.md`](docs/REFERENCES.md) | Quiet MD, Study, roadmap.sh, and media provenance |
| [`docs/HANDOFF.md`](docs/HANDOFF.md) | Exact current state and next action for a new agent |
| [`docs/plans/`](docs/plans/) | Implementation-ready phase briefs |
| [`docs/decisions/`](docs/decisions/) | Architecture decisions and their tradeoffs |

## Data safety

Studia uses its own XDG data directory. It never writes to the plugin’s files: the importer is explicit-only (`studia import --from <copy-of-legacy-root> [--dry-run] [--report <path>] [--dest <db>]`), read-only against its sources, transactional with destination refusal and rollback, and produces a secret-safe JSON/human report of imported and skipped records. GUI launch never imports automatically.

## Extensibility

Studia is intended to grow beyond the original plugin. See [`docs/EXTENDING.md`](docs/EXTENDING.md) for the approved way to add features without turning the core into a tangle of UI and platform dependencies.

## License and visibility

Proprietary; all rights reserved. See [`LICENSE`](LICENSE). The repository is private until the owner explicitly decides otherwise. Third-party dependencies retain their own licenses.
