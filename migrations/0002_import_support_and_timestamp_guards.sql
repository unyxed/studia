-- Studia schema v2: importer support tables/columns and DB-level
-- timestamp/date format guards (Phase 02 slices 5-6).
--
-- * `lessons` gains scan-source columns (group, redacted source URL, site,
--   external id) so web/local lesson provenance survives import without
--   storing credential-bearing URLs.
-- * `probe_cache` gains an `error` column: a cached probe failure is kept
--   as rebuildable cache metadata (with its message) instead of being
--   mistaken for a successful 0-second probe.
-- * `library_folders`, `web_sources`, and `scan_docs` hold the durable
--   folder layouts, credential-free web source definitions, and cached
--   course documents the legacy importer needs.
-- * Timestamp/date CHECKs cannot be added to existing SQLite tables with
--   ALTER TABLE, so equivalent BEFORE INSERT/UPDATE triggers enforce the
--   storage formats from v1: instants are fixed-width UTC RFC 3339
--   (`YYYY-MM-DDTHH:MM:SS.fffffffffZ`, 30 chars) and local dates are real
--   calendar `YYYY-MM-DD` dates. The `strftime` round-trip comparison
--   rejects impossible dates (e.g. 2026-02-30 normalizes to 2026-03-02 and
--   therefore compares unequal) and garbage (where `strftime` returns NULL
--   the comparison is wrapped in `COALESCE(..., 0)` so a NULL result is
--   treated as invalid instead of silently passing the WHEN clause).
--   Repository code additionally validates through the typed
--   `InstantUtc`/`LocalDate` boundary; these triggers are the
--   database-level backstop for raw writes.
--   NOTE: this migration is corrected in-place on the unmerged
--   phase02-importer branch (the COALESCE fix above landed before the
--   branch merged); once merged/released it must never be edited again --
--   later fixes go in a new forward migration.

ALTER TABLE lessons ADD COLUMN group_name TEXT NOT NULL DEFAULT '';
ALTER TABLE lessons ADD COLUMN source_url TEXT;
ALTER TABLE lessons ADD COLUMN site TEXT;
ALTER TABLE lessons ADD COLUMN external_id TEXT;
ALTER TABLE probe_cache ADD COLUMN error TEXT;

CREATE TABLE library_folders (
    id         TEXT PRIMARY KEY,
    legacy_id  TEXT UNIQUE,
    root_id    TEXT REFERENCES library_roots (id) ON DELETE SET NULL,
    layout     TEXT NOT NULL DEFAULT 'folders',
    position   INTEGER NOT NULL
);
CREATE INDEX library_folders_position_idx ON library_folders (position);

-- Credential-free web source definitions. `url` never contains userinfo
-- or secret query parameters (the importer strips them); `requires_auth`
-- records that the legacy source had a password, which is never imported.
CREATE TABLE web_sources (
    course_id    TEXT NOT NULL REFERENCES courses (id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    kind         TEXT NOT NULL,
    url          TEXT NOT NULL,
    requires_auth INTEGER NOT NULL DEFAULT 0 CHECK (requires_auth IN (0, 1)),
    added_at     TEXT,
    PRIMARY KEY (course_id, position)
);
CREATE INDEX web_sources_course_idx ON web_sources (course_id);

-- Cached non-lesson documents inside a course folder (e.g. notes.pdf).
-- Rebuildable catalog metadata only; deleting it loses no progress.
CREATE TABLE scan_docs (
    course_id  TEXT NOT NULL REFERENCES courses (id) ON DELETE CASCADE,
    relpath    TEXT NOT NULL,
    name       TEXT NOT NULL DEFAULT '',
    size_bytes INTEGER NOT NULL DEFAULT 0 CHECK (size_bytes >= 0),
    ext        TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (course_id, relpath)
);

-- Local-date guards (YYYY-MM-DD, real calendar dates).
CREATE TRIGGER trg_habits_created_date_insert
BEFORE INSERT ON habits
WHEN NOT (length(NEW.created_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.created_date) = NEW.created_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid created_date format'); END;
CREATE TRIGGER trg_habits_created_date_update
BEFORE UPDATE OF created_date ON habits
WHEN NOT (length(NEW.created_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.created_date) = NEW.created_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid created_date format'); END;

CREATE TRIGGER trg_habit_logs_local_date_insert
BEFORE INSERT ON habit_logs
WHEN NOT (length(NEW.local_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.local_date) = NEW.local_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid local_date format'); END;
CREATE TRIGGER trg_habit_logs_local_date_update
BEFORE UPDATE OF local_date ON habit_logs
WHEN NOT (length(NEW.local_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.local_date) = NEW.local_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid local_date format'); END;

CREATE TRIGGER trg_focus_sessions_local_date_insert
BEFORE INSERT ON focus_sessions
WHEN NOT (length(NEW.local_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.local_date) = NEW.local_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid local_date format'); END;
CREATE TRIGGER trg_focus_sessions_local_date_update
BEFORE UPDATE OF local_date ON focus_sessions
WHEN NOT (length(NEW.local_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.local_date) = NEW.local_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid local_date format'); END;

CREATE TRIGGER trg_course_watch_days_local_date_insert
BEFORE INSERT ON course_watch_days
WHEN NOT (length(NEW.local_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.local_date) = NEW.local_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid local_date format'); END;
CREATE TRIGGER trg_course_watch_days_local_date_update
BEFORE UPDATE OF local_date ON course_watch_days
WHEN NOT (length(NEW.local_date) = 10 AND COALESCE(strftime('%Y-%m-%d', NEW.local_date) = NEW.local_date, 0))
BEGIN SELECT RAISE(ABORT, 'invalid local_date format'); END;

-- Instant guards (fixed-width UTC storage form). Each expression checks:
-- total length 30, 'T' at 11, '.' at 20, 'Z' at 30, a strftime round-trip
-- of the first 19 chars (rejects impossible dates/times), and nine
-- fractional digits.
CREATE TRIGGER trg_focus_sessions_ended_at_insert
BEFORE INSERT ON focus_sessions
WHEN NOT (
    length(NEW.ended_at) = 30
    AND substr(NEW.ended_at, 11, 1) = 'T'
    AND substr(NEW.ended_at, 20, 1) = '.'
    AND substr(NEW.ended_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.ended_at, 1, 19)) = substr(NEW.ended_at, 1, 19), 0)
    AND trim(substr(NEW.ended_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid ended_at format'); END;
CREATE TRIGGER trg_focus_sessions_ended_at_update
BEFORE UPDATE OF ended_at ON focus_sessions
WHEN NOT (
    length(NEW.ended_at) = 30
    AND substr(NEW.ended_at, 11, 1) = 'T'
    AND substr(NEW.ended_at, 20, 1) = '.'
    AND substr(NEW.ended_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.ended_at, 1, 19)) = substr(NEW.ended_at, 1, 19), 0)
    AND trim(substr(NEW.ended_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid ended_at format'); END;

CREATE TRIGGER trg_app_preferences_updated_at_insert
BEFORE INSERT ON app_preferences
WHEN NOT (
    length(NEW.updated_at) = 30
    AND substr(NEW.updated_at, 11, 1) = 'T'
    AND substr(NEW.updated_at, 20, 1) = '.'
    AND substr(NEW.updated_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.updated_at, 1, 19)) = substr(NEW.updated_at, 1, 19), 0)
    AND trim(substr(NEW.updated_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid updated_at format'); END;
CREATE TRIGGER trg_app_preferences_updated_at_update
BEFORE UPDATE OF updated_at ON app_preferences
WHEN NOT (
    length(NEW.updated_at) = 30
    AND substr(NEW.updated_at, 11, 1) = 'T'
    AND substr(NEW.updated_at, 20, 1) = '.'
    AND substr(NEW.updated_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.updated_at, 1, 19)) = substr(NEW.updated_at, 1, 19), 0)
    AND trim(substr(NEW.updated_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid updated_at format'); END;

CREATE TRIGGER trg_lesson_progress_updated_at_insert
BEFORE INSERT ON lesson_progress
WHEN NOT (
    length(NEW.updated_at) = 30
    AND substr(NEW.updated_at, 11, 1) = 'T'
    AND substr(NEW.updated_at, 20, 1) = '.'
    AND substr(NEW.updated_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.updated_at, 1, 19)) = substr(NEW.updated_at, 1, 19), 0)
    AND trim(substr(NEW.updated_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid updated_at format'); END;
CREATE TRIGGER trg_lesson_progress_updated_at_update
BEFORE UPDATE OF updated_at ON lesson_progress
WHEN NOT (
    length(NEW.updated_at) = 30
    AND substr(NEW.updated_at, 11, 1) = 'T'
    AND substr(NEW.updated_at, 20, 1) = '.'
    AND substr(NEW.updated_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.updated_at, 1, 19)) = substr(NEW.updated_at, 1, 19), 0)
    AND trim(substr(NEW.updated_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid updated_at format'); END;

CREATE TRIGGER trg_lesson_progress_seen_at_insert
BEFORE INSERT ON lesson_progress
WHEN NEW.seen_at IS NOT NULL AND NOT (
    length(NEW.seen_at) = 30
    AND substr(NEW.seen_at, 11, 1) = 'T'
    AND substr(NEW.seen_at, 20, 1) = '.'
    AND substr(NEW.seen_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.seen_at, 1, 19)) = substr(NEW.seen_at, 1, 19), 0)
    AND trim(substr(NEW.seen_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid seen_at format'); END;
CREATE TRIGGER trg_lesson_progress_seen_at_update
BEFORE UPDATE OF seen_at ON lesson_progress
WHEN NEW.seen_at IS NOT NULL AND NOT (
    length(NEW.seen_at) = 30
    AND substr(NEW.seen_at, 11, 1) = 'T'
    AND substr(NEW.seen_at, 20, 1) = '.'
    AND substr(NEW.seen_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.seen_at, 1, 19)) = substr(NEW.seen_at, 1, 19), 0)
    AND trim(substr(NEW.seen_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid seen_at format'); END;

CREATE TRIGGER trg_bookmarks_created_at_insert
BEFORE INSERT ON bookmarks
WHEN NOT (
    length(NEW.created_at) = 30
    AND substr(NEW.created_at, 11, 1) = 'T'
    AND substr(NEW.created_at, 20, 1) = '.'
    AND substr(NEW.created_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.created_at, 1, 19)) = substr(NEW.created_at, 1, 19), 0)
    AND trim(substr(NEW.created_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid created_at format'); END;
CREATE TRIGGER trg_bookmarks_created_at_update
BEFORE UPDATE OF created_at ON bookmarks
WHEN NOT (
    length(NEW.created_at) = 30
    AND substr(NEW.created_at, 11, 1) = 'T'
    AND substr(NEW.created_at, 20, 1) = '.'
    AND substr(NEW.created_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.created_at, 1, 19)) = substr(NEW.created_at, 1, 19), 0)
    AND trim(substr(NEW.created_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid created_at format'); END;

CREATE TRIGGER trg_tasks_created_at_insert
BEFORE INSERT ON tasks
WHEN NOT (
    length(NEW.created_at) = 30
    AND substr(NEW.created_at, 11, 1) = 'T'
    AND substr(NEW.created_at, 20, 1) = '.'
    AND substr(NEW.created_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.created_at, 1, 19)) = substr(NEW.created_at, 1, 19), 0)
    AND trim(substr(NEW.created_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid created_at format'); END;
CREATE TRIGGER trg_tasks_created_at_update
BEFORE UPDATE OF created_at ON tasks
WHEN NOT (
    length(NEW.created_at) = 30
    AND substr(NEW.created_at, 11, 1) = 'T'
    AND substr(NEW.created_at, 20, 1) = '.'
    AND substr(NEW.created_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.created_at, 1, 19)) = substr(NEW.created_at, 1, 19), 0)
    AND trim(substr(NEW.created_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid created_at format'); END;

CREATE TRIGGER trg_tasks_done_at_insert
BEFORE INSERT ON tasks
WHEN NEW.done_at IS NOT NULL AND NOT (
    length(NEW.done_at) = 30
    AND substr(NEW.done_at, 11, 1) = 'T'
    AND substr(NEW.done_at, 20, 1) = '.'
    AND substr(NEW.done_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.done_at, 1, 19)) = substr(NEW.done_at, 1, 19), 0)
    AND trim(substr(NEW.done_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid done_at format'); END;
CREATE TRIGGER trg_tasks_done_at_update
BEFORE UPDATE OF done_at ON tasks
WHEN NEW.done_at IS NOT NULL AND NOT (
    length(NEW.done_at) = 30
    AND substr(NEW.done_at, 11, 1) = 'T'
    AND substr(NEW.done_at, 20, 1) = '.'
    AND substr(NEW.done_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.done_at, 1, 19)) = substr(NEW.done_at, 1, 19), 0)
    AND trim(substr(NEW.done_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid done_at format'); END;

CREATE TRIGGER trg_links_created_at_insert
BEFORE INSERT ON links
WHEN NOT (
    length(NEW.created_at) = 30
    AND substr(NEW.created_at, 11, 1) = 'T'
    AND substr(NEW.created_at, 20, 1) = '.'
    AND substr(NEW.created_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.created_at, 1, 19)) = substr(NEW.created_at, 1, 19), 0)
    AND trim(substr(NEW.created_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid created_at format'); END;
CREATE TRIGGER trg_links_created_at_update
BEFORE UPDATE OF created_at ON links
WHEN NOT (
    length(NEW.created_at) = 30
    AND substr(NEW.created_at, 11, 1) = 'T'
    AND substr(NEW.created_at, 20, 1) = '.'
    AND substr(NEW.created_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.created_at, 1, 19)) = substr(NEW.created_at, 1, 19), 0)
    AND trim(substr(NEW.created_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid created_at format'); END;

CREATE TRIGGER trg_downloads_registered_at_insert
BEFORE INSERT ON downloads
WHEN NOT (
    length(NEW.registered_at) = 30
    AND substr(NEW.registered_at, 11, 1) = 'T'
    AND substr(NEW.registered_at, 20, 1) = '.'
    AND substr(NEW.registered_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.registered_at, 1, 19)) = substr(NEW.registered_at, 1, 19), 0)
    AND trim(substr(NEW.registered_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid registered_at format'); END;
CREATE TRIGGER trg_downloads_registered_at_update
BEFORE UPDATE OF registered_at ON downloads
WHEN NOT (
    length(NEW.registered_at) = 30
    AND substr(NEW.registered_at, 11, 1) = 'T'
    AND substr(NEW.registered_at, 20, 1) = '.'
    AND substr(NEW.registered_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.registered_at, 1, 19)) = substr(NEW.registered_at, 1, 19), 0)
    AND trim(substr(NEW.registered_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid registered_at format'); END;

CREATE TRIGGER trg_last_playback_selected_at_insert
BEFORE INSERT ON last_playback
WHEN NOT (
    length(NEW.selected_at) = 30
    AND substr(NEW.selected_at, 11, 1) = 'T'
    AND substr(NEW.selected_at, 20, 1) = '.'
    AND substr(NEW.selected_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.selected_at, 1, 19)) = substr(NEW.selected_at, 1, 19), 0)
    AND trim(substr(NEW.selected_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid selected_at format'); END;
CREATE TRIGGER trg_last_playback_selected_at_update
BEFORE UPDATE OF selected_at ON last_playback
WHEN NOT (
    length(NEW.selected_at) = 30
    AND substr(NEW.selected_at, 11, 1) = 'T'
    AND substr(NEW.selected_at, 20, 1) = '.'
    AND substr(NEW.selected_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.selected_at, 1, 19)) = substr(NEW.selected_at, 1, 19), 0)
    AND trim(substr(NEW.selected_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid selected_at format'); END;

CREATE TRIGGER trg_probe_cache_probed_at_insert
BEFORE INSERT ON probe_cache
WHEN NOT (
    length(NEW.probed_at) = 30
    AND substr(NEW.probed_at, 11, 1) = 'T'
    AND substr(NEW.probed_at, 20, 1) = '.'
    AND substr(NEW.probed_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.probed_at, 1, 19)) = substr(NEW.probed_at, 1, 19), 0)
    AND trim(substr(NEW.probed_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid probed_at format'); END;
CREATE TRIGGER trg_probe_cache_probed_at_update
BEFORE UPDATE OF probed_at ON probe_cache
WHEN NOT (
    length(NEW.probed_at) = 30
    AND substr(NEW.probed_at, 11, 1) = 'T'
    AND substr(NEW.probed_at, 20, 1) = '.'
    AND substr(NEW.probed_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.probed_at, 1, 19)) = substr(NEW.probed_at, 1, 19), 0)
    AND trim(substr(NEW.probed_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid probed_at format'); END;

CREATE TRIGGER trg_web_sources_added_at_insert
BEFORE INSERT ON web_sources
WHEN NEW.added_at IS NOT NULL AND NOT (
    length(NEW.added_at) = 30
    AND substr(NEW.added_at, 11, 1) = 'T'
    AND substr(NEW.added_at, 20, 1) = '.'
    AND substr(NEW.added_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.added_at, 1, 19)) = substr(NEW.added_at, 1, 19), 0)
    AND trim(substr(NEW.added_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid added_at format'); END;
CREATE TRIGGER trg_web_sources_added_at_update
BEFORE UPDATE OF added_at ON web_sources
WHEN NEW.added_at IS NOT NULL AND NOT (
    length(NEW.added_at) = 30
    AND substr(NEW.added_at, 11, 1) = 'T'
    AND substr(NEW.added_at, 20, 1) = '.'
    AND substr(NEW.added_at, 30, 1) = 'Z'
    AND COALESCE(strftime('%Y-%m-%dT%H:%M:%S', substr(NEW.added_at, 1, 19)) = substr(NEW.added_at, 1, 19), 0)
    AND trim(substr(NEW.added_at, 21, 9), '0123456789') = ''
)
BEGIN SELECT RAISE(ABORT, 'invalid added_at format'); END;
