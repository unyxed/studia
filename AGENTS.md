# Studia agent instructions

These instructions apply to the entire repository. Read them before changing anything.

## Mission

Build a standalone, quiet, capable study desktop app in Rust and GPUI. Linux is the first target. Full feature parity with the source plugin is the destination, delivered in small verified milestones. The user intends to direct AI agents rather than write the implementation personally: leave clear decisions, runnable checks, and up-to-date status behind.

## Start every task here

1. Read `docs/HANDOFF.md`, `README.md`, and the current phase in `docs/ROADMAP.md`.
2. Read the matching brief in `docs/plans/` before implementing.
3. Read `docs/ARCHITECTURE.md` for core work, `docs/DATA.md` for persistence, and `docs/MIGRATION.md` for importer work.
4. Before any UI change, read `DESIGN.md` and `.agents/skills/studia-design-system/SKILL.md`.
5. Treat `docs/PLUGIN_PARITY.md` as the behavior inventory. Do not silently drop or redefine behavior.
6. Check the relevant ADR in `docs/decisions/` before changing a settled decision.

## Non-negotiables

- **Do not modify the source plugin.** Its absolute path is `/home/unyxed/.config/omarchy/plugins/unyxed.study`; it is a read-only reference.
- **Do not couple runtime code to Omarchy.** No QML, shell theme objects, plugin services, or Python backend dependency in shipped Studia code.
- **Never write to legacy Study paths.** Imports are read-only and must be explicitly requested by the user.
- **No fake progress.** A scaffold, stub, or partial view must be labeled as such in code and documentation. Update roadmap checkboxes only after acceptance checks pass.
- **Small vertical slices.** Implement domain behavior, persistence, tests, UI wiring, and documentation for one coherent capability at a time.
- **No speculative frameworks.** Do not add a component library, async runtime, state framework, or multi-crate workspace without an ADR explaining why the current structure is insufficient.
- **No secrets in the database or repository.** Do not persist web passwords in plaintext; defer password handling to an explicit secure-storage decision.
- **User content is untrusted.** Render as plain text, validate paths and URLs, never invoke a shell with interpolated user input, and pass subprocess arguments as arrays.
- **Notes are on hold.** Do not build a note editor, import legacy notes, or integrate Quiet MD until the owner explicitly approves a discussed design.
- **Private proprietary project.** Keep GitHub visibility private and do not change the all-rights-reserved license without explicit owner approval.

## Engineering rules

- Keep GPUI out of `src/lib.rs` and other core modules. Domain and storage tests must run headlessly.
- Use strong IDs and validated domain types where they prevent mixing course, lesson, habit, and task identifiers.
- Persist instants in UTC; derive study days in the user’s local timezone. Test daylight-saving and midnight boundaries.
- Timer math must use a monotonic clock while running and wall-clock timestamps only for persistence/recovery. Never subtract one per UI tick.
- Database writes must be transactional. Every schema change needs a forward migration and migration test. Never mutate an old migration after release.
- Long scans, network requests, probing, downloads, and subprocess waits must not block GPUI’s main thread.
- Parse external command output defensively. Missing optional tools must degrade the relevant feature, not crash the app.
- Prefer deterministic behavior and injectable clocks/process/filesystem boundaries at service seams, without building a generic abstraction for everything.
- Keep dependencies current enough for the used GPUI API. Verify APIs against the exact downloaded crate examples/source rather than older GPUI snippets.

## Required verification

Run the narrow tests while working, then before completion:

```bash
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
cargo check
```

Also run feature-specific integration tests and importer fixture tests where applicable. Do not claim visual verification from `cargo check` alone. For UI milestones, launch the app, capture the rendered window, inspect it at the supported window sizes, and record any environment limitation honestly.

## Definition of done

A task is done only when:

- Its phase brief acceptance criteria are met.
- Tests cover success, failure, and important edge cases.
- Errors shown to users are actionable and do not expose internals or secrets.
- Keyboard and reduced-motion behavior are addressed for interactive UI.
- Relevant docs and the roadmap status are updated in the same change.
- Formatting, tests, linting, and compilation pass.

## Git and handoff

- Do not commit unless the user asks. Never rewrite history or discard unrelated work.
- Keep unrelated changes out of a milestone.
- End each implementation session with a short handoff: completed behavior, verification actually run, known gaps, and the exact next roadmap item.
- If blocked by a product choice, record the question and choose no irreversible behavior on the user’s behalf.
