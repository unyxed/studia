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

Documentation, a minimal compile-targeted GPUI window, the merged Phase 01 spikes (`spikes/theme-gallery/`, `spikes/embedded-player/`, `spikes/roadmap/` — evidence crates outside production paths), and Phase 02 items 1–6 merged to `main` (Phase 02 COMPLETE except the manual rehearsal against a COPY of real legacy data, still pending owner-run — synthetic fixtures cover synthetic cases only): headless core primitives (`src/paths.rs` XDG resolution with `studia` dirs and env-override tests, `src/error.rs` typed `StudyError`, `src/ids.rs` strong string IDs preserving legacy formats with UUID generation for new records, `src/time.rs` UTC instants/local dates on `jiff` with DST/midnight-safe conversions), a single connection-owning SQLite worker (`src/storage/mod.rs`, rusqlite bundled, WAL/foreign keys/busy timeout, health check), `user_version`-driven ordered migrations embedded from `migrations/0001_initial_schema.sql` with pre-migration backups via the SQLite backup API, the full v1 durable schema per `docs/DATA.md` (roadmap DAG with opaque UUID edge IDs and repository-enforced acyclicity, typed manual/focus/video session sources with external dedupe keys, separate `legacy_id` uniqueness, ordering columns, documented FK delete rules), and initial repository commands (`src/storage/repo.rs`) proving those invariants; plus the synthetic Study v1 characterization fixtures (`tests/fixtures/study-v1/`, `EXPECTED.md` manifest, `tests/import_fixtures.rs` honesty tests), and the Phase 02 importer slices 5–6 merged to `main` (`phase02-importer` `1512740`, merge `f119da9`, reviewer APPROVED): the read-only legacy importer (`src/importer.rs`) with dry-run/report counts per fixture, staged single-transaction writes with destination refusal and rollback (no ready DB on error), notes counted-but-never-read, web passwords never imported (URLs stripped/redacted via `src/redact.rs`), scan cache into `probe_cache`/`scan_docs`, and the `studia import` CLI handled in `src/main.rs` before GPUI (GUI launch never auto-imports). Schema v2 (`migrations/0002_import_support_and_timestamp_guards.sql`) adds importer tables/columns (`library_folders`, `web_sources`, `scan_docs`, lesson provenance columns, `probe_cache.error`) and DB-level timestamp/date format trigger guards (SQLite cannot add CHECKs to existing tables; see `docs/DATA.md`). Repository hardening landed too: polymorphic task/link owner validation and owner-delete cleanup in `src/storage/repo.rs`. Mapping decisions are documented in `docs/MIGRATION.md`. No habits/timer/summary/library features, roadmap editor UI, or production playback implementation exists yet. Phase 00 is complete; all Phase 01 spikes are complete: theme/component gallery verified, embedded playback feasibility proven via the libmpv SW frame path (ADR 0004 still Proposed pending the owner SW-vs-fork decision), and the native roadmap canvas/outline interaction spike verified (`docs/spikes/roadmap.md`). Performance findings and production boundaries are recorded in the spike docs.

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

Phase 02 items 1–4 merged to `main` on 2026-12-17: `phase02-core` (`fb90e74`, merge `e5a7657`, reviewer approved with the nonblocking gaps listed under Next exact action) and `phase02-fixtures` (`3264846`, merge `471800d`; the only conflicts were `Cargo.toml`/`Cargo.lock`, resolved keeping all deps — core `jiff`/`rusqlite`/`thiserror`/`uuid` (+ dev `rusqlite`/`tempfile`) and fixtures dev `serde_json` — with the lock regenerated via `cargo check`). The two fixture `EXPECTED.md` reviewer corrections were re-verified post-merge by `cargo test --test import_fixtures` (2 passed, manifest/array-count and mpv-total consistency). Post-merge root checks passed: `cargo fmt --check`, `cargo test` (41 unit + 10 `core_storage` + 2 `import_fixtures`), `cargo clippy --all-targets -- -D warnings`, `cargo check`, `git diff --check` (target dir `/home/unyxed/.cache/studia-main-target` used to avoid `/tmp` quota).

Reviewer-blocker fixes (path-overlap guards, atomic no-replace publish with pre-publish report write, trigger COALESCE NULL semantics, scheme-less/fragment redaction, download symlink containment, transactional owner deletes, lesson-identity dedupe) are included on `phase02-importer`. Phase 02 importer slices 5–6 merged to `main` on 2026-12-17 (`1512740`, merge `f119da9`, no conflicts, reviewer APPROVED). Post-merge root checks passed with `CARGO_TARGET_DIR=/home/unyxed/.cache/studia-main-target`: `cargo fmt --check`, `cargo test` (101 tests: 62 unit + 10 `core_storage` + 2 `import_fixtures` + 20 `importer` + 7 `core_hardening`), `cargo clippy --all-targets -- -D warnings`, `cargo check`, `git diff --check`, and smoke `studia import --help` exits 0. Importer tests cover every fixture (dry-run no-writes, counts vs `EXPECTED.md`, source-hash immutability), real-import queries, rollback/destination refusal, path overlaps, publish races, downloads, and temp-HOME CLI runs. The manual real-data-copy rehearsal has **not** been run yet and remains pending owner-run (synthetic fixtures cover synthetic cases only).

GitHub API confirms visibility `PRIVATE`, `isPrivate: true`, and default branch `main`.

## Next exact action

1. Merge `phase03-theme-shell`, then Today UI wiring. The headless Today domain/services (`phase03-today-domain` `6174f13`, approved) are merged to `main` (merge `1b3989f`, no conflicts); UI wiring is still pending, so the ROADMAP Phase 03 UI items remain unchecked. Phase 03 brief: `docs/plans/03-daily-focus-summary.md`. Outstanding before calling migration complete (see `docs/MIGRATION.md`): one manual import rehearsal against a **copy** of real legacy data, still pending owner-run — keep that `docs/ROADMAP.md` checkbox open, do not claim it done, and never commit that data or its report. Synthetic fixtures cover synthetic cases only.
2. Core reviewer nonblocking gaps assigned to the importer are landed: polymorphic-owner validation + owner-delete cleanup and invariant tests (`src/storage/repo.rs`, `tests/core_hardening.rs`), DB-level timestamp/date guards as trigger-based format enforcement in migration v2 (literal CHECKs cannot be added to existing SQLite tables; typed `InstantUtc`/`LocalDate` remain the repository boundary), and secret-safe redaction/truncated error previews (`src/redact.rs`, used by importer reports and time-parse errors). The binary still uses `env_logger` for GUI logging; importer reporting goes through the redaction helper instead of log lines.
3. Owner decision still pending: accept the libmpv SW path for production (ADR 0004 Option A) or fork GPUI for zero-copy (Option B). This does not block Phase 03 (Today/tasks + production theme system), but do not claim ADR 0004 accepted, do not commit to production embedded playback, and do not add `gpui_interop` as if it supported pinned GPUI until the owner decides.

## Hazards

- Never modify/import-write legacy Study files or the user’s Quiet library.
- Never commit real imported data/reports or secrets.
- Do not silently reduce roadmap behavior to linear stages or drop progress bars.
- Do not add unsafe FFI under the core crate’s `unsafe_code = "forbid"`; use a separately justified narrow adapter.
- Keep roadmap and playback status honest: they are designs/spikes, not implemented features.
- Reviewer nonblocking gap (roadmap spike, resolved in schema v1): the production schema uses opaque/UUID edge IDs; the spike's `edge_id` simply concatenates node ids (`"{from}->{to}"` in `spikes/roadmap/src/lib.rs`) — do not carry that scheme into production persistence.
