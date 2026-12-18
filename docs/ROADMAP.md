# Roadmap

This is the only implementation progress tracker. Briefs live in `docs/plans/`. Update this file and parity rows in the same change. Checkboxes mean verified behavior, not files merely created.

## Current position

**Checkpoint 2026-12-18 (wrapped for usage limits; see `docs/HANDOFF.md` for exact hashes):** `main` = `58e0fa9` (green, 120 tests). **Phase 00 complete; all Phase 01 spikes complete; Phase 02 COMPLETE except the manual real-data-copy rehearsal (still pending owner-run, checkbox below left open); Phase 03 in progress; Phase 04 headless timer drafted on an unmerged branch pending review fixes.** Two unmerged work-in-progress branches exist: `phase03-theme-shell` @ `23b979b` (production theme/primitives/shell + slim-UI fixes; checks green at 149 tests; awaiting Codex review + native capture before merge) and `phase04-timer-domain` @ `eb63abf` (headless timer domain/services + ADR 0007; reviewed baseline `f9dab25` passed 151 tests but Codex SOL returned CHANGES REQUIRED with 5 blockers; `eb63abf` is a partial, unreviewed fix attempt that only `cargo check`s). No Phase 03/04 checkboxes below are newly checked; nothing is merged to `main` from this session.

**Earlier position:** **Phase 00 complete; all Phase 01 spikes complete; Phase 02 COMPLETE except the manual real-data-copy rehearsal (still pending owner-run, checkbox below left open).** The project identity, private/proprietary direction, agent instructions, Quiet-informed design foundation, architecture, import contract, parity inventory, and verified native GPUI window exist. Items 1–6 are merged to `main`: the headless durable core (XDG paths, typed errors, strong IDs/domain dates, single-worker SQLite, schema v1+v2), the synthetic Study v1 characterization fixtures, the read-only transactional importer, `studia import` CLI, schema v2 import-support tables with timestamp/date trigger guards, repository owner validation/cleanup, and secret-safe redaction. There are no product features yet. Synthetic fixtures cover the synthetic cases; the manual rehearsal against a COPY of real legacy data has **not** been run and remains owner-run pending — do not claim it done (never commit real data/reports).

Phase 01 spike status (merged to `main`): the Light/dark theme/component gallery spike is verified (`docs/spikes/theme-gallery.md`); embedded playback feasibility is proven via the libmpv software-frame (SW) path (`docs/spikes/embedded-playback.md`, spike crate `spikes/embedded-player/`), but ADR 0004 remains **Proposed** pending the owner's production decision (accept SW vs. fork GPUI) — it is not accepted. The native roadmap canvas/outline interaction spike is verified (`docs/spikes/roadmap.md`, spike crate `spikes/roadmap/`). The preferred zero-copy external-texture path was rejected for pinned GPUI 0.3.0. Performance findings and production boundaries from all three spikes are recorded in the spike docs; the spike crates remain standalone and outside the release path.

**Next task:** finish + review + merge `phase03-theme-shell` (`23b979b`), finish the 5 Codex blockers on `phase04-timer-domain`, then Today UI wiring. `phase03-today-domain` (`6174f13`, approved) is merged to `main` (merge `1b3989f`, no conflicts): the headless Today domain/services are done, while UI wiring is still pending (see Phase 03 below — UI items remain unchecked). Slices 5–6 delivered the importer (`src/importer.rs`: explicit fixture-layout roots, read-only sources, dry-run/report, destination refusal, staged single-transaction publish with rollback, notes skipped without reading, passwords never imported, scan cache to `probe_cache`), the `studia import` CLI (handled before GPUI; no auto-import on GUI launch), schema v2, repository owner-validation/delete-cleanup hardening, and `src/redact.rs` secret-safe previews. All assigned core reviewer gaps are landed (see `docs/HANDOFF.md`). Still outstanding and explicitly open: the manual import rehearsal against a COPY of real legacy data, pending owner-run before calling migration complete (never commit that data/report; fixtures cover synthetic cases only). The pending ADR 0004 owner decision does not block Phase 03, but do not commit to production embedded playback until the owner decides it.

## Phase 00 — Foundation and executable plans

- [x] Select name, scope, platform, import, and rewrite strategy
- [x] Create Rust/GPUI package and minimal native window
- [x] Add agent instructions, extension guide, and project-local design skill
- [x] Inspect Quiet MD and establish light/dark/system design direction
- [x] Define visual DAG roadmaps, richer time insights, and embedded playback gate
- [x] Put notes and Quiet MD integration on explicit hold
- [x] Initialize git on `main` and create a private GitHub remote
- [x] Pass format, tests, clippy, check, and native-window smoke verification

## Phase 01 — Feasibility and interaction spikes

Brief: [`01-technical-spikes.md`](plans/01-technical-spikes.md)

- [ ] Timeboxed libmpv ↔ GPUI external-texture spike on owner’s Wayland hardware
- [ ] Playback resize/seek/pause/volume/shutdown/frame-pacing evidence and ADR resolution
- [x] Native roadmap canvas/outline interaction prototype with synthetic data only
- [x] Light/dark component gallery and semantic theme resolver prototype
- [x] Record performance findings and production boundaries; keep spikes out of release path

**Exit (partially met):** embedded playback feasibility is proven on the SW path and escalated to the owner for the ADR 0004 production decision (accept SW vs. fork GPUI), which is still pending — so production embedded playback is not decided or claimed. Roadmap/theme approaches have native evidence. No fake production claims.

## Phase 02 — Durable core and safe import

Brief: [`02-core-and-import.md`](plans/02-core-and-import.md)

- [x] XDG paths, typed errors, domain IDs/dates, secret-safe tracing/redaction (`src/redact.rs`, landed with the importer slice)
- [x] SQLite worker, WAL/foreign keys/busy timeout, migrations and backup
- [x] Durable schema including roadmap DAG/layout and typed time sources
- [x] Synthetic golden fixtures (`tests/fixtures/study-v1/`, `EXPECTED.md` manifest + honesty tests; read-only legacy parsers landed with the importer slices below)
- [x] Dry-run/report, transactional import, destination refusal; notes deliberately skipped (importer slice 5)
- [x] Import CLI and rollback/source-immutability tests (importer slice 6)
- [ ] Manual rehearsal against a COPY of real legacy data (owner-run, still pending; never commit that data/report — synthetic fixtures cover synthetic cases only)

**Exit (otherwise complete; real-data rehearsal pending):** synthetic fixtures verify import behavior against synthetic cases. Still open: a copied representative legacy installation imports accurately and works without legacy caches/files (except user-owned media/downloads) — that real-data-copy rehearsal has **not** been run yet and remains owner-run pending, so do not claim it done.

## Phase 03 — Today and tasks

Brief: [`03-daily-focus-summary.md`](plans/03-daily-focus-summary.md)

Status: slice 1 (theme/primitives/shell) is on unmerged `phase03-theme-shell` `23b979b` (checks green, awaiting Codex review + native capture of the slimmed UI); Today UI wiring still pending after merge.
- [ ] Quiet-inspired native navigation and shared light/dark/system UI primitives
- [x] Habits CRUD/toggle, Today/Yesterday, created-date and streak rules (headless domain/services landed in `phase03-today-domain`; UI wiring pending)
- [x] Task CRUD/done/clear, inline tags, filters, global tag operations (headless domain/services landed in `phase03-today-domain`; UI wiring pending)
- [ ] Empty/error/loading states and complete keyboard workflows

## Phase 04 — Timer

Brief: [`03-daily-focus-summary.md`](plans/03-daily-focus-summary.md)

Status: headless state machine/recovery/logging/areas/presets implemented on unmerged `phase04-timer-domain` (ADR 0007; codex review of `f9dab25` returned CHANGES REQUIRED, partial fix attempt `eb63abf` unreviewed). UI, hourglass, notifications, and platform clock adapter not started.
- [ ] Application-owned Focus/Break/Stopwatch state machine
- [ ] Monotonic timing, checkpoint recovery, exactly-once completion
- [ ] Presets, custom areas, logging, reset, notifications
- [ ] Dot-matrix hourglass, reduced motion, compact navigation status

## Phase 05 — Time insights

Brief: [`03-daily-focus-summary.md`](plans/03-daily-focus-summary.md)

- [ ] Manual time entry CRUD and validation
- [ ] Day/trailing-7/trailing-30 totals and per-label distributions
- [ ] Heatmap, current/best consistency, and separate course-watch streak
- [ ] Polished chronological activity timeline and editable session history
- [ ] Native light/dark visual review of dense, empty, and mixed-source states

**Exit:** focus/manual/video time reconciles exactly, looks intentional, and remains understandable without color alone.

## Phase 06 — Local library

Brief: [`06-library-and-playback.md`](plans/06-library-and-playback.md)

- [ ] Roots/layouts, scanner, natural sorting, chapters, loose videos
- [ ] Background duration probing and rebuildable caches
- [ ] Move detection preserving IDs, metadata, and progress
- [ ] Library/course views, search/filter, metadata/cover editing
- [ ] Lesson ordering/hiding/watched state and progress calculations

## Phase 07 — External playback and progress core

Brief: [`06-library-and-playback.md`](plans/06-library-and-playback.md)

- [ ] Backend-independent playback commands/state and external mpv adapter
- [ ] Position/seen/resume/report sequencing and last-played behavior
- [ ] Watch-time accounting and exactly-once summary integration
- [ ] Bookmarks and Continue across courses/roadmaps
- [ ] Actionable missing-tool and playback-error handling

## Phase 08 — Visual roadmaps and course organization

Brief: [`08-content-and-roadmaps.md`](plans/08-content-and-roadmaps.md)

- [ ] Course tasks, links/snippets, local files (notes remain on hold)
- [ ] DAG node/edge commands, cycle prevention, legacy chain import
- [ ] Production canvas editor: nodes, connections, arrange, pan/zoom, undo
- [ ] Synchronized accessible outline/list and all keyboard operations
- [ ] Course/roadmap progress bars, deduplicated rollups, Continue
- [ ] Resolve Readily support explicitly

**Exit:** creating a branching learning path is enjoyable and its progress remains as trustworthy as the original linear model.

## Phase 09 — Embedded player

Brief: [`09-embedded-player.md`](plans/09-embedded-player.md)

- [ ] Production media backend behind the Phase 07 playback contract
- [ ] Native in-view video, resizing/fullscreen, clean lifecycle, frame pacing
- [ ] Seek/volume/speed/subtitles/audio tracks and keyboard controls
- [ ] Resume/bookmarks/watch-time parity independent of render FPS
- [ ] External-player preference/fallback and buffering/error states

**Exit:** the ADR 0004 capability matrix passes on real hardware. No overlaid foreign window counts as embedded.

## Phase 10 — Web courses and downloads

Brief: [`10-web-and-downloads.md`](plans/10-web-and-downloads.md)

- [ ] yt-dlp video/playlist import, refresh, streaming options
- [ ] Bounded tutorial-site TOC parsing and secure direct fetching
- [ ] Resumable downloads, progress, cancellation, safe deletion
- [ ] Protected-source secret handling and redaction
- [ ] Offline/unavailable/downloaded fallback behavior

## Phase 11 — Settings, polish, and release

Brief: [`11-release.md`](plans/11-release.md)

- [ ] Complete settings, window behavior, notifications, tool diagnostics
- [ ] Keyboard/accessibility/responsive/reduced-motion audit
- [ ] Native light/dark/system review at default/minimum window sizes
- [ ] Real-data-copy import rehearsal and migration backup/recovery
- [ ] Packaging, desktop entry, icon, installation/troubleshooting docs
- [ ] All parity rows resolved and full verification green

**Exit:** a fresh Linux user can install, optionally import, plan, focus, watch, and track learning without Omarchy or Python. Notes are excluded until separately approved.
