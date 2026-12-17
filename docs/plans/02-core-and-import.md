# Phase 02: Durable core and safe import

## Objective

Establish reliable standalone persistence and a conservative importer before feature work multiplies around the wrong data model.

## Read

`AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/DATA.md`, `docs/MIGRATION.md`, legacy `store.py`, `paths.py`, `progress.py`, `ops.py`, `view.py`, and model tests.

## Ordered slices

### 1. Core primitives

Add XDG path resolution, typed application errors, legacy-compatible string IDs/new UUIDs, UTC instants/local dates, and structured logging with secret/path redaction policy. Keep this headless. Test environment overrides and timestamp units.

### 2. SQLite foundation

Add exactly pinned/compatible `rusqlite` with bundled SQLite and small serialization/time/ID dependencies as needed. Implement one connection-owning worker, foreign keys, WAL, busy timeout, health check, immutable migrations, and pre-migration backup. Test concurrent command behavior and migration rollback. Do not expose a connection to GPUI.

### 3. Full durable schema

Translate `docs/DATA.md` into relational tables, constraints, indexes, and repository commands. Separate typed session sources, rebuildable caches, external files, and runtime state. Include foreign-key delete rules and legacy-ID uniqueness. Test every invariant before UI.

### 4. Legacy characterization fixtures

Create synthetic version-1 JSON and cache trees. Port representative existing JS/Python expectations plus cases the old tests miss. Preserve source quirks only where needed for accurate import; do not import destructive caps or invalid values silently.

### 5. Importer

Implement discovery from explicit roots, strict read-only source handling, validation/mapping, dry-run counts/warnings, nonempty destination refusal, transactional writes, and redacted JSON/human reports. Report notes as deliberately skipped without reading their contents. Import scan data only as cache. Never import passwords.

### 6. CLI

Add a `studia import` command using `clap` or an equally small argument parser. GUI startup must not call it implicitly. Return useful nonzero exit codes and no partial ready database.

## Acceptance

- Dry-run creates no destination artifacts and real import never changes source hashes.
- Full/empty/malformed/adversarial fixture reports are deterministic and accurate.
- Rollback and interrupted staging recovery are tested.
- IDs, timestamps, local days, history, order, bookmarks, progress, and downloads map correctly; notes remain untouched and are reported as skipped.
- Imported data does not depend on Omarchy, Python, or legacy cache paths.
- All repository checks and migration tests pass.

## Explicitly defer

Painting product screens, live timer behavior, playback, network imports, and ongoing legacy synchronization.
