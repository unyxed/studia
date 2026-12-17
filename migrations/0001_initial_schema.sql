-- Studia schema v1: initial durable schema (see docs/DATA.md).
--
-- Conventions:
-- * Text primary keys: legacy string IDs are preserved verbatim during
--   import; newly created records use UUIDs. `legacy_id` is a separate
--   UNIQUE column so renamed files can be reconciled without collisions.
-- * Timestamps (`*_at`) are UTC instants in fixed-width RFC 3339 form
--   (YYYY-MM-DDTHH:MM:SS.fffffffffZ). Local study days (`*_date`,
--   `local_date`) are ISO YYYY-MM-DD calendar dates in the user's local
--   timezone, never derived UTC dates.
-- * `position`/`ordinal` columns hold deterministic ordering. They are
--   indexed but deliberately not UNIQUE, so reordering two rows inside one
--   transaction cannot trip a transient uniqueness violation.
-- * Boolean columns are INTEGER 0/1 with CHECKs.
-- * Delete rules: owned children CASCADE; references that must survive as
--   unresolved/blocked records (course referenced by a roadmap node,
--   library root of a course, focus area of a session) use SET NULL.
-- * Roadmap acyclicity cannot be expressed as a SQL constraint; the
--   repository layer validates it inside the insertion transaction.
--   Cross-roadmap edges are prevented here by composite foreign keys.

CREATE TABLE habits (
    id           TEXT PRIMARY KEY,
    legacy_id    TEXT UNIQUE,
    name         TEXT NOT NULL CHECK (length(trim(name)) > 0),
    created_date TEXT NOT NULL,
    position     INTEGER NOT NULL,
    archived     INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1))
);
CREATE INDEX habits_position_idx ON habits (position);

CREATE TABLE habit_logs (
    habit_id   TEXT NOT NULL REFERENCES habits (id) ON DELETE CASCADE,
    local_date TEXT NOT NULL,
    PRIMARY KEY (habit_id, local_date)
);
CREATE INDEX habit_logs_local_date_idx ON habit_logs (local_date);

CREATE TABLE focus_areas (
    id         TEXT PRIMARY KEY,
    legacy_id  TEXT UNIQUE,
    name       TEXT NOT NULL CHECK (length(trim(name)) > 0),
    position   INTEGER NOT NULL
);
CREATE INDEX focus_areas_position_idx ON focus_areas (position);

-- Typed time records. `source` distinguishes manual entries, focus-timer
-- sessions, and video watch time without parsing ID prefixes. For imported
-- video records, `external_key` preserves the legacy `mpv:` session ID as a
-- deduplication key; (source, external_key) is unique when present.
CREATE TABLE focus_sessions (
    id            TEXT PRIMARY KEY,
    legacy_id     TEXT UNIQUE,
    source        TEXT NOT NULL CHECK (source IN ('manual', 'focus', 'video')),
    label         TEXT NOT NULL DEFAULT '',
    focus_area_id TEXT REFERENCES focus_areas (id) ON DELETE SET NULL,
    seconds       INTEGER NOT NULL CHECK (seconds > 0),
    ended_at      TEXT NOT NULL,
    local_date    TEXT NOT NULL,
    external_key  TEXT,
    UNIQUE (source, external_key)
);
CREATE INDEX focus_sessions_local_date_idx ON focus_sessions (local_date, source);
CREATE INDEX focus_sessions_ended_at_idx ON focus_sessions (ended_at);

-- Single-row timer settings (id is always 1).
CREATE TABLE timer_preferences (
    id             INTEGER PRIMARY KEY CHECK (id = 1),
    focus_seconds  INTEGER NOT NULL DEFAULT 1500 CHECK (focus_seconds > 0),
    break_seconds  INTEGER NOT NULL DEFAULT 300 CHECK (break_seconds >= 0)
);
INSERT INTO timer_preferences (id, focus_seconds, break_seconds) VALUES (1, 1500, 300);

-- Small managed preferences (theme choice, thresholds, ...). Values are
-- plain text validated by the owning domain code; this is durable app
-- state, not a dump of legacy JSON.
CREATE TABLE app_preferences (
    key        TEXT PRIMARY KEY CHECK (length(trim(key)) > 0),
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE library_roots (
    id         TEXT PRIMARY KEY,
    legacy_id  TEXT UNIQUE,
    path       TEXT NOT NULL UNIQUE,
    layout     TEXT NOT NULL DEFAULT 'folders',
    position   INTEGER NOT NULL
);
CREATE INDEX library_roots_position_idx ON library_roots (position);

CREATE TABLE courses (
    id              TEXT PRIMARY KEY,
    legacy_id       TEXT UNIQUE,
    root_id         TEXT REFERENCES library_roots (id) ON DELETE SET NULL,
    source_identity TEXT NOT NULL DEFAULT '',
    title           TEXT NOT NULL CHECK (length(trim(title)) > 0),
    topic           TEXT NOT NULL DEFAULT '',
    cover_path      TEXT,
    readily_tag     TEXT,
    position        INTEGER NOT NULL
);
CREATE INDEX courses_root_idx ON courses (root_id);
CREATE INDEX courses_topic_idx ON courses (topic);
CREATE INDEX courses_position_idx ON courses (position);

CREATE TABLE lessons (
    id              TEXT PRIMARY KEY,
    legacy_id       TEXT UNIQUE,
    course_id       TEXT NOT NULL REFERENCES courses (id) ON DELETE CASCADE,
    source_identity TEXT NOT NULL,
    title           TEXT NOT NULL CHECK (length(trim(title)) > 0),
    ordinal         INTEGER NOT NULL,
    hidden          INTEGER NOT NULL DEFAULT 0 CHECK (hidden IN (0, 1)),
    kind            TEXT NOT NULL CHECK (kind IN ('video', 'article', 'file')),
    availability    TEXT NOT NULL DEFAULT 'available'
                    CHECK (availability IN ('available', 'unavailable')),
    UNIQUE (course_id, source_identity)
);
CREATE INDEX lessons_course_ordinal_idx ON lessons (course_id, ordinal);

CREATE TABLE lesson_progress (
    lesson_id        TEXT PRIMARY KEY REFERENCES lessons (id) ON DELETE CASCADE,
    position_seconds REAL NOT NULL
                     CHECK (position_seconds >= 0 AND position_seconds <= 1e308),
    duration_seconds REAL
                     CHECK (duration_seconds IS NULL
                            OR (duration_seconds >= 0 AND duration_seconds <= 1e308)),
    sequence         INTEGER NOT NULL DEFAULT 0 CHECK (sequence >= 0),
    updated_at       TEXT NOT NULL,
    seen             INTEGER NOT NULL DEFAULT 0 CHECK (seen IN (0, 1)),
    seen_at          TEXT,
    CHECK ((seen = 1 AND seen_at IS NOT NULL) OR (seen = 0 AND seen_at IS NULL))
);

CREATE TABLE bookmarks (
    id         TEXT PRIMARY KEY,
    legacy_id  TEXT UNIQUE,
    lesson_id  TEXT NOT NULL REFERENCES lessons (id) ON DELETE CASCADE,
    at_seconds REAL NOT NULL CHECK (at_seconds >= 0 AND at_seconds <= 1e308),
    text       TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);
CREATE INDEX bookmarks_lesson_idx ON bookmarks (lesson_id, at_seconds);

-- Polymorphic ownership (also used by links). `owner_id` is NULL exactly
-- when the owner is global. SQL cannot declare one foreign key for three
-- possible parent tables, so referential checks for course/roadmap/stage
-- owners are enforced by the repository layer inside the write transaction.
CREATE TABLE tasks (
    id         TEXT PRIMARY KEY,
    legacy_id  TEXT UNIQUE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('global', 'course', 'roadmap', 'stage')),
    owner_id   TEXT,
    text       TEXT NOT NULL CHECK (length(trim(text)) > 0),
    tag        TEXT,
    done       INTEGER NOT NULL DEFAULT 0 CHECK (done IN (0, 1)),
    created_at TEXT NOT NULL,
    done_at    TEXT,
    position   INTEGER NOT NULL,
    CHECK ((owner_kind = 'global' AND owner_id IS NULL)
           OR (owner_kind <> 'global' AND owner_id IS NOT NULL))
);
CREATE INDEX tasks_owner_idx ON tasks (owner_kind, owner_id, position);
CREATE INDEX tasks_tag_idx ON tasks (tag);

CREATE TABLE links (
    id         TEXT PRIMARY KEY,
    legacy_id  TEXT UNIQUE,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('global', 'course', 'roadmap', 'stage')),
    owner_id   TEXT,
    kind       TEXT NOT NULL,
    title      TEXT NOT NULL DEFAULT '',
    url_or_text TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    position   INTEGER NOT NULL,
    metadata   TEXT,
    CHECK ((owner_kind = 'global' AND owner_id IS NULL)
           OR (owner_kind <> 'global' AND owner_id IS NOT NULL))
);
CREATE INDEX links_owner_idx ON links (owner_kind, owner_id, position);

CREATE TABLE roadmaps (
    id              TEXT PRIMARY KEY,
    legacy_id       TEXT UNIQUE,
    title           TEXT NOT NULL CHECK (length(trim(title)) > 0),
    readily_tag     TEXT,
    position        INTEGER NOT NULL,
    view_preferences TEXT
);
CREATE INDEX roadmaps_position_idx ON roadmaps (position);

CREATE TABLE roadmap_nodes (
    id                   TEXT PRIMARY KEY,
    legacy_id            TEXT UNIQUE,
    roadmap_id           TEXT NOT NULL REFERENCES roadmaps (id) ON DELETE CASCADE,
    kind                 TEXT NOT NULL CHECK (kind IN ('stage', 'course', 'milestone')),
    referenced_course_id TEXT REFERENCES courses (id) ON DELETE SET NULL,
    title                TEXT NOT NULL DEFAULT '',
    layout_x             REAL,
    layout_y             REAL,
    position             INTEGER NOT NULL,
    UNIQUE (roadmap_id, id)
);
CREATE INDEX roadmap_nodes_roadmap_idx ON roadmap_nodes (roadmap_id, position);
CREATE INDEX roadmap_nodes_course_idx ON roadmap_nodes (referenced_course_id);

-- Directed prerequisite edges: `from_node_id` must complete before
-- `to_node_id`. Edge IDs are opaque identifiers (UUIDs for new edges); the
-- legacy spike's "{from}->{to}" concatenation scheme is not used here.
CREATE TABLE roadmap_edges (
    id            TEXT PRIMARY KEY,
    legacy_id     TEXT UNIQUE,
    roadmap_id    TEXT NOT NULL,
    from_node_id  TEXT NOT NULL,
    to_node_id    TEXT NOT NULL,
    CHECK (from_node_id <> to_node_id),
    UNIQUE (roadmap_id, from_node_id, to_node_id),
    FOREIGN KEY (roadmap_id) REFERENCES roadmaps (id) ON DELETE CASCADE,
    FOREIGN KEY (roadmap_id, from_node_id)
        REFERENCES roadmap_nodes (roadmap_id, id) ON DELETE CASCADE,
    FOREIGN KEY (roadmap_id, to_node_id)
        REFERENCES roadmap_nodes (roadmap_id, id) ON DELETE CASCADE
);
CREATE INDEX roadmap_edges_roadmap_idx ON roadmap_edges (roadmap_id);
CREATE INDEX roadmap_edges_from_idx ON roadmap_edges (from_node_id);
CREATE INDEX roadmap_edges_to_idx ON roadmap_edges (to_node_id);

CREATE TABLE downloads (
    lesson_id      TEXT PRIMARY KEY REFERENCES lessons (id) ON DELETE CASCADE,
    canonical_path TEXT NOT NULL,
    size_bytes     INTEGER NOT NULL CHECK (size_bytes >= 0),
    registered_at  TEXT NOT NULL,
    state          TEXT NOT NULL DEFAULT 'registered'
                   CHECK (state IN ('registered', 'downloading', 'complete', 'failed', 'missing'))
);

CREATE TABLE last_playback (
    lesson_id   TEXT PRIMARY KEY REFERENCES lessons (id) ON DELETE CASCADE,
    selected_at TEXT NOT NULL
);

CREATE TABLE course_watch_days (
    local_date      TEXT NOT NULL,
    course_id       TEXT NOT NULL REFERENCES courses (id) ON DELETE CASCADE,
    watched_seconds INTEGER NOT NULL CHECK (watched_seconds > 0),
    PRIMARY KEY (local_date, course_id)
);
CREATE INDEX course_watch_days_course_idx ON course_watch_days (course_id, local_date);

-- Rebuildable cache: ffprobe duration results keyed by file identity
-- (path + size + modification time). Safe to delete; durable progress in
-- lesson_progress does not depend on this table.
CREATE TABLE probe_cache (
    path             TEXT PRIMARY KEY,
    size_bytes       INTEGER NOT NULL CHECK (size_bytes >= 0),
    modified_ns      INTEGER NOT NULL,
    duration_seconds REAL NOT NULL
                     CHECK (duration_seconds >= 0 AND duration_seconds <= 1e308),
    probed_at        TEXT NOT NULL
);
