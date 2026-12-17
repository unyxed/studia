# Legacy Study import

## Contract

Import is an explicit, one-way operation from the Omarchy plugin’s data into a new Studia database. It is never triggered merely by launching the app. Studia does not watch, update, lock, or write legacy files afterward.

The initial interface should be a CLI such as:

```bash
studia import --from /path/to/copy-of-legacy-root --dry-run --report import-report.json
studia import --from /path/to/copy-of-legacy-root --report import-report.json
```

A GUI wizard may call the same service later. Path discovery can reproduce standard XDG locations only when the user confirms them; tests use explicit fixture roots and environment overrides.

## Source files

Read, as available:

- `~/.local/share/omarchy/study/data.json`
- `$XDG_CONFIG_HOME/study/config.json` and `library.json`
- `$XDG_CONFIG_HOME/study/notes/*.md` only to report their presence as deliberately skipped; do not read their contents
- `$XDG_STATE_HOME/study/state.json`
- `$XDG_CACHE_HOME/study/scan.json` and cached covers
- Download registrations and `.study-web` relationships, without executing media or scripts

Document in the report which files were found. Missing optional sources are warnings, not silent success.

## Safety and atomicity

1. Resolve and open sources read-only. Never follow a source path into an unintended write.
2. Refuse an existing non-empty Studia destination. Repeat imports into the same database are not merge operations.
3. Dry-run performs parsing, validation, mapping, and counts without creating the final database.
4. Stage the new database in the destination filesystem. Use one SQLite transaction for durable records.
5. On any error, roll back and clean only Studia-created staging files. Sources remain byte-for-byte unchanged.
6. Publish the database only after all required mapping succeeds; never expose a partial database as ready.
7. Write a report containing counts, warnings, skipped records and reasons, source versions, and destination schema version. Redact URLs with credentials and all passwords.

## Mapping rules

- Preserve valid legacy IDs, local dates, event timestamps, order, progress sequences, seen state, bookmarks, roadmap references, and download paths.
- Map each legacy roadmap/stage to nodes, each ordered course reference to a course node connected in deterministic order, and stage-owned tasks/links to their corresponding stage node. Preserve legacy owner identity so references are not ambiguous.
- Do not silently apply plugin normalization caps (30 habits, 200 tasks, 2,000 sessions, etc.) during import. Invalid records are reported with explicit reasons.
- Never import plaintext web passwords. Report that protected sources require reauthentication.
- Map legacy `mpv:` session IDs to typed video-source records while retaining a unique external key for deduplication.
- Import both focus sessions and course watch-day data without double-counting watch time in summaries.
- Do not import notes. Report their presence as deliberately skipped without reading or changing them; a future notes/Quiet MD decision is required first.
- Import valid scan/duration information only as cache. Durable records remain valid if the cache is deleted.
- Preserve custom lesson titles/order/hidden state and course metadata even when a referenced file is temporarily offline.
- Missing courses/lessons referenced by durable metadata should be retained as unresolved records or explicitly reported, not silently cascade-deleted.

## Required tests

Create synthetic golden fixtures covering: empty install; full install; malformed JSON; unknown fields; duplicate IDs; invalid dates/timestamps; oversized histories; missing/offline roots; local and web courses; moved lessons; article courses; deliberately skipped notes; downloads; protected sources; out-of-order mpv progress; and both streak datasets.

For each fixture verify dry-run writes nothing, report counts are accurate, source hashes do not change, destination rejection works, rollback leaves no ready database, and imported queries preserve the expected behavior. Run at least one manual import against a **copy** of real data before calling migration complete; never commit that data or its identifying report.

## Implementation (Phase 02 slices 5–6)

The importer (`src/importer.rs`, CLI `studia import --from <root> [--dry-run]
[--report <path>] [--dest <db>]` in `src/main.rs`) implements the contract
above against the fixture layout. GUI launch never imports. Decisions where
the legacy formats are ambiguous:

- **Layout.** Source root mirrors the fixture tree: `config/study/{config,library}.json`,
  `state/study/state.json`, `cache/study/scan.json`, optional
  `cache/study/covers/` (presence noted only; cover binaries are not copied —
  `courses.cover_path` keeps the legacy path string), notes counted by directory
  entry only (contents never opened), and `share/omarchy/study/data.json`.
- **Fatal vs. warning.** Malformed or non-object durable sources
  (config/library/state/data) are fatal with a report naming the file. A
  malformed `scan.json` is a loud warning and imports as an empty cache
  (rebuildable), per the fixture contract. A real run with no valid sources at
  all refuses to publish an empty database. Unknown fields warn once per
  object and are dropped. Duplicate IDs keep the first *valid* occurrence.
  Legacy UI caps are never applied.
- **Path-overlap guards.** Before any parsing or writing, canonicalized
  destination and report paths are refused when they equal a legacy source
  file, lie inside the source root, or name the same file as each other
  (symlinked-parent and `..` spellings included). Canonicalization
  follows kernel semantics: the longest existing raw prefix is
  canonicalized as spelled (so `link/..` climbs from the symlink target,
  not the link's parent) and only the non-existent suffix is reduced
  against that symlink-free prefix. Legacy files therefore cannot be
  overwritten via `--dest` or `--report` in any spelling.
- **Atomicity.** A non-empty destination (directory or symlink included) is
  refused before staging; a zero-byte placeholder is claimed by inode and
  replaced only if it is still that exact file at publish time. Real runs
  stage beside the destination, insert everything in one SQLite transaction
  (roadmap edges are validated with the same pure acyclicity rule the
  repository uses, then inserted inside that transaction with fresh UUID
  edge IDs), integrity-check, checkpoint, write the report (atomically, via
  temp-file + rename), then publish with a no-replace hard link — a file
  created at the destination during staging makes publication fail and
  stays intact. If the pre-publish report write fails, staging is discarded
  and nothing is published; if publication itself fails, the report is
  rewritten best-effort to record the error. Any failure deletes only
  staging files; no ready database is exposed and success is never claimed
  for an unpublished import. Dry runs create no destination or parent dirs.
- **Timestamps.** Epoch-millisecond integers (`data.json`) and ISO strings
  (library/state/scan) are normalized to the UTC fixed-width storage form;
  local dates (`createdDate`, habit-log keys, session `date`, watch-day keys)
  are preserved verbatim as calendar dates, never re-derived. Negative or
  non-numeric epoch values and invalid ISO/local dates skip the record with a
  warning — no `Date.now()` fallbacks, no clamping (positions above duration
  are preserved, matching the stored legacy state).
- **Owned-task creation times.** Legacy course/roadmap/stage tasks carry no
  `createdAt` (only `doneAt`). Because `tasks.created_at` is NOT NULL, they
  import with the epoch sentinel `1970-01-01T00:00:00.000000000Z` rather than a
  fabricated or wall-clock time; global tasks keep their real epoch-ms
  `createdAt`, and a completed global task without `doneAt` stays NULL. An
  open task's stray `doneAt` warns and is dropped.
- **Sessions.** `mpv:` IDs become `source='video'` rows with the legacy ID as
  both PK/`legacy_id` and `(source, external_key)` dedupe key. All other legacy
  sessions import as `source='manual'` (the legacy format cannot distinguish
  timer-focus records; new timer sessions will use `focus`), matched to a
  focus area by case-insensitive label equality when one exists. Watch-days
  import only into `course_watch_days`; they never create sessions, so video
  time is counted once (sessions for totals, watch-days for the streak).
- **Progress/bookmarks.** Fractional positions/durations/`at` are preserved.
  `seen=false` with a stray `seenAt` warns and drops the timestamp (schema
  requires NULL); `seen=true` without a valid `seenAt` skips the entry.
  Progress or library metadata for lessons absent from the scan retains an
  `availability='unavailable'` lesson (one unresolved-reference warning per
  lesson); a watch-day for an unknown course retains a stub course row so the
  history is not lost.
- **Courses/lessons.** Scan supplies structure; library overrides supply
  title/topic/readilyTag/cover/hidden; library course `order` defines lesson
  ordinals (unlisted lessons follow in scan order). Absolute library roots
  that do not exist warn once as offline (metadata retained, lessons marked
  unavailable); `~/` roots are not probed because the source root is a copy.
  Folders import from `library.json` only (scan folder maps are cache
  classification). Local lesson `source_identity` is the scan relpath.
- **Web.** `library.web` definitions/sources import into `web_sources` with
  URLs stored credential-free (`requires_auth=1` when a password field was
  present; the count is reported, the value never is). Lesson source URLs get
  the same stripping; reports show the `https://***@host/...` redacted form.
  Focus areas are imported by name before sessions so label matching works.
- **Scan cache.** Durations import only into `probe_cache` (path = scan file
  key). Web entries lacking size/mtime store 0s; `probed_at` falls back to the
  owning root's `scannedAt`, then the epoch. Probe-error entries keep their
  duration with the new `error` column and a warning. Scan docs import into
  `scan_docs`. Deleting cache tables never affects durable progress.
- **Roadmaps.** Each stage becomes a stage node keeping its legacy ID; each
  `courseIds` reference (deduped within a stage) becomes a course node with a
  fresh UUID node ID (repeated courses across stages get distinct nodes).
  Edges: consecutive stages chain, each stage points at its first course node,
  and course nodes chain in `courseIds` order. Unresolved references become
  course nodes with no referenced course (blocked for Continue). Stage tasks
  stay owned by their stage node; roadmap/course tasks and links keep their
  owners; snippet `truncated`/`readilySavedAt` extras land in `links.metadata`.
- **Downloads.** A registration imports only when its path canonicalizes to a
  regular file whose canonical location is exactly the canonical registered
  directory plus the registered file name — a final-component symlink
  escaping that directory is skipped, never followed out (symlinks in the
  directory path itself are fine); relative registrations resolve against
  the source root. The stored path is the canonical one and the legacy size
  is preserved. Missing/non-file/escaping paths warn by lesson ID (no path
  in the report) and touch nothing.
- **Lesson identity collisions.** Lessons are deduped in the plan on the
  schema's `(course_id, source_identity)` UNIQUE key: a later lesson whose
  source identity collides with an earlier lesson in the same course (under
  a different ID) is skipped with a warning — along with its bookmarks and
  progress — instead of failing the whole transaction at write time.
- **Prefs.** `data.prefs` focus/break minutes (invalid values warn and fall
  back to 25/5) update the seeded `timer_preferences`; `lastLabel` (empty
  warns, defaults `Focus`), config `streakMinutes`, `seenThreshold`, and
  `resumeRewind` land in `app_preferences`. Legacy `window` is reported as
  ignored when non-empty.

Report counts are the keys produced by `Plan::counts` in `src/importer.rs`
(dry-run and real runs share them); `tests/importer.rs` asserts them per
fixture against `EXPECTED.md`, plus source-hash immutability, rollback,
destination refusal, and CLI behavior. The manual rehearsal against a copy of
real data (above) is still outstanding and must not be committed.
