# Agent handoff

Last updated: 2026-12-17

## Where this is

- Local repository: `/home/unyxed/Projects/studia`
- GitHub: `https://github.com/unyxed/studia` (created private; verify again before sharing)
- Default branch: `main`
- License: proprietary, all rights reserved; do not make public or relicense without owner approval
- Base commit: initial scaffold commit; see `git log -1 --oneline`
- Worktree state: inspect `git status --short` before continuing

## What exists

Documentation and a minimal compile-targeted GPUI window only. No database, importer, habits, timer, summaries, library, roadmap editor, or playback implementation exists.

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

Update this section after every work session with commands actually run and native visual results. Initial documentation/scaffold checks are in progress; see `docs/ROADMAP.md` for unchecked Phase 00 native smoke verification. Never infer a pass from this file alone.

## Next exact action

1. Finish Phase 00 checks: `cargo fmt --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo check`, and native-window launch/capture.
2. Record results here and check Phase 00 verification only if it truly passed.
3. Start `docs/plans/01-technical-spikes.md`, embedded playback first. Complete `docs/spikes/embedded-playback.md` with real Wayland measurements. Do not add `gpui_interop` as if it supported pinned GPUI.
4. Keep spikes and synthetic data out of production paths. If embedded rendering cannot meet the gate, stop and ask the owner before changing GPUI or the requirement.

## Hazards

- Never modify/import-write legacy Study files or the user’s Quiet library.
- Never commit real imported data/reports or secrets.
- Do not silently reduce roadmap behavior to linear stages or drop progress bars.
- Do not add unsafe FFI under the core crate’s `unsafe_code = "forbid"`; use a separately justified narrow adapter.
- Keep roadmap and playback status honest: they are designs/spikes, not implemented features.
