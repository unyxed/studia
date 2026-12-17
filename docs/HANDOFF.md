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

Documentation, a minimal compile-targeted GPUI window, and the merged Phase 01 spikes only (`spikes/theme-gallery/`, `spikes/embedded-player/` — evidence crates outside production paths). No database, importer, habits, timer, summaries, library, roadmap editor, or production playback implementation exists. Phase 00 is complete; Phase 01 is in progress: theme/component gallery verified, embedded playback feasibility proven via the libmpv SW frame path (ADR 0004 still Proposed), roadmap spike still pending.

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

Phase 01 spikes merged to `main` on 2026-12-17 (no conflicts): `phase01-theme` (`f3ecff0`, merge `1c96bf9`) and `phase01-media` (`097b933`, merge `7400699`); `docs/spikes/embedded-playback.md` keeps the completed evidence version (ADR 0004 remains Proposed pending owner decision). `phase01-roadmap` was deliberately not merged — still in progress in its own worktree. Post-merge root checks passed: `cargo fmt --check`, `cargo test` (1 unit test), `cargo clippy --all-targets -- -D warnings`, `cargo check`, `git diff --check`; both spike crates also pass `cargo check`.

GitHub API confirms visibility `PRIVATE`, `isPrivate: true`, and default branch `main`.

## Next exact action

1. Complete the roadmap spike (`docs/plans/01-technical-spikes.md` §2, native roadmap canvas/outline prototype with synthetic data only) on its own branch/worktree; it is the only remaining Phase 01 spike. Keep production files free of synthetic spike content.
2. Theme gallery and embedded playback spikes are done and merged (see Verification). Owner decision still pending: accept the libmpv SW path for production (ADR 0004 Option A) or fork GPUI for zero-copy (Option B). Do not claim ADR 0004 accepted and do not add `gpui_interop` as if it supported pinned GPUI.
3. After the roadmap spike completes, proceed to Phase 02 (durable core and safe import) per `docs/plans/02-core-and-import.md`. Keep spikes and synthetic data out of production paths.

## Hazards

- Never modify/import-write legacy Study files or the user’s Quiet library.
- Never commit real imported data/reports or secrets.
- Do not silently reduce roadmap behavior to linear stages or drop progress bars.
- Do not add unsafe FFI under the core crate’s `unsafe_code = "forbid"`; use a separately justified narrow adapter.
- Keep roadmap and playback status honest: they are designs/spikes, not implemented features.
