# Agent handoff

Last updated: 2026-12-17

## Where this is

- Local repository: `/home/unyxed/Projects/studia`
- GitHub: `https://github.com/unyxed/studia` (created private; verify again before sharing)
- Default branch: `main`
- License: proprietary, all rights reserved; do not make public or relicense without owner approval
- Base commit: `a3e14a4` (`chore: establish Studia project foundation`); also inspect `git log -1 --oneline` for later handoffs
- Worktree state: inspect `git status --short` before continuing

## What exists

Documentation, a minimal compile-targeted GPUI window, the merged Phase 01 spikes (`spikes/theme-gallery/`, `spikes/embedded-player/`, `spikes/roadmap/` — evidence crates outside production paths), and Phase 02 slices 1–3 on branch `phase02-core`: headless core primitives (`src/paths.rs` XDG resolution with `studia` dirs and env-override tests, `src/error.rs` typed `StudyError`, `src/ids.rs` strong string IDs preserving legacy formats with UUID generation for new records, `src/time.rs` UTC instants/local dates on `jiff` with DST/midnight-safe conversions), a single connection-owning SQLite worker (`src/storage/mod.rs`, rusqlite bundled, WAL/foreign keys/busy timeout, health check), `user_version`-driven ordered migrations embedded from `migrations/0001_initial_schema.sql` with pre-migration backups via the SQLite backup API, the full v1 durable schema per `docs/DATA.md` (roadmap DAG with opaque UUID edge IDs and repository-enforced acyclicity, typed manual/focus/video session sources with external dedupe keys, separate `legacy_id` uniqueness, ordering columns, documented FK delete rules), and initial repository commands (`src/storage/repo.rs`) proving those invariants. No importer, habits/timer/summary/library features, roadmap editor UI, or production playback implementation exists yet. Phase 00 is complete; all Phase 01 spikes are complete: theme/component gallery verified, embedded playback feasibility proven via the libmpv SW frame path (ADR 0004 still Proposed pending the owner SW-vs-fork decision), and the native roadmap canvas/outline interaction spike verified (`docs/spikes/roadmap.md`). Performance findings and production boundaries are recorded in the spike docs.

The source plugin was audited at commit `32034f567c0cacf05190259c42cca8889833c0b9`. Quiet MD was inspected at `6e794fd4f023c626b790ea28db61a1bd612347f4` as the owner-approved UI reference. See `docs/REFERENCES.md`.

## Owner decisions

- Full plugin capability over milestones, but better visual roadmaps and time insights—not a raw port.
- Linux/Wayland first; Rust + GPUI; one-time read-only import then independent SQLite data.
- Long-lived scalable/changeable/adaptable architecture for future ideas; use `docs/EXTENDING.md`.
- Visual DAG roadmap editor with canvas and keyboard-accessible outline; preserve course/aggregate progress.
- Light, dark, and system themes are first-class.
- Proper embedded in-app playback is desired, with external mpv retained. ADR 0004 has a mandatory feasibility gate because `gpui_interop` is not drop-in compatible with GPUI 0.3.0.
- Notes and Quiet MD integration are **on hold**. Do not implement an editor or import notes. Legacy note files remain untouched and are only counted as skipped.
- Private proprietary GitHub project until the owner says otherwise.

## Verification at handoff

Passed on 2026-12-17 with Rust/Cargo 1.100.1 after the platform fix: `cargo fmt --check`, `cargo test` (1 unit test plus empty binary/doc suites), `cargo clippy --all-targets -- -D warnings`, `cargo check`, and `git diff --check`.

Native smoke **passed**. Hyprland reported a mapped, visible native Wayland client with class `io.github.unyxed.studia`, title `Studia`, and `xwayland=false`. `/tmp/opencode/studia-window-verified.png` confirmed rendered Studia/title/tagline pixels. The owned test process was terminated afterward. Phase 00 is complete.

Root causes and fixes are in ADR 0006: explicitly enable `gpui_platform` features `wayland` and `x11` to avoid silent headless fallback; initialize `env_logger`; explicitly use Liberation Sans because `.SystemUIFont` failed on this host. Do not regress these while extracting the theme layer.

Phase 01 spikes merged to `main` on 2026-12-17 (no conflicts): `phase01-theme` (`f3ecff0`, merge `1c96bf9`), `phase01-media` (`097b933`, merge `7400699`), and `phase01-roadmap` (`97a1340`, merge `5671dfe`); `docs/spikes/embedded-playback.md` keeps the completed evidence version (ADR 0004 remains Proposed pending owner decision). Post-merge root checks passed: `cargo fmt --check`, `cargo test` (1 unit test), `cargo clippy --all-targets -- -D warnings`, `cargo check`, `git diff --check`; all three spike crates also pass `cargo check` (theme, embedded-player, roadmap). Roadmap spike reviewer verdict: APPROVED, with the nonblocking hazard below.

GitHub API confirms visibility `PRIVATE`, `isPrivate: true`, and default branch `main`.

## Next exact action

1. Proceed to Phase 02 slices 4–5 (legacy characterization fixtures, then the read-only importer) per `docs/plans/02-core-and-import.md`, building on the slices 1–3 core on `phase02-core`. Keep spikes and synthetic data out of production paths. Known slice 1 gap: no structured-logging/redaction helper exists yet (the binary still uses `env_logger`); add it with the importer, which is the first slice that emits reports/logs.
2. Owner decision still pending: accept the libmpv SW path for production (ADR 0004 Option A) or fork GPUI for zero-copy (Option B). This does not block Phase 02, but do not claim ADR 0004 accepted, do not commit to production embedded playback, and do not add `gpui_interop` as if it supported pinned GPUI until the owner decides.

## Hazards

- Never modify/import-write legacy Study files or the user’s Quiet library.
- Never commit real imported data/reports or secrets.
- Do not silently reduce roadmap behavior to linear stages or drop progress bars.
- Do not add unsafe FFI under the core crate’s `unsafe_code = "forbid"`; use a separately justified narrow adapter.
- Keep roadmap and playback status honest: they are designs/spikes, not implemented features.
- Reviewer nonblocking gap (roadmap spike): the production schema must use opaque/UUID edge IDs. The spike's `edge_id` simply concatenates node ids (`"{from}->{to}"` in `spikes/roadmap/src/lib.rs`) — do not carry that scheme into production persistence.
