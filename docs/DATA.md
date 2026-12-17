# Data model and invariants

## Canonical storage

Studia owns `$XDG_DATA_HOME/studia/studia.sqlite3` (fallback `~/.local/share/studia/studia.sqlite3`). Configuration that is genuinely user-editable may live in `$XDG_CONFIG_HOME/studia/`; preferences managed by the app can remain in SQLite. Cache and runtime files use their respective XDG directories. Resolve paths with one platform module and test environment overrides.

SQLite pragmas and migration rules are specified in `docs/ARCHITECTURE.md`. Preserve legacy string IDs during import; use UUIDs for newly created records. All timestamps name their unit and timezone. Store event instants as UTC and local study dates as ISO `YYYY-MM-DD` dates, not derived UTC dates.

## Logical entities

- `Habit(id, name, created_date, position, archived?)`
- `HabitLog(habit_id, local_date)` with a uniqueness constraint
- `Task(id, owner, text, tag, done, created_at, done_at, position)`; owner is global, course, roadmap, or stage
- `FocusSession(id, source, label, seconds, ended_at, local_date, external_key?)`
- `FocusArea(id, name, position)` and timer preferences
- `LibraryRoot(id, path, layout, position)`
- `Course(id, root/source identity, title, topic, cover, readily_tag, position)`
- `Lesson(id, course_id, source identity, title, ordinal, hidden, kind, availability)`
- `LessonProgress(lesson_id, position_seconds, duration_seconds, sequence, updated_at, seen, seen_at)`
- `Bookmark(id, lesson_id, at_seconds, text, created_at)`
- `Link(id, owner, kind, title, url_or_text, created_at, position, integration_metadata)`
- `Roadmap(id, title, readily_tag, position, view_preferences)`
- `RoadmapNode(id, roadmap_id, kind, referenced_course?, title, layout, position)`; initial kinds are stage/course/milestone and extensibility requires explicit progress semantics
- `RoadmapEdge(id, roadmap_id, from_node_id, to_node_id)`; directed prerequisite/sequence relation with acyclic-graph validation
- `Download(lesson_id, canonical_path, size, registered_at, state)`
- `LastPlayback(lesson_id, selected_at)`
- `CourseWatchDay(local_date, course_id, watched_seconds)`

The final SQL schema may split value objects and source-specific tables. It must retain owner type safety, ordering, uniqueness, graph integrity, and delete behavior. Canvas coordinates are presentation data and must not affect learning progress. Legacy stages become ordered nodes with chain edges. Outline order is deterministic even when graph branches. Do not dump opaque legacy JSON blobs into SQLite and call the migration complete.

## Notes — on hold

The owner uses Quiet MD for note-taking. Do not design or implement a Studia note editor, legacy note import, or Quiet MD integration until this is discussed and explicitly approved. Legacy note files remain untouched and are reported as deliberately skipped during import.

## Legacy identity and import

Preserve IDs exactly as strings, including local `root:relative/path` and web IDs. Keep separate legacy-ID uniqueness constraints so renamed files can be reconciled without collisions. Copy download registrations only after validating that paths still identify regular permitted files; report missing files without deleting anything. Preserve `.study-web` markers and downloaded media in place.

Import valid cached scan/duration data as rebuildable cache to avoid unnecessary probing and to retain offline-root course trees. Covers may be copied into Studia’s cache or regenerated; never make durable course metadata depend on a legacy cache path. Do not import legacy window geometry as an app requirement.

## Core invariants

- Habit completion is unique per habit/date. Streak counts through today when complete, otherwise begins yesterday.
- Task inline `#tag` behavior and text normalization are covered by golden tests. Imported data is not silently truncated to old UI caps.
- Session seconds are positive. Source distinguishes manual/focus/mpv records without fragile ID-prefix parsing.
- Video watch time contributes to daily consistency exactly once. The old `mpv:` IDs remain available as external dedupe keys during import.
- Natural focus completion logs target duration exactly once; reset discards unlogged time; break logs no focus time.
- A lesson report with `sequence <= stored sequence` is ignored. Position is finite, nonnegative, and clamped to known duration.
- Seen means EOF or position/duration meets the configured threshold. Marking unseen clears position and seen timestamp.
- Resume rewinds by the configured seconds; near the finish margin, replay starts at zero.
- Course progress excludes hidden/unavailable lessons. Article-only courses use pages seen rather than duration.
- Aggregated roadmap progress deduplicates courses appearing in multiple nodes. Node/edge deletion never deletes underlying course history.
- New roadmap edges preserve acyclicity and cannot cross roadmaps; validation and insertion are atomic. Continue chooses unfinished nodes whose predecessors are all complete, with deterministic topological tie-breaking. Missing referenced content is shown blocked/unresolved, never counted complete.
- Deleting downloaded files requires stop-before-delete and canonical-path containment; symlink and path-traversal attempts fail closed.

## Two streaks are different

**Daily consistency:** a date is active when its habit rules are met, tracked focus reaches the source threshold (15 minutes), or valid video watch time exists. Current/best streaks and the 14-week heatmap use this model.

**Course watch streak:** consecutive local dates meeting the configurable `streakMinutes` threshold from course watch-day totals. Do not substitute one algorithm for the other.

## Summary periods

Day means the local date. Week and Month mean trailing 7 and trailing 30 local dates, not calendar week/month boundaries. Preserve manual entries and video entries as distinguishable sources while aggregating them correctly.

## Schema v1 implementation (Phase 02 slices 1–3)

The logical entities above are implemented as `migrations/0001_initial_schema.sql`
(embedded via `include_str!`, applied transactionally in ascending `user_version`
order by `src/storage/mod.rs`, with a SQLite backup-API copy written before any
upgrade of a non-empty database). Conventions added by the implementation:

- Timestamps are stored as fixed-width UTC RFC 3339 text (`YYYY-MM-DDTHH:MM:SS.fffffffffZ`)
  so text order matches chronological order; local dates are ISO `YYYY-MM-DD` text.
- Every entity with a legacy counterpart has a nullable `legacy_id` with its own
  UNIQUE constraint, separate from the primary key (legacy text or fresh UUID).
- Delete rules: owned children CASCADE (`habit_logs`, lessons' progress/bookmarks/
  downloads/`last_playback`, roadmap nodes/edges, `course_watch_days`); references
  that must remain as unresolved records SET NULL (a node's referenced course, a
  course's library root, a session's focus area).
- `focus_sessions.source` is a CHECK-constrained enum (`manual`/`focus`/`video`) and
  imported video records keep `(source, external_key)` as a UNIQUE dedupe key.
- Roadmap edges use opaque IDs (UUIDs for new edges) with a
  `UNIQUE(roadmap_id, from_node_id, to_node_id)` constraint, composite foreign keys
  that prevent cross-roadmap edges, and acyclicity enforced by
  `storage::repo::add_roadmap_edge` inside the insertion transaction (including
  self-loop and duplicate rejection). Canvas coordinates are nullable `layout_x`/
  `layout_y` REAL columns and never affect progress.
- Polymorphic owners (tasks/links) store `owner_kind` + nullable `owner_id` with a
  CHECK tying nullability to `global`; existence of course/roadmap/stage owners is
  enforced by repository code because one column cannot foreign-key three tables.
- `probe_cache` is the rebuildable ffprobe cache keyed by path/size/mtime; deleting
  it must not affect durable progress. The imported scan cache follows in the
  importer slice as its own migration if needed.
- `timer_preferences` is a seeded single-row table; small managed settings live in
  `app_preferences(key, value, updated_at)`.

## Backup and recovery

Before each schema migration, create a consistent SQLite backup using the SQLite backup API or a safe equivalent. Importers write only to a new empty destination. Errors leave the previous database usable. A future export feature is desirable but is not a substitute for transactional writes and tested migration recovery.
