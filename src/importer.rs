//! One-way, read-only importer for legacy Study v1 installations.
//!
//! The importer reads an explicit legacy root laid out exactly like the
//! fixture trees in `tests/fixtures/study-v1/`:
//!
//! ```text
//! <root>/config/study/config.json
//! <root>/config/study/library.json
//! <root>/config/study/notes/*.md       (presence counted, never read)
//! <root>/state/study/state.json
//! <root>/cache/study/scan.json          (cache only -> probe_cache/scan_docs)
//! <root>/cache/study/covers/            (optional; presence noted only)
//! <root>/share/omarchy/study/data.json
//! ```
//!
//! Safety contract (see `docs/MIGRATION.md` and `EXPECTED.md`):
//! - Sources are only ever read; the importer never writes to the legacy
//!   root and never reads note contents. Destination and report paths
//!   inside the source root, on a source file, or naming each other are
//!   refused up front (canonicalized comparisons).
//! - Dry runs parse, validate, and count without creating any destination
//!   artifacts.
//! - Real runs refuse a non-empty destination database, stage the new
//!   database next to the destination, write all durable records in one
//!   SQLite transaction, write the report, and only then publish via a
//!   no-replace hard link (a destination created or replaced during
//!   staging makes publication fail and stays intact). Any failure
//!   removes only the staging files and leaves no ready database behind;
//!   success is never claimed for an unpublished import.
//! - Plaintext web passwords are never imported, stored, or reported;
//!   protected sources are flagged as requiring reauthentication. URLs
//!   are stored credential-free and reported redacted (see
//!   [`crate::redact`]).
//! - Invalid records are skipped with one explicit warning each; the
//!   first valid occurrence wins for duplicate IDs. No legacy UI caps
//!   (30 habits, 200 tasks, ...) are applied.
//!
//! Mapping decisions where the legacy formats are ambiguous are
//! documented inline and in `docs/MIGRATION.md` (owned-task creation
//! timestamps, manual-vs-focus legacy sessions, scan probe-cache rows
//! for web durations and probe errors, roadmap node/edge layout).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::domain::{LessonKind, OwnerKind, SessionSource};
use crate::error::StudyError;
use crate::ids::{
    CourseId, FocusAreaId, FocusSessionId, HabitId, LinkId, RoadmapEdgeId, RoadmapId,
    RoadmapNodeId, TaskId,
};
use crate::redact::{
    error_preview, redact_text, redact_url, strip_url_credentials, truncate_for_error,
};
use crate::storage::repo::{
    NewFocusSession, NewHabit, NewLink, NewRoadmap, NewRoadmapNode, NewTask, OwnerRef,
    add_roadmap_node, create_roadmap, insert_focus_session, insert_habit, insert_link, insert_task,
    log_habit_day,
};
use crate::storage::{MIGRATIONS, configure_connection, health_check, run_migrations};
use crate::time::{InstantUtc, LocalDate};

/// Sentinel creation instant for legacy owned tasks (course/roadmap/
/// stage) that carry no `createdAt` in `library.json` — the legacy writer
/// only records `doneAt`. The schema requires a non-null timestamp, so
/// import stores the epoch instead of fabricating a plausible date or
/// importing wall-clock "now" (which would make reports/Dbs
/// non-deterministic). See `docs/MIGRATION.md`.
const LEGACY_TASK_CREATED_SENTINEL: &str = "1970-01-01T00:00:00.000000000Z";

fn i64_of(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn u64_of(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

fn sentinel_instant() -> InstantUtc {
    InstantUtc::parse_rfc3339(LEGACY_TASK_CREATED_SENTINEL).unwrap()
}

/// Options for one import run.
#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// Explicit legacy source root (fixture layout above).
    pub source_root: PathBuf,
    /// Destination Studia database path. `None` resolves the default XDG
    /// database path (used by the CLI when `--dest` is omitted).
    pub dest_db: Option<PathBuf>,
    /// Parse/validate/count only; create no destination artifacts.
    pub dry_run: bool,
    /// Optional JSON report destination (written for success and for
    /// fatal parse/destination errors alike).
    pub report_path: Option<PathBuf>,
}

/// Deterministic, secret-safe import report.
///
/// Contains relative source names and record IDs only — never absolute
/// legacy paths, note contents, passwords, or credential-bearing URLs.
#[derive(Clone, Debug, Serialize)]
pub struct ImportReport {
    /// Studia schema version produced by this build.
    pub schema_version: u32,
    /// Whether this was a dry run.
    pub dry_run: bool,
    /// Per-source outcome: `found`, `missing`, `malformed`, `present`,
    /// or `absent` (notes/covers).
    pub sources: BTreeMap<String, String>,
    /// Imported-record counts by type (see `docs/MIGRATION.md` for keys).
    pub counts: BTreeMap<String, u64>,
    /// One entry per skipped record/field, unknown field, or policy
    /// notice (missing sources, offline roots, notes, window, ...).
    pub warnings: Vec<String>,
    /// Fatal errors that aborted the import (parse failures, destination
    /// refusal, empty-root refusal, write failures).
    pub errors: Vec<String>,
    /// Note files present but deliberately not read or imported.
    pub notes_skipped: u64,
    /// Web passwords present in sources but never imported.
    pub passwords_skipped: u64,
}

impl ImportReport {
    /// Count for `key` (0 when absent).
    #[must_use]
    pub fn count(&self, key: &str) -> u64 {
        self.counts.get(key).copied().unwrap_or(0)
    }

    /// Pretty JSON form of the report.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Database`] never; serialization of this
    /// plain-data struct cannot fail in practice, but the error is
    /// surfaced instead of panicking if serde ever disagrees.
    pub fn to_json_string(&self) -> Result<String, StudyError> {
        serde_json::to_string_pretty(self)
            .map(|mut text| {
                text.push('\n');
                text
            })
            .map_err(|e| StudyError::invalid("report", e.to_string()))
    }

    /// Human-readable summary printed by the CLI.
    #[must_use]
    pub fn human_summary(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let mode = if !self.errors.is_empty() {
            "failed"
        } else if self.dry_run {
            "dry-run"
        } else {
            "complete"
        };
        let _ = writeln!(
            out,
            "Studia import {mode} (schema v{}):",
            self.schema_version
        );
        for (key, value) in &self.counts {
            let _ = writeln!(out, "  {key}: {value}");
        }
        let _ = writeln!(out, "  notes skipped (not read): {}", self.notes_skipped);
        if !self.warnings.is_empty() {
            let _ = writeln!(out, "warnings ({}):", self.warnings.len());
            for warning in &self.warnings {
                let _ = writeln!(out, "  - {warning}");
            }
        }
        if !self.errors.is_empty() {
            let _ = writeln!(out, "errors:");
            for error in &self.errors {
                let _ = writeln!(out, "  - {error}");
            }
        }
        out
    }
}

/// Import failure carrying the (already redacted) report when one was
/// produced, so callers can show counts/warnings even on failure.
#[derive(Debug)]
pub struct ImportError {
    /// Redacted, truncated failure message.
    pub message: String,
    /// Report describing how far the import got, when available.
    pub report: Option<Box<ImportReport>>,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ImportError {}

impl From<StudyError> for ImportError {
    fn from(error: StudyError) -> Self {
        Self {
            message: truncate_for_error(&redact_text(&error.to_string()), 300),
            report: None,
        }
    }
}

struct Fatal(String);

type FatalResult<T> = Result<T, Fatal>;

#[derive(Default)]
struct Builder {
    warnings: Vec<String>,
    passwords_skipped: u64,
}

impl Builder {
    fn warn(&mut self, message: &str) {
        // Every interpolation of user data goes through error_preview at
        // the call site; redact again here as a backstop and bound size.
        self.warnings
            .push(truncate_for_error(&redact_text(message), 300));
    }

    fn warn_unknown(&mut self, object: &Map<String, Value>, known: &[&str], context: &str) {
        for key in object.keys() {
            if !known.contains(&key.as_str()) {
                self.warn(&format!(
                    "unknown field `{}` ignored in {context}",
                    error_preview(key)
                ));
            }
        }
    }
}

// ---- JSON field helpers -------------------------------------------------

fn obj_get<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key)
}

fn json_str(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn json_bool(object: &Map<String, Value>, key: &str) -> Option<bool> {
    object.get(key).and_then(Value::as_bool)
}

fn json_i64(object: &Map<String, Value>, key: &str) -> Option<i64> {
    object.get(key).and_then(Value::as_i64)
}

fn json_f64(object: &Map<String, Value>, key: &str) -> Option<f64> {
    object
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn json_arr<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Vec<Value>> {
    object.get(key).and_then(Value::as_array)
}

fn json_obj<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    object.get(key).and_then(Value::as_object)
}

fn valid_nonblank(value: &str) -> bool {
    !value.trim().is_empty()
}

fn valid_id(value: &str) -> bool {
    HabitId::parse(value).is_ok()
}

fn parse_iso(value: &Value) -> Option<InstantUtc> {
    value
        .as_str()
        .and_then(|text| InstantUtc::parse_rfc3339(text).ok())
}

fn parse_date_str(text: &str) -> Option<LocalDate> {
    LocalDate::parse(text).ok()
}

/// Epoch-millisecond integer >= 0 -> instant. Anything else (strings,
/// floats, negatives) is invalid legacy data, never coerced.
fn epoch_ms_instant(value: &Value) -> Option<InstantUtc> {
    let millis = value.as_i64()?;
    if millis < 0 {
        return None;
    }
    InstantUtc::from_epoch_millis(millis).ok()
}

fn sorted_keys(object: &Map<String, Value>) -> Vec<String> {
    let mut keys: Vec<String> = object.keys().cloned().collect();
    keys.sort();
    keys
}

// ---- Plan records --------------------------------------------------------

struct RootPlan {
    id: String,
    path: String,
    position: i64,
}

struct FolderPlan {
    id: String,
    layout: String,
    position: i64,
}

struct AreaPlan {
    name: String,
    position: i64,
}

#[derive(Clone)]
struct PrefsPlan {
    focus_seconds: i64,
    break_seconds: i64,
    last_label: String,
    streak_minutes: i64,
    seen_threshold: f64,
    resume_rewind_seconds: i64,
}

impl Default for PrefsPlan {
    fn default() -> Self {
        Self {
            focus_seconds: 25 * 60,
            break_seconds: 5 * 60,
            last_label: "Focus".to_owned(),
            streak_minutes: 10,
            seen_threshold: 0.9,
            resume_rewind_seconds: 5,
        }
    }
}

struct HabitPlan {
    id: String,
    name: String,
    created_date: LocalDate,
    position: i64,
    archived: bool,
}

struct HabitLogPlan {
    habit_id: String,
    date: LocalDate,
}

#[derive(Clone)]
struct TaskPlan {
    id: String,
    owner_kind: OwnerKind,
    owner_id: Option<String>,
    text: String,
    tag: Option<String>,
    done: bool,
    created_at: InstantUtc,
    done_at: Option<InstantUtc>,
    position: i64,
}

#[derive(Clone)]
struct LinkPlan {
    id: String,
    owner_kind: OwnerKind,
    owner_id: Option<String>,
    kind: String,
    title: String,
    url_or_text: String,
    created_at: InstantUtc,
    position: i64,
    metadata: Option<String>,
}

struct SessionPlan {
    id: String,
    source: SessionSource,
    label: String,
    focus_area_id: Option<String>,
    seconds: i64,
    ended_at: InstantUtc,
    local_date: LocalDate,
    external_key: Option<String>,
}

struct CoursePlan {
    id: String,
    title: String,
    topic: String,
    readily_tag: Option<String>,
    cover_path: Option<String>,
    root_id: Option<String>,
    source_identity: String,
    position: i64,
}

struct LessonPlan {
    id: String,
    course_id: String,
    title: String,
    source_identity: String,
    hidden: bool,
    kind: LessonKind,
    availability: String,
    group_name: String,
    source_url: Option<String>,
    site: Option<String>,
    external_id: Option<String>,
    ordinal: i64,
    creation_seq: usize,
    from_scan: bool,
}

struct BookmarkPlan {
    id: String,
    lesson_id: String,
    at_seconds: f64,
    text: String,
    created_at: InstantUtc,
}

struct ProgressPlan {
    lesson_id: String,
    position_seconds: f64,
    duration_seconds: f64,
    sequence: i64,
    updated_at: InstantUtc,
    seen: bool,
    seen_at: Option<InstantUtc>,
}

struct WatchDayPlan {
    date: LocalDate,
    course_id: String,
    seconds: i64,
}

struct DownloadPlan {
    lesson_id: String,
    canonical_path: String,
    size_bytes: i64,
    registered_at: InstantUtc,
}

struct WebSourcePlan {
    course_id: String,
    position: i64,
    kind: String,
    url: String,
    requires_auth: bool,
    added_at: Option<InstantUtc>,
}

struct RoadmapPlan {
    id: String,
    title: String,
    readily_tag: Option<String>,
    position: i64,
}

struct StagePlan {
    id: String,
    roadmap_id: String,
    title: String,
}

struct CourseRefPlan {
    stage_id: String,
    course_id: String,
    resolved: bool,
    title: String,
}

struct ProbePlan {
    path: String,
    size_bytes: i64,
    modified_ns: i64,
    duration_seconds: f64,
    probed_at: InstantUtc,
    error: Option<String>,
}

struct ScanDocPlan {
    course_id: String,
    relpath: String,
    name: String,
    size_bytes: i64,
    ext: String,
}

struct Plan {
    roots: Vec<RootPlan>,
    folders: Vec<FolderPlan>,
    areas: Vec<AreaPlan>,
    prefs: PrefsPlan,
    habits: Vec<HabitPlan>,
    habit_logs: Vec<HabitLogPlan>,
    tasks: Vec<TaskPlan>,
    links: Vec<LinkPlan>,
    sessions: Vec<SessionPlan>,
    courses: Vec<CoursePlan>,
    lessons: Vec<LessonPlan>,
    bookmarks: Vec<BookmarkPlan>,
    progress: Vec<ProgressPlan>,
    last_playback: Option<(String, InstantUtc)>,
    watch_days: Vec<WatchDayPlan>,
    downloads: Vec<DownloadPlan>,
    downloads_detected: u64,
    web_sources: Vec<WebSourcePlan>,
    web_definitions: u64,
    roadmaps: Vec<RoadmapPlan>,
    stages: Vec<StagePlan>,
    course_refs: Vec<CourseRefPlan>,
    probes: Vec<ProbePlan>,
    scan_docs: Vec<ScanDocPlan>,
    scan_roots: u64,
    scan_courses: u64,
    scan_lessons: u64,
    lesson_overrides: u64,
    fill_counts: BTreeMap<String, u64>,
}

impl Plan {
    fn counts(&self, notes_skipped: u64, passwords_skipped: u64) -> BTreeMap<String, u64> {
        let mut counts = self.fill_counts.clone();
        let task_count = |kind: OwnerKind| {
            u64_of(
                self.tasks
                    .iter()
                    .filter(|task| task.owner_kind == kind)
                    .count(),
            )
        };
        let link_count = |kind: OwnerKind| {
            u64_of(
                self.links
                    .iter()
                    .filter(|link| link.owner_kind == kind)
                    .count(),
            )
        };
        let watch_dates: BTreeSet<String> = self
            .watch_days
            .iter()
            .map(|day| day.date.to_string())
            .collect();
        let log_dates: BTreeSet<String> = self
            .habit_logs
            .iter()
            .map(|log| log.date.to_string())
            .collect();
        for (key, value) in [
            ("roots", u64_of(self.roots.len())),
            ("folders", u64_of(self.folders.len())),
            ("courses", u64_of(self.courses.len())),
            ("lessons", u64_of(self.lessons.len())),
            (
                "unresolved_lessons",
                u64_of(self.lessons.iter().filter(|l| !l.from_scan).count()),
            ),
            ("bookmarks", u64_of(self.bookmarks.len())),
            ("progress_entries", u64_of(self.progress.len())),
            ("last_playback", u64::from(self.last_playback.is_some())),
            ("course_watch_day_dates", u64_of(watch_dates.len())),
            ("watch_day_dates", u64_of(watch_dates.len())),
            ("course_watch_days", u64_of(self.watch_days.len())),
            ("watch_day_entries", u64_of(self.watch_days.len())),
            ("downloads_imported", u64_of(self.downloads.len())),
            ("downloads_detected", self.downloads_detected),
            ("habits", u64_of(self.habits.len())),
            ("habit_log_dates", u64_of(log_dates.len())),
            ("habit_log_marks", u64_of(self.habit_logs.len())),
            ("tasks", task_count(OwnerKind::Global)),
            ("global_tasks", task_count(OwnerKind::Global)),
            ("course_tasks", task_count(OwnerKind::Course)),
            ("roadmap_tasks", task_count(OwnerKind::Roadmap)),
            ("stage_tasks", task_count(OwnerKind::Stage)),
            ("course_links", link_count(OwnerKind::Course)),
            ("roadmap_links", link_count(OwnerKind::Roadmap)),
            ("stage_links", link_count(OwnerKind::Stage)),
            ("links", u64_of(self.links.len())),
            ("sessions", u64_of(self.sessions.len())),
            ("areas", u64_of(self.areas.len())),
            ("timer_preferences", 1),
            ("roadmaps", u64_of(self.roadmaps.len())),
            ("stages", u64_of(self.stages.len())),
            ("stage_course_refs", u64_of(self.course_refs.len())),
            (
                "unresolved_course_refs",
                u64_of(self.course_refs.iter().filter(|r| !r.resolved).count()),
            ),
            ("web_definitions", self.web_definitions),
            ("web_sources", u64_of(self.web_sources.len())),
            ("passwords_skipped", passwords_skipped),
            ("scan_roots", self.scan_roots),
            ("scan_courses", self.scan_courses),
            ("scan_lessons", self.scan_lessons),
            ("scan_docs", u64_of(self.scan_docs.len())),
            ("cached_file_records", u64_of(self.probes.len())),
            ("probe_cache", u64_of(self.probes.len())),
            ("lesson_overrides", self.lesson_overrides),
            ("notes_skipped", notes_skipped),
        ] {
            counts.insert(key.to_owned(), value);
        }
        counts
    }
}

// ---- Source discovery -----------------------------------------------------

struct SourceFile {
    label: &'static str,
    relative: &'static str,
}

const CONFIG_FILE: SourceFile = SourceFile {
    label: "config.json",
    relative: "config/study/config.json",
};
const LIBRARY_FILE: SourceFile = SourceFile {
    label: "library.json",
    relative: "config/study/library.json",
};
const STATE_FILE: SourceFile = SourceFile {
    label: "state.json",
    relative: "state/study/state.json",
};
const SCAN_FILE: SourceFile = SourceFile {
    label: "scan.json",
    relative: "cache/study/scan.json",
};
const DATA_FILE: SourceFile = SourceFile {
    label: "data.json",
    relative: "share/omarchy/study/data.json",
};

fn read_source_object(root: &Path, file: &SourceFile) -> FatalResult<Option<Map<String, Value>>> {
    let path = root.join(file.relative);
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| {
        Fatal(format!(
            "failed to read {}: {}",
            file.label,
            error_preview(&e.to_string())
        ))
    })?;
    let value: Value = serde_json::from_str(&text).map_err(|e| {
        Fatal(format!(
            "{} is not valid JSON: {}",
            file.label,
            error_preview(&e.to_string())
        ))
    })?;
    let object = value
        .as_object()
        .cloned()
        .ok_or_else(|| Fatal(format!("{} is not a JSON object", file.label)))?;
    if let Some(version) = object.get("version")
        && version.as_i64() != Some(1)
    {
        let shown = version
            .as_i64()
            .map_or_else(|| "(non-numeric)".to_owned(), |n| n.to_string());
        return Err(Fatal(format!(
            "unsupported version in {}: {shown} (expected 1)",
            file.label
        )));
    }
    Ok(Some(object))
}

/// Parse the rebuildable scan cache leniently: malformed cache warns
/// loudly and is treated as absent instead of aborting the import.
fn read_scan_object(root: &Path, builder: &mut Builder) -> Option<Map<String, Value>> {
    let path = root.join(SCAN_FILE.relative);
    if !path.is_file() {
        return None;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => {
            builder.warn(&format!(
                "scan.json could not be read ({}); continuing with an empty cache",
                error_preview(&e.to_string())
            ));
            return None;
        }
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(e) => {
            builder.warn(&format!(
                "scan.json is malformed ({}); continuing with an empty cache",
                error_preview(&e.to_string())
            ));
            return None;
        }
    };
    let Some(object) = value.as_object().cloned() else {
        builder.warn("scan.json is not a JSON object; continuing with an empty cache");
        return None;
    };
    if let Some(version) = object.get("version")
        && version.as_i64() != Some(1)
    {
        builder.warn("scan.json has an unsupported version; continuing with an empty cache");
        return None;
    }
    Some(object)
}

fn count_notes(root: &Path) -> u64 {
    let dir = root.join("config/study/notes");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return 0;
    };
    // Presence only: entry metadata via DirEntry, contents never opened.
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .count()
        .try_into()
        .unwrap_or(u64::MAX)
}

// ---- Small plan helpers ---------------------------------------------------

fn course_id_for_lesson(lesson_id: &str) -> String {
    match lesson_id.split_once('/') {
        Some((course, _)) if !course.is_empty() => course.to_owned(),
        _ => lesson_id.to_owned(),
    }
}

fn lesson_source_identity(lesson_id: &str, course_id: &str) -> String {
    let prefix = format!("{course_id}/");
    lesson_id
        .strip_prefix(&prefix)
        .unwrap_or(lesson_id)
        .to_owned()
}

fn derived_lesson_title(lesson_id: &str) -> String {
    let tail = lesson_id.rsplit('/').next().unwrap_or(lesson_id);
    let tail = tail.rsplit(':').next().unwrap_or(tail);
    let stem = match tail.rsplit_once('.') {
        Some((stem, _ext)) if !stem.is_empty() => stem,
        _ => tail,
    };
    if stem.trim().is_empty() {
        lesson_id.to_owned()
    } else {
        stem.to_owned()
    }
}

fn derived_course_title(course_id: &str) -> String {
    let tail = course_id
        .rsplit(':')
        .next()
        .unwrap_or(course_id)
        .trim()
        .to_owned();
    if tail.is_empty() {
        course_id.to_owned()
    } else {
        tail
    }
}

fn infer_lesson_kind(lesson_id: &str) -> LessonKind {
    let extension = lesson_id.rsplit('.').next().unwrap_or_default();
    let is_video = ["mp4", "mkv", "webm", "mov", "avi"]
        .iter()
        .any(|candidate| extension.eq_ignore_ascii_case(candidate));
    if is_video && lesson_id.contains('.') {
        LessonKind::Video
    } else {
        LessonKind::File
    }
}

// ---- Task/link parsing -----------------------------------------------------

struct TaskParseState {
    seen_ids: HashSet<String>,
    positions: HashMap<(String, Option<String>), i64>,
}

impl TaskParseState {
    fn new() -> Self {
        Self {
            seen_ids: HashSet::new(),
            positions: HashMap::new(),
        }
    }

    fn next_position(&mut self, owner_kind: OwnerKind, owner_id: Option<&str>) -> i64 {
        let key = (
            owner_kind.as_str().to_owned(),
            owner_id.map(ToOwned::to_owned),
        );
        let entry = self.positions.entry(key).or_insert(0);
        let position = *entry;
        *entry += 1;
        position
    }
}

/// Parse one owned (course/roadmap/stage) task. Such tasks carry no
/// `createdAt` in the legacy writer, so valid ones get the documented
/// epoch sentinel; `doneAt` is validated when present.
fn parse_owned_task(
    value: &Value,
    owner_kind: OwnerKind,
    owner_id: Option<String>,
    builder: &mut Builder,
    state: &mut TaskParseState,
    tasks: &mut Vec<TaskPlan>,
) {
    let context = format!("{} task", owner_kind.as_str());
    let Some(object) = value.as_object() else {
        builder.warn(&format!("{context} skipped: not an object"));
        return;
    };
    builder.warn_unknown(
        object,
        &["id", "text", "tag", "done", "createdAt", "doneAt"],
        &context,
    );
    let Some(id) = json_str(object, "id").filter(|id| valid_id(id)) else {
        builder.warn(&format!("{context} skipped: missing or invalid id"));
        return;
    };
    let Some(text) = json_str(object, "text").filter(|text| valid_nonblank(text)) else {
        builder.warn(&format!(
            "{context} `{}` skipped: missing or blank text",
            error_preview(&id)
        ));
        return;
    };
    let done = match json_bool(object, "done") {
        Some(done) => done,
        None if !object.contains_key("done") => false,
        None => {
            builder.warn(&format!(
                "{context} `{}` skipped: done is not a boolean",
                error_preview(&id)
            ));
            return;
        }
    };
    let mut done_at = None;
    if let Some(raw_done_at) = object.get("doneAt")
        && !raw_done_at.is_null()
    {
        let Some(parsed) = parse_iso(raw_done_at) else {
            builder.warn(&format!(
                "{context} `{}` skipped: invalid doneAt timestamp",
                error_preview(&id)
            ));
            return;
        };
        if done {
            done_at = Some(parsed);
        } else {
            builder.warn(&format!(
                "{context} `{}`: doneAt present on an open task; timestamp ignored",
                error_preview(&id)
            ));
        }
    }
    let created_at = match object.get("createdAt") {
        None | Some(Value::Null) => sentinel_instant(),
        Some(raw) => {
            let Some(parsed) = parse_iso(raw) else {
                builder.warn(&format!(
                    "{context} `{}` skipped: invalid createdAt timestamp",
                    error_preview(&id)
                ));
                return;
            };
            parsed
        }
    };
    if state.seen_ids.contains(&id) {
        builder.warn(&format!(
            "duplicate task id `{}` skipped",
            error_preview(&id)
        ));
        return;
    }
    let tag = json_str(object, "tag").filter(|tag| !tag.is_empty());
    let position = state.next_position(owner_kind, owner_id.as_deref());
    state.seen_ids.insert(id.clone());
    tasks.push(TaskPlan {
        id,
        owner_kind,
        owner_id,
        text,
        tag,
        done,
        created_at,
        done_at,
        position,
    });
}

struct LinkParseState {
    seen_ids: HashSet<String>,
    positions: HashMap<(String, Option<String>), i64>,
}

impl LinkParseState {
    fn new() -> Self {
        Self {
            seen_ids: HashSet::new(),
            positions: HashMap::new(),
        }
    }

    fn next_position(&mut self, owner_kind: OwnerKind, owner_id: Option<&str>) -> i64 {
        let key = (
            owner_kind.as_str().to_owned(),
            owner_id.map(ToOwned::to_owned),
        );
        let entry = self.positions.entry(key).or_insert(0);
        let position = *entry;
        *entry += 1;
        position
    }
}

/// Preserve the small structured extras a legacy link can carry
/// (snippet truncation flag, Readily save instant) as compact JSON in
/// `links.metadata`; invalid timestamps warn and are omitted.
fn link_metadata(
    object: &Map<String, Value>,
    context: &str,
    id: &str,
    builder: &mut Builder,
) -> Option<String> {
    let mut metadata: Map<String, Value> = Map::new();
    if let Some(truncated) = json_bool(object, "truncated") {
        metadata.insert("truncated".to_owned(), Value::Bool(truncated));
    }
    if let Some(raw_saved) = object.get("readilySavedAt")
        && !raw_saved.is_null()
    {
        match parse_iso(raw_saved) {
            Some(saved) => {
                metadata.insert(
                    "readilySavedAt".to_owned(),
                    Value::String(saved.to_storage_string()),
                );
            }
            None => builder.warn(&format!(
                "{context} `{}`: invalid readilySavedAt timestamp ignored",
                error_preview(id)
            )),
        }
    }
    if metadata.is_empty() {
        None
    } else {
        Some(Value::Object(metadata).to_string())
    }
}

fn parse_link(
    value: &Value,
    owner_kind: OwnerKind,
    owner_id: Option<String>,
    builder: &mut Builder,
    state: &mut LinkParseState,
    links: &mut Vec<LinkPlan>,
) {
    let context = format!("{} link", owner_kind.as_str());
    let Some(object) = value.as_object() else {
        builder.warn(&format!("{context} skipped: not an object"));
        return;
    };
    builder.warn_unknown(
        object,
        &[
            "id",
            "title",
            "kind",
            "url",
            "text",
            "content",
            "createdAt",
            "readilySavedAt",
            "truncated",
        ],
        &context,
    );
    let Some(id) = json_str(object, "id").filter(|id| valid_id(id)) else {
        builder.warn(&format!("{context} skipped: missing or invalid id"));
        return;
    };
    let Some(created_at) = object.get("createdAt").and_then(parse_iso) else {
        builder.warn(&format!(
            "{context} `{}` skipped: missing or invalid createdAt timestamp",
            error_preview(&id)
        ));
        return;
    };
    let raw_body = json_str(object, "url")
        .or_else(|| json_str(object, "text"))
        .or_else(|| json_str(object, "content"));
    let Some(body) = raw_body else {
        builder.warn(&format!(
            "{context} `{}` skipped: missing url/text content",
            error_preview(&id)
        ));
        return;
    };
    let kind = json_str(object, "kind")
        .filter(|kind| valid_nonblank(kind))
        .unwrap_or_else(|| {
            if object.contains_key("url") {
                "link".to_owned()
            } else {
                "snippet".to_owned()
            }
        });
    // URLs are stored credential-free; snippets are text and stay verbatim.
    let stored = if object.contains_key("url") || kind == "link" {
        let stripped = strip_url_credentials(&body);
        if stripped != body {
            builder.warn(&format!(
                "{context} `{}`: credentials removed from URL {}",
                error_preview(&id),
                error_preview(&redact_url(&body))
            ));
        }
        stripped
    } else {
        body
    };
    if state.seen_ids.contains(&id) {
        builder.warn(&format!(
            "duplicate link id `{}` skipped",
            error_preview(&id)
        ));
        return;
    }
    let metadata = link_metadata(object, &context, &id, builder);
    let position = state.next_position(owner_kind, owner_id.as_deref());
    state.seen_ids.insert(id.clone());
    links.push(LinkPlan {
        id,
        owner_kind,
        owner_id,
        kind,
        title: json_str(object, "title").unwrap_or_default(),
        url_or_text: stored,
        created_at,
        position,
        metadata,
    });
}

// ---- Plan construction ------------------------------------------------------

// Sequential deterministic pipeline over shared dedupe state; the
// steps are order-dependent (scan -> overrides -> state -> roadmaps).
#[allow(clippy::too_many_lines)]
fn build_plan(
    root: &Path,
    builder: &mut Builder,
    sources: &mut BTreeMap<String, String>,
) -> FatalResult<(Plan, u64, u64)> {
    // Parse durable sources in a fixed order so the first fatal error is
    // deterministic: config, library, state, data. Scan is cache (lenient).
    let config = read_source_object(root, &CONFIG_FILE)?;
    let library = read_source_object(root, &LIBRARY_FILE)?;
    let state = read_source_object(root, &STATE_FILE)?;
    let data = read_source_object(root, &DATA_FILE)?;
    let scan = read_scan_object(root, builder);

    let scan_file_present = root.join(SCAN_FILE.relative).is_file();
    for (label, present) in [
        ("config.json", config.is_some()),
        ("library.json", library.is_some()),
        ("state.json", state.is_some()),
        ("scan.json", scan.is_some()),
        ("data.json", data.is_some()),
    ] {
        // A present-but-malformed scan.json is reported as malformed,
        // not additionally as missing.
        let file_present = if label == "scan.json" {
            scan_file_present
        } else {
            present
        };
        sources.insert(
            label.to_owned(),
            if present {
                "found"
            } else if file_present {
                "malformed"
            } else {
                "missing"
            }
            .to_owned(),
        );
        if !file_present {
            builder.warn(&format!("optional source {label} is missing"));
        }
    }
    let notes_skipped = count_notes(root);
    sources.insert(
        "notes".to_owned(),
        if notes_skipped > 0 {
            "present"
        } else {
            "absent"
        }
        .to_owned(),
    );
    if notes_skipped > 0 {
        builder.warn(&format!(
            "notes deliberately skipped: {notes_skipped} note file(s) present; contents were not read"
        ));
    }
    let covers_present = root.join("cache/study/covers").is_dir();
    sources.insert(
        "covers".to_owned(),
        if covers_present { "present" } else { "absent" }.to_owned(),
    );

    let valid_source_count = u64::from(config.is_some())
        + u64::from(library.is_some())
        + u64::from(state.is_some())
        + u64::from(data.is_some())
        + u64::from(scan.is_some());

    let mut plan = Plan {
        roots: Vec::new(),
        folders: Vec::new(),
        areas: Vec::new(),
        prefs: PrefsPlan::default(),
        habits: Vec::new(),
        habit_logs: Vec::new(),
        tasks: Vec::new(),
        links: Vec::new(),
        sessions: Vec::new(),
        courses: Vec::new(),
        lessons: Vec::new(),
        bookmarks: Vec::new(),
        progress: Vec::new(),
        last_playback: None,
        watch_days: Vec::new(),
        downloads: Vec::new(),
        downloads_detected: 0,
        web_sources: Vec::new(),
        web_definitions: 0,
        roadmaps: Vec::new(),
        stages: Vec::new(),
        course_refs: Vec::new(),
        probes: Vec::new(),
        scan_docs: Vec::new(),
        scan_roots: 0,
        scan_courses: 0,
        scan_lessons: 0,
        lesson_overrides: 0,
        fill_counts: BTreeMap::new(),
    };

    let mut task_state = TaskParseState::new();
    let mut link_state = LinkParseState::new();
    let mut warned_unresolved_lessons: HashSet<String> = HashSet::new();
    // (course_id, source_identity) already planned, and lesson IDs
    // skipped because of a collision under that UNIQUE key. Colliding
    // later lessons are skipped with a warning in the plan instead of
    // failing the whole transaction at write time.
    let mut lesson_source_keys: HashSet<(String, String)> = HashSet::new();
    let mut skipped_lesson_ids: HashSet<String> = HashSet::new();
    let mut creation_seq: usize = 0;

    // -- Config: roots + recognized preferences -------------------------
    let mut root_ids: HashSet<String> = HashSet::new();
    let mut root_paths: HashSet<String> = HashSet::new();
    let mut offline_roots: HashSet<String> = HashSet::new();
    if let Some(config) = &config {
        builder.warn_unknown(
            config,
            &[
                "version",
                "roots",
                "player",
                "seenThreshold",
                "resumeRewind",
                "reportSeconds",
                "streakMinutes",
                "readily",
                "web",
            ],
            "config.json",
        );
        match json_arr(config, "roots") {
            Some(roots) => {
                for entry in roots {
                    let Some(entry_obj) = entry.as_object() else {
                        builder.warn("config root skipped: not an object");
                        continue;
                    };
                    builder.warn_unknown(entry_obj, &["id", "path", "layout"], "config root");
                    let (Some(id), Some(path)) =
                        (json_str(entry_obj, "id"), json_str(entry_obj, "path"))
                    else {
                        builder.warn("config root skipped: missing id/path");
                        continue;
                    };
                    if !valid_id(&id) || id.contains(':') || !valid_nonblank(&path) {
                        builder.warn("config root skipped: invalid id or path");
                        continue;
                    }
                    if !root_ids.insert(id.clone()) {
                        builder.warn(&format!(
                            "duplicate library root id `{}` skipped",
                            error_preview(&id)
                        ));
                        continue;
                    }
                    if !root_paths.insert(path.clone()) {
                        builder.warn(&format!(
                            "duplicate library root path for root `{}` skipped",
                            error_preview(&id)
                        ));
                        root_ids.remove(&id);
                        continue;
                    }
                    let position = i64_of(plan.roots.len());
                    if path.starts_with('/') && !Path::new(&path).is_dir() {
                        offline_roots.insert(id.clone());
                        builder.warn(&format!(
                            "library root `{}` is unavailable; cached course metadata will be retained",
                            error_preview(&id)
                        ));
                    }
                    plan.roots.push(RootPlan { id, path, position });
                }
            }
            None if config.contains_key("roots") => {
                builder.warn("config roots is not an array; ignored");
            }
            None => {}
        }
        if let Some(raw) = config.get("streakMinutes") {
            match raw.as_i64().filter(|value| *value > 0) {
                Some(minutes) => plan.prefs.streak_minutes = minutes,
                None => {
                    builder.warn("config streakMinutes is invalid; using the 10 minute default");
                }
            }
        }
        if let Some(raw) = config.get("seenThreshold") {
            match raw
                .as_f64()
                .filter(|v| v.is_finite() && *v > 0.0 && *v < 1.0)
            {
                Some(threshold) => plan.prefs.seen_threshold = threshold,
                None => builder.warn("config seenThreshold is invalid; using the 0.9 default"),
            }
        }
        if let Some(raw) = config.get("resumeRewind") {
            match raw.as_i64().filter(|value| *value >= 0) {
                Some(rewind) => plan.prefs.resume_rewind_seconds = rewind,
                None => builder.warn("config resumeRewind is invalid; using the 5 second default"),
            }
        }
    }

    // -- Scan cache: courses/lessons/docs/probe files --------------------
    // Lesson -> (root scanned_at, course_id) learned during the scan,
    // used as the probe timestamp fallback for `files` entries.
    let mut lesson_scan_time: HashMap<String, InstantUtc> = HashMap::new();
    let mut scan_seen_courses: HashSet<String> = HashSet::new();
    let mut course_index: HashMap<String, usize> = HashMap::new();

    let ensure_course = |plan: &mut Plan,
                         course_index: &mut HashMap<String, usize>,
                         id: &str,
                         title: Option<String>,
                         topic: Option<String>,
                         root_id: Option<String>,
                         source_identity: String|
     -> usize {
        if let Some(&index) = course_index.get(id) {
            return index;
        }
        let position = i64_of(plan.courses.len());
        plan.courses.push(CoursePlan {
            id: id.to_owned(),
            title: title
                .filter(|t| valid_nonblank(t))
                .unwrap_or_else(|| derived_course_title(id)),
            topic: topic.unwrap_or_default(),
            readily_tag: None,
            cover_path: None,
            root_id,
            source_identity,
            position,
        });
        let index = plan.courses.len() - 1;
        course_index.insert(id.to_owned(), index);
        index
    };

    if let Some(scan) = &scan {
        builder.warn_unknown(scan, &["version", "roots", "files", "probed"], "scan.json");
        let scan_roots_obj = json_obj(scan, "roots").cloned().unwrap_or_default();
        plan.scan_roots = scan_roots_obj.len() as u64;
        // Deterministic root order: config roots first (config order),
        // then any remaining scan roots sorted by key.
        let mut root_order: Vec<String> = Vec::new();
        for existing in &plan.roots {
            if scan_roots_obj.contains_key(&existing.id) {
                root_order.push(existing.id.clone());
            }
        }
        let mut extra_keys: Vec<String> = sorted_keys(&scan_roots_obj)
            .into_iter()
            .filter(|key| !root_order.contains(key))
            .collect();
        extra_keys.sort();
        root_order.extend(extra_keys);

        let mut seen_scan_lessons: HashSet<String> = HashSet::new();
        let mut seen_docs: HashSet<(String, String)> = HashSet::new();
        for root_key in &root_order {
            let Some(root_obj) = scan_roots_obj.get(root_key).and_then(Value::as_object) else {
                builder.warn(&format!(
                    "scan root `{}` skipped: not an object",
                    error_preview(root_key)
                ));
                continue;
            };
            let scanned_at = match root_obj.get("scannedAt") {
                None | Some(Value::Null) => None,
                Some(raw) => {
                    if let Some(parsed) = parse_iso(raw) {
                        Some(parsed)
                    } else {
                        builder.warn(&format!(
                            "scan root `{}`: invalid scannedAt timestamp ignored",
                            error_preview(root_key)
                        ));
                        None
                    }
                }
            };
            let Some(course_values) = json_arr(root_obj, "courses") else {
                if root_obj.contains_key("courses") {
                    builder.warn(&format!(
                        "scan root `{}`: courses is not an array; ignored",
                        error_preview(root_key)
                    ));
                }
                continue;
            };
            for course_value in course_values {
                let Some(course_obj) = course_value.as_object() else {
                    builder.warn("scan course skipped: not an object");
                    continue;
                };
                builder.warn_unknown(
                    course_obj,
                    &[
                        "id",
                        "rootId",
                        "relpath",
                        "folderId",
                        "title",
                        "topic",
                        "lessons",
                        "docs",
                        "images",
                        "autoCover",
                        "coverPath",
                        "sourceUrl",
                        "sourceKind",
                    ],
                    "scan course",
                );
                let Some(course_id) = json_str(course_obj, "id").filter(|id| valid_id(id)) else {
                    builder.warn("scan course skipped: missing or invalid id");
                    continue;
                };
                let is_duplicate_course = !scan_seen_courses.insert(course_id.clone());
                if is_duplicate_course {
                    builder.warn(&format!(
                        "duplicate scan course `{}`; first occurrence kept",
                        error_preview(&course_id)
                    ));
                } else {
                    plan.scan_courses += 1;
                }
                let scan_root_id = json_str(course_obj, "rootId");
                let course_root = match scan_root_id.as_deref() {
                    Some("web") | None => None,
                    Some(root_id) => root_ids.contains(root_id).then(|| root_id.to_owned()),
                };
                let relpath = json_str(course_obj, "relpath").unwrap_or_default();
                let source_identity = if relpath.is_empty() {
                    course_id.clone()
                } else {
                    relpath
                };
                let course_idx = ensure_course(
                    &mut plan,
                    &mut course_index,
                    &course_id,
                    json_str(course_obj, "title"),
                    json_str(course_obj, "topic"),
                    course_root.clone(),
                    source_identity,
                );
                if is_duplicate_course {
                    // Keep first metadata; lessons below still merge by ID.
                } else if let Some(cover) = json_str(course_obj, "coverPath")
                    .filter(|cover| valid_nonblank(cover))
                    .or_else(|| {
                        json_str(course_obj, "autoCover").filter(|cover| valid_nonblank(cover))
                    })
                {
                    plan.courses[course_idx].cover_path = Some(strip_url_credentials(&cover));
                }

                let Some(lesson_values) = json_arr(course_obj, "lessons") else {
                    continue;
                };
                for lesson_value in lesson_values {
                    let Some(lesson_obj) = lesson_value.as_object() else {
                        builder.warn("scan lesson skipped: not an object");
                        continue;
                    };
                    builder.warn_unknown(
                        lesson_obj,
                        &[
                            "id",
                            "relpath",
                            "name",
                            "group",
                            "size",
                            "mtimeNs",
                            "title",
                            "number",
                            "url",
                            "site",
                            "videoId",
                            "available",
                            "source",
                            "duration",
                        ],
                        "scan lesson",
                    );
                    let Some(lesson_id) = json_str(lesson_obj, "id").filter(|id| valid_id(id))
                    else {
                        builder.warn("scan lesson skipped: missing or invalid id");
                        continue;
                    };
                    if !seen_scan_lessons.insert(lesson_id.clone()) {
                        builder.warn(&format!(
                            "duplicate scan lesson id `{}` skipped; first occurrence kept",
                            error_preview(&lesson_id)
                        ));
                        continue;
                    }
                    if plan.lessons.iter().any(|l| l.id == lesson_id) {
                        continue;
                    }
                    let site = json_str(lesson_obj, "site");
                    let source = json_str(lesson_obj, "source");
                    let kind =
                        if site.as_deref() == Some("web") || source.as_deref() == Some("site") {
                            LessonKind::Article
                        } else {
                            LessonKind::Video
                        };
                    let relpath = json_str(lesson_obj, "relpath").unwrap_or_default();
                    let source_identity = if relpath.is_empty() {
                        lesson_source_identity(&lesson_id, &course_id)
                    } else {
                        relpath
                    };
                    if !lesson_source_keys.insert((course_id.clone(), source_identity.clone())) {
                        skipped_lesson_ids.insert(lesson_id.clone());
                        builder.warn(&format!(
                            "lesson `{}` skipped: source identity collides with an earlier lesson in the same course; first occurrence kept",
                            error_preview(&lesson_id)
                        ));
                        continue;
                    }
                    let title = json_str(lesson_obj, "title")
                        .filter(|t| valid_nonblank(t))
                        .or_else(|| json_str(lesson_obj, "name").filter(|t| valid_nonblank(t)))
                        .unwrap_or_else(|| derived_lesson_title(&lesson_id));
                    let source_url = json_str(lesson_obj, "url").map(|url| {
                        let stripped = strip_url_credentials(&url);
                        if stripped != url {
                            builder.warn(&format!(
                                "credentials removed from lesson URL {}",
                                error_preview(&redact_url(&url))
                            ));
                        }
                        stripped
                    });
                    let available = json_bool(lesson_obj, "available").unwrap_or(true);
                    let root_offline = course_root
                        .as_ref()
                        .is_some_and(|root_id| offline_roots.contains(root_id));
                    let availability = if available && !root_offline {
                        "available"
                    } else {
                        "unavailable"
                    };
                    if let Some(scanned) = scanned_at {
                        lesson_scan_time.insert(lesson_id.clone(), scanned);
                    }
                    plan.scan_lessons += 1;
                    plan.lessons.push(LessonPlan {
                        id: lesson_id,
                        course_id: course_id.clone(),
                        title,
                        source_identity,
                        hidden: false,
                        kind,
                        availability: availability.to_owned(),
                        group_name: json_str(lesson_obj, "group").unwrap_or_default(),
                        source_url,
                        site,
                        external_id: json_str(lesson_obj, "videoId"),
                        ordinal: json_i64(lesson_obj, "number").unwrap_or(0),
                        creation_seq,
                        from_scan: true,
                    });
                    creation_seq += 1;
                }

                if let Some(doc_values) = json_arr(course_obj, "docs") {
                    for doc_value in doc_values {
                        let Some(doc_obj) = doc_value.as_object() else {
                            continue;
                        };
                        let name = json_str(doc_obj, "name").unwrap_or_default();
                        let relpath = json_str(doc_obj, "relpath")
                            .filter(|value| valid_nonblank(value))
                            .unwrap_or_else(|| name.clone());
                        if relpath.is_empty()
                            || !seen_docs.insert((course_id.clone(), relpath.clone()))
                        {
                            continue;
                        }
                        plan.scan_docs.push(ScanDocPlan {
                            course_id: course_id.clone(),
                            relpath,
                            name,
                            size_bytes: json_i64(doc_obj, "size")
                                .filter(|size| *size >= 0)
                                .unwrap_or(0),
                            ext: json_str(doc_obj, "ext").unwrap_or_default(),
                        });
                    }
                }
            }
        }

        // Cached probe durations -> probe_cache only. Entries with a
        // probe error are kept as cache rows carrying the (redacted)
        // error so a 0-second duration is never mistaken for a probe.
        if let Some(files_obj) = json_obj(scan, "files") {
            let fallback_time = lesson_scan_time
                .values()
                .min()
                .copied()
                .or_else(|| InstantUtc::from_epoch_seconds(0).ok())
                .unwrap_or_else(sentinel_instant);
            for key in sorted_keys(files_obj) {
                let Some(file_obj) = files_obj.get(&key).and_then(Value::as_object) else {
                    builder.warn(&format!(
                        "scan file record `{}` skipped: not an object",
                        error_preview(&key)
                    ));
                    continue;
                };
                let Some(duration) = json_f64(file_obj, "duration").filter(|d| *d >= 0.0) else {
                    builder.warn(&format!(
                        "scan file record `{}` skipped: missing or invalid duration",
                        error_preview(&key)
                    ));
                    continue;
                };
                let error_text = json_str(file_obj, "error").unwrap_or_default();
                let error = if error_text.trim().is_empty() {
                    None
                } else {
                    builder.warn(&format!(
                        "cached probe error for `{}`: {}",
                        error_preview(&key),
                        error_preview(&error_text)
                    ));
                    Some(truncate_for_error(&error_text, 200))
                };
                let probed_at = lesson_scan_time.get(&key).copied().unwrap_or(fallback_time);
                plan.probes.push(ProbePlan {
                    path: key,
                    size_bytes: json_i64(file_obj, "size")
                        .filter(|size| *size >= 0)
                        .unwrap_or(0),
                    modified_ns: json_i64(file_obj, "mtimeNs")
                        .filter(|mtime| *mtime >= 0)
                        .unwrap_or(0),
                    duration_seconds: duration,
                    probed_at,
                    error,
                });
            }
        }
    }

    // -- Library: folders, course overrides, lesson overrides -----------
    let mut course_orders: HashMap<String, Vec<String>> = HashMap::new();
    let mut course_override_tasks: Vec<(String, Map<String, Value>)> = Vec::new();
    if let Some(library) = &library {
        builder.warn_unknown(
            library,
            &[
                "version", "folders", "courses", "lessons", "roadmaps", "web",
            ],
            "library.json",
        );
        if let Some(folders_obj) = json_obj(library, "folders") {
            for folder_id in sorted_keys(folders_obj) {
                if !valid_id(&folder_id) {
                    builder.warn(&format!(
                        "library folder `{}` skipped: invalid id",
                        error_preview(&folder_id)
                    ));
                    continue;
                }
                let layout = match folders_obj.get(&folder_id) {
                    Some(Value::Object(entry)) => {
                        json_str(entry, "layout").unwrap_or_else(|| "folders".to_owned())
                    }
                    Some(Value::String(layout)) => layout.clone(),
                    _ => "folders".to_owned(),
                };
                let position = i64_of(plan.folders.len());
                plan.folders.push(FolderPlan {
                    id: folder_id,
                    layout,
                    position,
                });
            }
        }

        if let Some(courses_obj) = json_obj(library, "courses") {
            for course_id in sorted_keys(courses_obj) {
                let Some(course_obj) = courses_obj.get(&course_id).and_then(Value::as_object)
                else {
                    builder.warn(&format!(
                        "library course `{}` skipped: not an object",
                        error_preview(&course_id)
                    ));
                    continue;
                };
                if !valid_id(&course_id) {
                    builder.warn(&format!(
                        "library course `{}` skipped: invalid id",
                        error_preview(&course_id)
                    ));
                    continue;
                }
                builder.warn_unknown(
                    course_obj,
                    &[
                        "title",
                        "topic",
                        "readilyTag",
                        "cover",
                        "order",
                        "tasks",
                        "links",
                    ],
                    "library course",
                );
                let idx = ensure_course(
                    &mut plan,
                    &mut course_index,
                    &course_id,
                    json_str(course_obj, "title"),
                    json_str(course_obj, "topic"),
                    None,
                    course_id.clone(),
                );
                let course = &mut plan.courses[idx];
                if let Some(title) = json_str(course_obj, "title").filter(|t| valid_nonblank(t)) {
                    course.title = title;
                }
                if let Some(topic) = json_str(course_obj, "topic") {
                    course.topic = topic;
                }
                course.readily_tag =
                    json_str(course_obj, "readilyTag").filter(|tag| valid_nonblank(tag));
                if let Some(cover) = json_str(course_obj, "cover").filter(|c| valid_nonblank(c)) {
                    course.cover_path = Some(strip_url_credentials(&cover));
                }
                if let Some(order_values) = json_arr(course_obj, "order") {
                    let mut order: Vec<String> = Vec::new();
                    for value in order_values {
                        match value.as_str() {
                            Some(lesson_id) if valid_id(lesson_id) => {
                                if !order.iter().any(|seen| seen == lesson_id) {
                                    order.push(lesson_id.to_owned());
                                }
                            }
                            _ => builder.warn(&format!(
                                "library course `{}`: invalid entry in order list ignored",
                                error_preview(&course_id)
                            )),
                        }
                    }
                    course_orders.insert(course_id.clone(), order);
                }
                course_override_tasks.push((course_id, course_obj.clone()));
            }
        }

        if let Some(lessons_obj) = json_obj(library, "lessons") {
            for lesson_id in sorted_keys(lessons_obj) {
                let Some(lesson_obj) = lessons_obj.get(&lesson_id).and_then(Value::as_object)
                else {
                    builder.warn(&format!(
                        "library lesson `{}` skipped: not an object",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                if !valid_id(&lesson_id) {
                    builder.warn(&format!(
                        "library lesson skipped: invalid id `{}`",
                        error_preview(&lesson_id)
                    ));
                    continue;
                }
                builder.warn_unknown(
                    lesson_obj,
                    &["title", "hidden", "bookmarks"],
                    "library lesson",
                );
                plan.lesson_overrides += 1;
                let course_id = course_id_for_lesson(&lesson_id);
                let course_idx = ensure_course(
                    &mut plan,
                    &mut course_index,
                    &course_id,
                    None,
                    None,
                    None,
                    course_id.clone(),
                );
                let _ = course_idx;
                let custom_title = json_str(lesson_obj, "title").filter(|t| valid_nonblank(t));
                let hidden = json_bool(lesson_obj, "hidden");
                let mut lesson_skipped = false;
                if let Some(existing) = plan
                    .lessons
                    .iter_mut()
                    .find(|lesson| lesson.id == lesson_id)
                {
                    if let Some(title) = custom_title.clone() {
                        existing.title = title;
                    }
                    if let Some(hidden) = hidden {
                        existing.hidden = hidden;
                    }
                } else {
                    let source_identity = lesson_source_identity(&lesson_id, &course_id);
                    let inserted =
                        lesson_source_keys.insert((course_id.clone(), source_identity.clone()));
                    if inserted {
                        if warned_unresolved_lessons.insert(lesson_id.clone()) {
                            builder.warn(&format!(
                                "unresolved lesson reference `{}` retained from library metadata (absent from scan cache)",
                                error_preview(&lesson_id)
                            ));
                        }
                        plan.lessons.push(LessonPlan {
                            id: lesson_id.clone(),
                            course_id: course_id.clone(),
                            title: custom_title.unwrap_or_else(|| derived_lesson_title(&lesson_id)),
                            source_identity,
                            hidden: hidden.unwrap_or(false),
                            kind: infer_lesson_kind(&lesson_id),
                            availability: "unavailable".to_owned(),
                            group_name: String::new(),
                            source_url: None,
                            site: None,
                            external_id: None,
                            ordinal: 0,
                            creation_seq,
                            from_scan: false,
                        });
                        creation_seq += 1;
                    } else {
                        lesson_skipped = true;
                        skipped_lesson_ids.insert(lesson_id.clone());
                        builder.warn(&format!(
                            "lesson `{}` skipped: source identity collides with an earlier lesson in the same course; first occurrence kept",
                            error_preview(&lesson_id)
                        ));
                    }
                }

                if lesson_skipped {
                    // Collision warning already emitted above; its
                    // bookmarks are skipped with the lesson.
                } else if let Some(bookmark_values) = json_arr(lesson_obj, "bookmarks") {
                    for bookmark_value in bookmark_values {
                        let Some(bookmark_obj) = bookmark_value.as_object() else {
                            builder.warn(&format!(
                                "bookmark on `{}` skipped: not an object",
                                error_preview(&lesson_id)
                            ));
                            continue;
                        };
                        builder.warn_unknown(
                            bookmark_obj,
                            &["id", "at", "text", "createdAt"],
                            "bookmark",
                        );
                        let Some(bookmark_id) =
                            json_str(bookmark_obj, "id").filter(|id| valid_id(id))
                        else {
                            builder.warn(&format!(
                                "bookmark on `{}` skipped: missing or invalid id",
                                error_preview(&lesson_id)
                            ));
                            continue;
                        };
                        let Some(at) = json_f64(bookmark_obj, "at").filter(|at| *at >= 0.0) else {
                            builder.warn(&format!(
                                "bookmark `{}` skipped: missing or invalid at position",
                                error_preview(&bookmark_id)
                            ));
                            continue;
                        };
                        let Some(created_at) = bookmark_obj.get("createdAt").and_then(parse_iso)
                        else {
                            builder.warn(&format!(
                                "bookmark `{}` skipped: missing or invalid createdAt timestamp",
                                error_preview(&bookmark_id)
                            ));
                            continue;
                        };
                        if plan.bookmarks.iter().any(|b| b.id == bookmark_id) {
                            builder.warn(&format!(
                                "duplicate bookmark id `{}` skipped; first occurrence kept",
                                error_preview(&bookmark_id)
                            ));
                            continue;
                        }
                        plan.bookmarks.push(BookmarkPlan {
                            id: bookmark_id,
                            lesson_id: lesson_id.clone(),
                            at_seconds: at,
                            text: json_str(bookmark_obj, "text").unwrap_or_default(),
                            created_at,
                        });
                    }
                } else if lesson_obj.contains_key("bookmarks") {
                    builder.warn(&format!(
                        "library lesson `{}`: bookmarks is not an array; ignored",
                        error_preview(&lesson_id)
                    ));
                }
            }
        }
    }

    // Course tasks/links from library course overrides.
    for (course_id, course_obj) in &course_override_tasks {
        if let Some(task_values) = json_arr(course_obj, "tasks") {
            for task_value in task_values {
                parse_owned_task(
                    task_value,
                    OwnerKind::Course,
                    Some(course_id.clone()),
                    builder,
                    &mut task_state,
                    &mut plan.tasks,
                );
            }
        }
        if let Some(link_values) = json_arr(course_obj, "links") {
            for link_value in link_values {
                parse_link(
                    link_value,
                    OwnerKind::Course,
                    Some(course_id.clone()),
                    builder,
                    &mut link_state,
                    &mut plan.links,
                );
            }
        }
    }

    // -- Web definitions (library.web), passwords never imported -------
    if let Some(library) = &library
        && let Some(web_obj) = json_obj(library, "web")
    {
        for course_id in sorted_keys(web_obj) {
            let Some(definition) = web_obj.get(&course_id).and_then(Value::as_object) else {
                builder.warn(&format!(
                    "web definition `{}` skipped: not an object",
                    error_preview(&course_id)
                ));
                continue;
            };
            if !valid_id(&course_id) {
                builder.warn("web definition skipped: invalid course id");
                continue;
            }
            builder.warn_unknown(definition, &["addedAt", "sources"], "web definition");
            let added_at = match definition.get("addedAt") {
                None | Some(Value::Null) => None,
                Some(raw) => {
                    if let Some(parsed) = parse_iso(raw) {
                        Some(parsed)
                    } else {
                        builder.warn(&format!(
                            "web definition `{}`: invalid addedAt timestamp ignored",
                            error_preview(&course_id)
                        ));
                        None
                    }
                }
            };
            let _ = ensure_course(
                &mut plan,
                &mut course_index,
                &course_id,
                None,
                None,
                None,
                course_id.clone(),
            );
            plan.web_definitions += 1;
            if let Some(source_values) = json_arr(definition, "sources") {
                let mut position = i64_of(
                    plan.web_sources
                        .iter()
                        .filter(|source| source.course_id == course_id)
                        .count(),
                );
                for source_value in source_values {
                    let Some(source_obj) = source_value.as_object() else {
                        builder.warn(&format!(
                            "web source for `{}` skipped: not an object",
                            error_preview(&course_id)
                        ));
                        continue;
                    };
                    builder.warn_unknown(source_obj, &["kind", "url", "password"], "web source");
                    let (Some(kind), Some(url)) = (
                        json_str(source_obj, "kind").filter(|kind| valid_nonblank(kind)),
                        json_str(source_obj, "url").filter(|url| valid_nonblank(url)),
                    ) else {
                        builder.warn(&format!(
                            "web source for `{}` skipped: missing kind or url",
                            error_preview(&course_id)
                        ));
                        continue;
                    };
                    let stripped = strip_url_credentials(&url);
                    if stripped != url {
                        builder.warn(&format!(
                            "credentials removed from web source URL for `{}`: {}",
                            error_preview(&course_id),
                            error_preview(&redact_url(&url))
                        ));
                    }
                    let has_password = match source_obj.get("password") {
                        None | Some(Value::Null) => false,
                        Some(Value::String(password)) => !password.is_empty(),
                        Some(_) => true,
                    };
                    if has_password {
                        builder.passwords_skipped += 1;
                        builder.warn(&format!(
                            "protected web source for `{}` ({}) requires reauthentication; password not imported",
                            error_preview(&course_id),
                            error_preview(&kind)
                        ));
                    }
                    plan.web_sources.push(WebSourcePlan {
                        course_id: course_id.clone(),
                        position,
                        kind,
                        url: stripped,
                        requires_auth: has_password,
                        added_at,
                    });
                    position += 1;
                }
            }
        }
    }

    // -- Data store: areas, habits, logs, global tasks, sessions, prefs -
    let mut area_by_lower: HashMap<String, String> = HashMap::new();
    if let Some(data) = &data {
        builder.warn_unknown(
            data,
            &[
                "version",
                "habits",
                "habitLogs",
                "tasks",
                "sessions",
                "areas",
                "prefs",
            ],
            "data.json",
        );
        if let Some(area_values) = json_arr(data, "areas") {
            for area_value in area_values {
                let Some(name) = area_value.as_str() else {
                    builder.warn("area skipped: not a string");
                    continue;
                };
                if !valid_nonblank(name) {
                    builder.warn("area skipped: empty name");
                    continue;
                }
                if !valid_id(name) {
                    builder.warn(&format!(
                        "area `{}` skipped: invalid name",
                        error_preview(name)
                    ));
                    continue;
                }
                let key = name.trim().to_ascii_lowercase();
                if area_by_lower.contains_key(&key) {
                    builder.warn(&format!(
                        "duplicate area `{}` skipped; first occurrence kept",
                        error_preview(name)
                    ));
                    continue;
                }
                area_by_lower.insert(key, name.to_owned());
                let position = i64_of(plan.areas.len());
                plan.areas.push(AreaPlan {
                    name: name.to_owned(),
                    position,
                });
            }
        }

        if let Some(prefs_obj) = json_obj(data, "prefs") {
            match json_i64(prefs_obj, "focusMinutes").filter(|minutes| *minutes > 0) {
                Some(minutes) => {
                    plan.prefs.focus_seconds = minutes.saturating_mul(60);
                }
                None if prefs_obj.contains_key("focusMinutes") => {
                    builder.warn("prefs focusMinutes is invalid; using the 25 minute default");
                }
                None => {}
            }
            match json_i64(prefs_obj, "breakMinutes").filter(|minutes| *minutes >= 0) {
                Some(minutes) => {
                    plan.prefs.break_seconds = minutes.saturating_mul(60);
                }
                None if prefs_obj.contains_key("breakMinutes") => {
                    builder.warn("prefs breakMinutes is invalid; using the 5 minute default");
                }
                None => {}
            }
            match json_str(prefs_obj, "lastLabel").filter(|label| valid_nonblank(label)) {
                Some(label) => plan.prefs.last_label = label,
                None if prefs_obj.contains_key("lastLabel") => {
                    builder.warn("prefs lastLabel is empty; using the Focus default");
                }
                None => {}
            }
        }

        let mut seen_habits: HashSet<String> = HashSet::new();
        if let Some(habit_values) = json_arr(data, "habits") {
            for habit_value in habit_values {
                let Some(habit_obj) = habit_value.as_object() else {
                    builder.warn("habit skipped: not an object");
                    continue;
                };
                builder.warn_unknown(
                    habit_obj,
                    &["id", "name", "createdDate", "createdAt", "archived"],
                    "habit",
                );
                let Some(id) = json_str(habit_obj, "id").filter(|id| valid_id(id)) else {
                    builder.warn("habit skipped: missing or invalid id");
                    continue;
                };
                let mut problems: Vec<String> = Vec::new();
                let name = json_str(habit_obj, "name").filter(|name| valid_nonblank(name));
                if name.is_none() {
                    problems.push("missing or blank name".to_owned());
                }
                let created_date =
                    json_str(habit_obj, "createdDate").and_then(|text| parse_date_str(&text));
                if created_date.is_none() {
                    problems.push("invalid createdDate".to_owned());
                }
                if let Some(raw_created) = habit_obj.get("createdAt")
                    && epoch_ms_instant(raw_created).is_none()
                {
                    problems.push("invalid createdAt timestamp".to_owned());
                }
                let archived = match json_bool(habit_obj, "archived") {
                    Some(value) => Some(value),
                    None if habit_obj.contains_key("archived") => {
                        problems.push("archived is not a boolean".to_owned());
                        None
                    }
                    None => Some(false),
                };
                if !problems.is_empty() {
                    builder.warn(&format!(
                        "habit `{}` skipped: {}",
                        error_preview(&id),
                        problems.join(", ")
                    ));
                    continue;
                }
                if seen_habits.contains(&id) {
                    builder.warn(&format!(
                        "duplicate habit id `{}` skipped; first occurrence kept",
                        error_preview(&id)
                    ));
                    continue;
                }
                seen_habits.insert(id.clone());
                let position = i64_of(plan.habits.len());
                plan.habits.push(HabitPlan {
                    id,
                    name: name.unwrap_or_default(),
                    created_date: created_date
                        .unwrap_or_else(|| parse_date_str("1970-01-01").unwrap()),
                    position,
                    archived: archived.unwrap_or(false),
                });
            }
        }

        if let Some(logs_obj) = json_obj(data, "habitLogs") {
            let mut seen_marks: HashSet<(String, String)> = HashSet::new();
            for date_key in sorted_keys(logs_obj) {
                let Some(local_day) = parse_date_str(&date_key) else {
                    builder.warn(&format!(
                        "habit log date `{}` skipped: invalid local date",
                        error_preview(&date_key)
                    ));
                    continue;
                };
                let Some(values) = obj_get(logs_obj, &date_key).and_then(Value::as_array) else {
                    builder.warn(&format!(
                        "habit log date `{}` skipped: value is not an array",
                        error_preview(&date_key)
                    ));
                    continue;
                };
                let values = values.clone();
                for value in &values {
                    let Some(habit_id) = value.as_str() else {
                        builder.warn(&format!(
                            "habit log `{}`: non-string habit entry skipped",
                            error_preview(&date_key)
                        ));
                        continue;
                    };
                    if !seen_habits.contains(habit_id) {
                        builder.warn(&format!(
                            "habit log `{}`: unknown habit `{}` skipped",
                            error_preview(&date_key),
                            error_preview(habit_id)
                        ));
                        continue;
                    }
                    if !seen_marks.insert((habit_id.to_owned(), date_key.clone())) {
                        builder.warn(&format!(
                            "duplicate habit-log entry for habit `{}` on `{}` skipped",
                            error_preview(habit_id),
                            error_preview(&date_key)
                        ));
                        continue;
                    }
                    plan.habit_logs.push(HabitLogPlan {
                        habit_id: habit_id.to_owned(),
                        date: local_day,
                    });
                }
            }
        }

        if let Some(task_values) = json_arr(data, "tasks") {
            for task_value in task_values {
                let Some(task_obj) = task_value.as_object() else {
                    builder.warn("global task skipped: not an object");
                    continue;
                };
                builder.warn_unknown(
                    task_obj,
                    &["id", "text", "tag", "done", "createdAt", "doneAt"],
                    "global task",
                );
                let Some(id) = json_str(task_obj, "id").filter(|id| valid_id(id)) else {
                    builder.warn("global task skipped: missing or invalid id");
                    continue;
                };
                let Some(text) = json_str(task_obj, "text").filter(|text| valid_nonblank(text))
                else {
                    builder.warn(&format!(
                        "global task `{}` skipped: missing or blank text",
                        error_preview(&id)
                    ));
                    continue;
                };
                let Some(created_at) = task_obj.get("createdAt").and_then(epoch_ms_instant) else {
                    builder.warn(&format!(
                        "global task `{}` skipped: missing or invalid createdAt timestamp",
                        error_preview(&id)
                    ));
                    continue;
                };
                let done = match json_bool(task_obj, "done") {
                    Some(done) => done,
                    None if !task_obj.contains_key("done") => false,
                    None => {
                        builder.warn(&format!(
                            "global task `{}` skipped: done is not a boolean",
                            error_preview(&id)
                        ));
                        continue;
                    }
                };
                let mut done_at = None;
                if let Some(raw_done_at) = task_obj.get("doneAt")
                    && !raw_done_at.is_null()
                {
                    let Some(parsed) = parse_iso(raw_done_at) else {
                        builder.warn(&format!(
                            "global task `{}` skipped: invalid doneAt timestamp",
                            error_preview(&id)
                        ));
                        continue;
                    };
                    if done {
                        done_at = Some(parsed);
                    }
                }
                if task_state.seen_ids.contains(&id) {
                    builder.warn(&format!(
                        "duplicate task id `{}` skipped; first occurrence kept",
                        error_preview(&id)
                    ));
                    continue;
                }
                let position = task_state.next_position(OwnerKind::Global, None);
                task_state.seen_ids.insert(id.clone());
                plan.tasks.push(TaskPlan {
                    id,
                    owner_kind: OwnerKind::Global,
                    owner_id: None,
                    text,
                    tag: json_str(task_obj, "tag").filter(|tag| !tag.is_empty()),
                    done,
                    created_at,
                    done_at,
                    position,
                });
            }
        }

        let mut seen_sessions: HashSet<String> = HashSet::new();
        if let Some(session_values) = json_arr(data, "sessions") {
            for session_value in session_values {
                let Some(session_obj) = session_value.as_object() else {
                    builder.warn("session skipped: not an object");
                    continue;
                };
                builder.warn_unknown(
                    session_obj,
                    &["id", "label", "seconds", "endedAt", "date"],
                    "session",
                );
                let Some(id) = json_str(session_obj, "id").filter(|id| valid_id(id)) else {
                    builder.warn("session skipped: missing or invalid id");
                    continue;
                };
                let Some(seconds) = json_i64(session_obj, "seconds").filter(|s| *s > 0) else {
                    builder.warn(&format!(
                        "session `{}` skipped: missing or non-positive seconds",
                        error_preview(&id)
                    ));
                    continue;
                };
                let Some(ended_at) = session_obj.get("endedAt").and_then(epoch_ms_instant) else {
                    builder.warn(&format!(
                        "session `{}` skipped: missing or invalid endedAt timestamp",
                        error_preview(&id)
                    ));
                    continue;
                };
                let Some(local_date) =
                    json_str(session_obj, "date").and_then(|text| parse_date_str(&text))
                else {
                    builder.warn(&format!(
                        "session `{}` skipped: missing or invalid local date",
                        error_preview(&id)
                    ));
                    continue;
                };
                if seen_sessions.contains(&id) {
                    builder.warn(&format!(
                        "duplicate session id `{}` skipped; first occurrence kept",
                        error_preview(&id)
                    ));
                    continue;
                }
                seen_sessions.insert(id.clone());
                let label = json_str(session_obj, "label").unwrap_or_default();
                // Legacy `mpv:` IDs map to typed video sessions keeping
                // the legacy ID as the (source, external_key) dedupe key.
                // All other legacy sessions are manual entries; the
                // legacy format cannot distinguish timer-focus records,
                // which the new timer will store as `focus` going forward.
                let (source, external_key) = if id.starts_with("mpv:") {
                    (SessionSource::Video, Some(id.clone()))
                } else {
                    (SessionSource::Manual, None)
                };
                let focus_area_id = if source == SessionSource::Manual {
                    area_by_lower
                        .get(&label.trim().to_ascii_lowercase())
                        .cloned()
                } else {
                    None
                };
                plan.sessions.push(SessionPlan {
                    id,
                    source,
                    label,
                    focus_area_id,
                    seconds,
                    ended_at,
                    local_date,
                    external_key,
                });
            }
        }
    }

    // -- State: progress, last playback, watch days, downloads ----------
    if let Some(state_obj) = &state {
        builder.warn_unknown(
            state_obj,
            &["version", "lessons", "last", "days", "window", "downloads"],
            "state.json",
        );
        if let Some(lessons_obj) = json_obj(state_obj, "lessons") {
            for lesson_id in sorted_keys(lessons_obj) {
                let Some(progress_obj) = lessons_obj.get(&lesson_id).and_then(Value::as_object)
                else {
                    builder.warn(&format!(
                        "progress for `{}` skipped: not an object",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                builder.warn_unknown(
                    progress_obj,
                    &["pos", "duration", "seq", "updatedAt", "seen", "seenAt"],
                    "lesson progress",
                );
                let Some(position_seconds) =
                    json_f64(progress_obj, "pos").filter(|pos| *pos >= 0.0)
                else {
                    builder.warn(&format!(
                        "progress for `{}` skipped: missing or invalid pos",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                let Some(duration_seconds) =
                    json_f64(progress_obj, "duration").filter(|dur| *dur >= 0.0)
                else {
                    builder.warn(&format!(
                        "progress for `{}` skipped: missing or invalid duration",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                let Some(sequence) = json_i64(progress_obj, "seq").filter(|seq| *seq >= 0) else {
                    builder.warn(&format!(
                        "progress for `{}` skipped: missing or invalid seq",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                let Some(updated_at) = progress_obj.get("updatedAt").and_then(parse_iso) else {
                    builder.warn(&format!(
                        "progress for `{}` skipped: missing or invalid updatedAt timestamp",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                let seen = match json_bool(progress_obj, "seen") {
                    Some(seen) => seen,
                    None if !progress_obj.contains_key("seen") => false,
                    None => {
                        builder.warn(&format!(
                            "progress for `{}` skipped: seen is not a boolean",
                            error_preview(&lesson_id)
                        ));
                        continue;
                    }
                };
                let raw_seen_at = progress_obj.get("seenAt");
                let seen_at = if seen {
                    let Some(parsed) = raw_seen_at.and_then(parse_iso) else {
                        builder.warn(&format!(
                            "progress for `{}` skipped: seen but missing or invalid seenAt",
                            error_preview(&lesson_id)
                        ));
                        continue;
                    };
                    Some(parsed)
                } else {
                    if matches!(raw_seen_at, Some(value) if !value.is_null()) {
                        if parse_iso(raw_seen_at.unwrap()).is_none() {
                            builder.warn(&format!(
                                "progress for `{}` skipped: invalid seenAt timestamp",
                                error_preview(&lesson_id)
                            ));
                            continue;
                        }
                        builder.warn(&format!(
                            "progress for `{}`: seenAt present on unseen progress; timestamp ignored",
                            error_preview(&lesson_id)
                        ));
                    }
                    None
                };
                if !valid_id(&lesson_id) {
                    builder.warn("progress skipped: invalid lesson id");
                    continue;
                }
                // Preserve progress for lessons absent from the scan by
                // retaining an unresolved lesson record (once per ID).
                if !plan.lessons.iter().any(|lesson| lesson.id == lesson_id) {
                    let course_id = course_id_for_lesson(&lesson_id);
                    let source_identity = lesson_source_identity(&lesson_id, &course_id);
                    if skipped_lesson_ids.contains(&lesson_id)
                        || !lesson_source_keys.insert((course_id.clone(), source_identity.clone()))
                    {
                        builder.warn(&format!(
                            "progress for `{}` skipped: lesson source identity collides with an earlier lesson in the same course",
                            error_preview(&lesson_id)
                        ));
                        continue;
                    }
                    let _ = ensure_course(
                        &mut plan,
                        &mut course_index,
                        &course_id,
                        None,
                        None,
                        None,
                        course_id.clone(),
                    );
                    if warned_unresolved_lessons.insert(lesson_id.clone()) {
                        builder.warn(&format!(
                            "unresolved lesson reference `{}` retained from playback state (absent from scan cache)",
                            error_preview(&lesson_id)
                        ));
                    }
                    plan.lessons.push(LessonPlan {
                        id: lesson_id.clone(),
                        course_id: course_id.clone(),
                        title: derived_lesson_title(&lesson_id),
                        source_identity,
                        hidden: false,
                        kind: infer_lesson_kind(&lesson_id),
                        availability: "unavailable".to_owned(),
                        group_name: String::new(),
                        source_url: None,
                        site: None,
                        external_id: None,
                        ordinal: 0,
                        creation_seq,
                        from_scan: false,
                    });
                    creation_seq += 1;
                }
                plan.progress.push(ProgressPlan {
                    lesson_id: lesson_id.clone(),
                    position_seconds,
                    duration_seconds,
                    sequence,
                    updated_at,
                    seen,
                    seen_at,
                });
            }
        }

        match state_obj.get("last") {
            None | Some(Value::Null) => {}
            Some(Value::Object(last_obj)) => {
                builder.warn_unknown(last_obj, &["lessonId", "at"], "last playback");
                let lesson_id = json_str(last_obj, "lessonId");
                let at = last_obj.get("at").and_then(parse_iso);
                match (lesson_id, at) {
                    (Some(lesson_id), Some(at))
                        if plan.lessons.iter().any(|lesson| lesson.id == lesson_id) =>
                    {
                        plan.last_playback = Some((lesson_id, at));
                    }
                    (Some(lesson_id), Some(_)) => {
                        builder.warn(&format!(
                            "last playback for `{}` skipped: unknown lesson",
                            error_preview(&lesson_id)
                        ));
                    }
                    _ => {
                        builder
                            .warn("last playback skipped: missing or invalid lesson/at timestamp");
                    }
                }
            }
            Some(_) => {
                builder.warn("last playback skipped: not an object");
            }
        }

        if let Some(days_obj) = json_obj(state_obj, "days") {
            for date_key in sorted_keys(days_obj) {
                let Some(local_day) = parse_date_str(&date_key) else {
                    builder.warn(&format!(
                        "course watch day `{}` skipped: invalid local date",
                        error_preview(&date_key)
                    ));
                    continue;
                };
                let Some(courses_for_day) = days_obj.get(&date_key).and_then(Value::as_object)
                else {
                    builder.warn(&format!(
                        "course watch day `{}` skipped: value is not an object",
                        error_preview(&date_key)
                    ));
                    continue;
                };
                for course_id in sorted_keys(courses_for_day) {
                    let raw_seconds = courses_for_day.get(&course_id);
                    let Some(seconds) = raw_seconds
                        .and_then(Value::as_i64)
                        .filter(|seconds| *seconds > 0)
                    else {
                        builder.warn(&format!(
                            "course watch day `{}` for `{}` skipped: missing or non-positive seconds",
                            error_preview(&date_key),
                            error_preview(&course_id)
                        ));
                        continue;
                    };
                    if !valid_id(&course_id) {
                        builder.warn(&format!(
                            "course watch day `{}` skipped: invalid course id",
                            error_preview(&date_key)
                        ));
                        continue;
                    }
                    let _ = ensure_course(
                        &mut plan,
                        &mut course_index,
                        &course_id,
                        None,
                        None,
                        None,
                        course_id.clone(),
                    );
                    plan.watch_days.push(WatchDayPlan {
                        date: local_day,
                        course_id,
                        seconds,
                    });
                }
            }
        }

        if let Some(window_obj) = json_obj(state_obj, "window")
            && !window_obj.is_empty()
        {
            builder.warn("legacy window state ignored (not imported as an app requirement)");
        }

        if let Some(downloads_obj) = json_obj(state_obj, "downloads") {
            plan.downloads_detected = downloads_obj.len() as u64;
            for lesson_id in sorted_keys(downloads_obj) {
                let Some(download_obj) = downloads_obj.get(&lesson_id).and_then(Value::as_object)
                else {
                    builder.warn(&format!(
                        "download for `{}` skipped: not an object",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                builder.warn_unknown(download_obj, &["path", "size", "at"], "download");
                let Some(path_text) =
                    json_str(download_obj, "path").filter(|path| valid_nonblank(path))
                else {
                    builder.warn(&format!(
                        "download for `{}` skipped: missing or invalid path",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                let Some(registered_at) = download_obj.get("at").and_then(parse_iso) else {
                    builder.warn(&format!(
                        "download for `{}` skipped: missing or invalid registration timestamp",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                let legacy_size = json_i64(download_obj, "size").filter(|size| *size >= 0);
                // Register only files that exist as regular files right
                // now; report missing ones and touch nothing on disk.
                // Canonicalization is required (no lexical fallback), and
                // the canonical target must be exactly the canonical
                // registered directory plus the registered file name: a
                // final-component symlink escaping that directory is
                // skipped, never followed out. Symlinked directories in
                // the registered path itself are fine (both sides are
                // canonicalized). Relative registrations resolve against
                // the (copied) source root.
                let registered = if Path::new(&path_text).is_absolute() {
                    PathBuf::from(&path_text)
                } else {
                    root.join(&path_text)
                };
                let Ok(canonical) = std::fs::canonicalize(&registered) else {
                    builder.warn(&format!(
                        "download for `{}` skipped: registered file is missing",
                        error_preview(&lesson_id)
                    ));
                    continue;
                };
                if !canonical.is_file() {
                    builder.warn(&format!(
                        "download for `{}` skipped: registered file is missing",
                        error_preview(&lesson_id)
                    ));
                    continue;
                }
                let contained = registered.file_name().is_some_and(|file_name| {
                    registered
                        .parent()
                        .and_then(|parent| std::fs::canonicalize(parent).ok())
                        .is_some_and(|parent| canonical == parent.join(file_name))
                });
                if !contained {
                    builder.warn(&format!(
                        "download for `{}` skipped: symbolic link escapes the registered location",
                        error_preview(&lesson_id)
                    ));
                    continue;
                }
                if !plan.lessons.iter().any(|lesson| lesson.id == lesson_id) {
                    builder.warn(&format!(
                        "download for `{}` skipped: unknown lesson",
                        error_preview(&lesson_id)
                    ));
                    continue;
                }
                let actual_size = std::fs::metadata(&canonical)
                    .map_or(0, |meta| i64::try_from(meta.len()).unwrap_or(0));
                let canonical_path = canonical.to_string_lossy().into_owned();
                let size_bytes = legacy_size.unwrap_or(actual_size);
                plan.downloads.push(DownloadPlan {
                    lesson_id: lesson_id.clone(),
                    canonical_path,
                    size_bytes,
                    registered_at,
                });
            }
        }
    }

    // -- Roadmaps (library) ----------------------------------------------
    if let Some(library_obj) = &library
        && let Some(roadmap_values) = json_arr(library_obj, "roadmaps")
    {
        let mut seen_roadmaps: HashSet<String> = HashSet::new();
        let mut seen_stages: HashSet<String> = HashSet::new();
        for roadmap_value in roadmap_values {
            let Some(roadmap_obj) = roadmap_value.as_object() else {
                builder.warn("roadmap skipped: not an object");
                continue;
            };
            builder.warn_unknown(
                roadmap_obj,
                &["id", "title", "readilyTag", "tasks", "links", "stages"],
                "roadmap",
            );
            let Some(roadmap_id) = json_str(roadmap_obj, "id").filter(|id| valid_id(id)) else {
                builder.warn("roadmap skipped: missing or invalid id");
                continue;
            };
            let Some(title) = json_str(roadmap_obj, "title").filter(|t| valid_nonblank(t)) else {
                builder.warn(&format!(
                    "roadmap `{}` skipped: missing or blank title",
                    error_preview(&roadmap_id)
                ));
                continue;
            };
            if seen_roadmaps.contains(&roadmap_id) {
                builder.warn(&format!(
                    "duplicate roadmap id `{}` skipped; first occurrence kept",
                    error_preview(&roadmap_id)
                ));
                continue;
            }
            seen_roadmaps.insert(roadmap_id.clone());
            let position = i64_of(plan.roadmaps.len());
            plan.roadmaps.push(RoadmapPlan {
                id: roadmap_id.clone(),
                title,
                readily_tag: json_str(roadmap_obj, "readilyTag").filter(|tag| valid_nonblank(tag)),
                position,
            });

            if let Some(task_values) = json_arr(roadmap_obj, "tasks") {
                for task_value in task_values {
                    parse_owned_task(
                        task_value,
                        OwnerKind::Roadmap,
                        Some(roadmap_id.clone()),
                        builder,
                        &mut task_state,
                        &mut plan.tasks,
                    );
                }
            }
            if let Some(link_values) = json_arr(roadmap_obj, "links") {
                for link_value in link_values {
                    parse_link(
                        link_value,
                        OwnerKind::Roadmap,
                        Some(roadmap_id.clone()),
                        builder,
                        &mut link_state,
                        &mut plan.links,
                    );
                }
            }

            if let Some(stage_values) = json_arr(roadmap_obj, "stages") {
                for stage_value in stage_values {
                    let Some(stage_obj) = stage_value.as_object() else {
                        builder.warn(&format!(
                            "stage in roadmap `{}` skipped: not an object",
                            error_preview(&roadmap_id)
                        ));
                        continue;
                    };
                    builder.warn_unknown(
                        stage_obj,
                        &["id", "title", "courseIds", "tasks", "links"],
                        "roadmap stage",
                    );
                    let Some(stage_id) = json_str(stage_obj, "id").filter(|id| valid_id(id)) else {
                        builder.warn(&format!(
                            "stage in roadmap `{}` skipped: missing or invalid id",
                            error_preview(&roadmap_id)
                        ));
                        continue;
                    };
                    let Some(stage_title) =
                        json_str(stage_obj, "title").filter(|t| valid_nonblank(t))
                    else {
                        builder.warn(&format!(
                            "stage `{}` skipped: missing or blank title",
                            error_preview(&stage_id)
                        ));
                        continue;
                    };
                    if seen_stages.contains(&stage_id) {
                        builder.warn(&format!(
                            "duplicate stage id `{}` skipped; first occurrence kept",
                            error_preview(&stage_id)
                        ));
                        continue;
                    }
                    seen_stages.insert(stage_id.clone());
                    plan.stages.push(StagePlan {
                        id: stage_id.clone(),
                        roadmap_id: roadmap_id.clone(),
                        title: stage_title,
                    });

                    if let Some(course_id_values) = json_arr(stage_obj, "courseIds") {
                        let mut seen_refs: HashSet<String> = HashSet::new();
                        for course_ref in course_id_values {
                            let Some(course_id) = course_ref.as_str() else {
                                builder.warn(&format!(
                                    "stage `{}`: non-string course reference ignored",
                                    error_preview(&stage_id)
                                ));
                                continue;
                            };
                            if !seen_refs.insert(course_id.to_owned()) {
                                builder.warn(&format!(
                                    "duplicate stage course reference `{}` in stage `{}` skipped",
                                    error_preview(course_id),
                                    error_preview(&stage_id)
                                ));
                                continue;
                            }
                            if !valid_id(course_id) {
                                builder.warn(&format!(
                                    "stage `{}`: invalid course reference ignored",
                                    error_preview(&stage_id)
                                ));
                                continue;
                            }
                            let resolved_index = course_index.get(course_id).copied();
                            let resolved = resolved_index.is_some();
                            let ref_title = if let Some(index) = resolved_index {
                                plan.courses[index].title.clone()
                            } else {
                                builder.warn(&format!(
                                    "unresolved course reference `{}` in stage `{}` retained as blocked",
                                    error_preview(course_id),
                                    error_preview(&stage_id)
                                ));
                                course_id.to_owned()
                            };
                            plan.course_refs.push(CourseRefPlan {
                                stage_id: stage_id.clone(),
                                course_id: course_id.to_owned(),
                                resolved,
                                title: ref_title,
                            });
                        }
                    }

                    if let Some(task_values) = json_arr(stage_obj, "tasks") {
                        for task_value in task_values {
                            parse_owned_task(
                                task_value,
                                OwnerKind::Stage,
                                Some(stage_id.clone()),
                                builder,
                                &mut task_state,
                                &mut plan.tasks,
                            );
                        }
                    }
                    if let Some(link_values) = json_arr(stage_obj, "links") {
                        for link_value in link_values {
                            parse_link(
                                link_value,
                                OwnerKind::Stage,
                                Some(stage_id.clone()),
                                builder,
                                &mut link_state,
                                &mut plan.links,
                            );
                        }
                    }
                }
            }
        }
    }

    // -- Finalize lesson ordinals ----------------------------------------
    // Library course `order` wins; unlisted lessons follow in scan order.
    let mut lessons_by_course: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, lesson) in plan.lessons.iter().enumerate() {
        lessons_by_course
            .entry(lesson.course_id.clone())
            .or_default()
            .push(index);
    }
    for (course_id, indices) in &lessons_by_course {
        let mut remaining: Vec<usize> = indices.clone();
        remaining.sort_by_key(|&index| plan.lessons[index].creation_seq);
        let mut ordinal = 0_i64;
        if let Some(order) = course_orders.get(course_id) {
            for ordered_id in order {
                if let Some(position) = remaining
                    .iter()
                    .position(|&index| &plan.lessons[index].id == ordered_id)
                {
                    let index = remaining.remove(position);
                    plan.lessons[index].ordinal = ordinal;
                    ordinal += 1;
                }
            }
        }
        for index in remaining {
            plan.lessons[index].ordinal = ordinal;
            ordinal += 1;
        }
    }

    // Course folder roots: scan already set root_id where known; derive
    // from the `root:` prefix for courses created by overrides/stubs.
    for course in &mut plan.courses {
        if course.root_id.is_none()
            && let Some((prefix, _)) = course.id.split_once(':')
            && root_ids.contains(prefix)
            && prefix != "web"
        {
            course.root_id = Some(prefix.to_owned());
        }
    }

    Ok((plan, notes_skipped, valid_source_count))
}

// ---- Database write --------------------------------------------------------

fn owner_ref(plan_kind: OwnerKind, owner_id: Option<&str>) -> Result<OwnerRef, StudyError> {
    Ok(match (plan_kind, owner_id) {
        (OwnerKind::Global, None) => OwnerRef::Global,
        (OwnerKind::Course, Some(id)) => OwnerRef::Course(CourseId::parse(id)?),
        (OwnerKind::Roadmap, Some(id)) => OwnerRef::Roadmap(RoadmapId::parse(id)?),
        (OwnerKind::Stage, Some(id)) => OwnerRef::Stage(RoadmapNodeId::parse(id)?),
        _ => {
            return Err(StudyError::invalid(
                "owner",
                "owner_kind/owner_id combination violates the schema rule",
            ));
        }
    })
}

// The whole import is one transaction by contract (docs/MIGRATION.md);
// splitting the insert sequence would obscure that atomicity boundary.
#[allow(clippy::too_many_lines)]
fn write_plan(conn: &mut Connection, plan: &Plan) -> Result<(), StudyError> {
    let tx = conn.transaction()?;
    {
        let db: &Connection = &tx;
        for root in &plan.roots {
            db.execute(
                "INSERT INTO library_roots (id, legacy_id, path, layout, position) \
                 VALUES (?1, ?2, ?3, 'folders', ?4)",
                rusqlite::params![root.id, root.id, root.path, root.position],
            )?;
        }
        let root_id_set: HashSet<&str> = plan.roots.iter().map(|root| root.id.as_str()).collect();
        for folder in &plan.folders {
            let root_id = folder
                .id
                .split_once(':')
                .map(|(prefix, _)| prefix)
                .filter(|prefix| root_id_set.contains(prefix));
            db.execute(
                "INSERT INTO library_folders (id, legacy_id, root_id, layout, position) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    folder.id,
                    folder.id,
                    root_id,
                    folder.layout,
                    folder.position
                ],
            )?;
        }
        for area in &plan.areas {
            db.execute(
                "INSERT INTO focus_areas (id, legacy_id, name, position) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![area.name, area.name, area.name, area.position],
            )?;
        }
        db.execute(
            "UPDATE timer_preferences SET focus_seconds = ?1, break_seconds = ?2 WHERE id = 1",
            rusqlite::params![plan.prefs.focus_seconds, plan.prefs.break_seconds],
        )?;
        let now = InstantUtc::now();
        for (key, value) in [
            ("timer.last_label", plan.prefs.last_label.clone()),
            (
                "course_watch.streak_minutes",
                plan.prefs.streak_minutes.to_string(),
            ),
            (
                "playback.seen_threshold",
                plan.prefs.seen_threshold.to_string(),
            ),
            (
                "playback.resume_rewind_seconds",
                plan.prefs.resume_rewind_seconds.to_string(),
            ),
        ] {
            db.execute(
                "INSERT INTO app_preferences (key, value, updated_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![key, value, now],
            )?;
        }

        for habit in &plan.habits {
            insert_habit(
                db,
                &NewHabit {
                    id: HabitId::parse(&habit.id)?,
                    legacy_id: Some(habit.id.clone()),
                    name: habit.name.clone(),
                    created_date: habit.created_date,
                    position: habit.position,
                    archived: habit.archived,
                },
            )?;
        }
        for log in &plan.habit_logs {
            log_habit_day(db, &HabitId::parse(&log.habit_id)?, log.date)?;
        }

        for course in &plan.courses {
            db.execute(
                "INSERT INTO courses \
                 (id, legacy_id, root_id, source_identity, title, topic, cover_path, readily_tag, position) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                rusqlite::params![
                    course.id,
                    course.id,
                    course.root_id,
                    course.source_identity,
                    course.title,
                    course.topic,
                    course.cover_path,
                    course.readily_tag,
                    course.position
                ],
            )?;
        }

        for lesson in &plan.lessons {
            db.execute(
                "INSERT INTO lessons \
                 (id, legacy_id, course_id, source_identity, title, ordinal, hidden, kind, availability, \
                  group_name, source_url, site, external_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                rusqlite::params![
                    lesson.id,
                    lesson.id,
                    lesson.course_id,
                    lesson.source_identity,
                    lesson.title,
                    lesson.ordinal,
                    i64::from(lesson.hidden),
                    lesson.kind.as_str(),
                    lesson.availability,
                    lesson.group_name,
                    lesson.source_url,
                    lesson.site,
                    lesson.external_id
                ],
            )?;
        }

        for bookmark in &plan.bookmarks {
            db.execute(
                "INSERT INTO bookmarks (id, legacy_id, lesson_id, at_seconds, text, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    bookmark.id,
                    bookmark.id,
                    bookmark.lesson_id,
                    bookmark.at_seconds,
                    bookmark.text,
                    bookmark.created_at
                ],
            )?;
        }

        for progress in &plan.progress {
            db.execute(
                "INSERT INTO lesson_progress \
                 (lesson_id, position_seconds, duration_seconds, sequence, updated_at, seen, seen_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    progress.lesson_id,
                    progress.position_seconds,
                    progress.duration_seconds,
                    progress.sequence,
                    progress.updated_at,
                    i64::from(progress.seen),
                    progress.seen_at
                ],
            )?;
        }

        if let Some((lesson_id, at)) = &plan.last_playback {
            db.execute(
                "INSERT INTO last_playback (lesson_id, selected_at) VALUES (?1, ?2)",
                rusqlite::params![lesson_id, at],
            )?;
        }

        for download in &plan.downloads {
            db.execute(
                "INSERT INTO downloads (lesson_id, canonical_path, size_bytes, registered_at, state) \
                 VALUES (?1, ?2, ?3, ?4, 'registered')",
                rusqlite::params![
                    download.lesson_id,
                    download.canonical_path,
                    download.size_bytes,
                    download.registered_at
                ],
            )?;
        }

        for day in &plan.watch_days {
            db.execute(
                "INSERT INTO course_watch_days (local_date, course_id, watched_seconds) \
                 VALUES (?1, ?2, ?3)",
                rusqlite::params![day.date, day.course_id, day.seconds],
            )?;
        }

        for doc in &plan.scan_docs {
            db.execute(
                "INSERT INTO scan_docs (course_id, relpath, name, size_bytes, ext) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    doc.course_id,
                    doc.relpath,
                    doc.name,
                    doc.size_bytes,
                    doc.ext
                ],
            )?;
        }

        for source in &plan.web_sources {
            db.execute(
                "INSERT INTO web_sources (course_id, position, kind, url, requires_auth, added_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    source.course_id,
                    source.position,
                    source.kind,
                    source.url,
                    i64::from(source.requires_auth),
                    source.added_at
                ],
            )?;
        }

        for probe in &plan.probes {
            db.execute(
                "INSERT INTO probe_cache (path, size_bytes, modified_ns, duration_seconds, probed_at, error) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    probe.path,
                    probe.size_bytes,
                    probe.modified_ns,
                    probe.duration_seconds,
                    probe.probed_at,
                    probe.error
                ],
            )?;
        }

        for roadmap in &plan.roadmaps {
            create_roadmap(
                db,
                &NewRoadmap {
                    id: RoadmapId::parse(&roadmap.id)?,
                    legacy_id: Some(roadmap.id.clone()),
                    title: roadmap.title.clone(),
                    readily_tag: roadmap.readily_tag.clone(),
                    position: roadmap.position,
                    view_preferences: None,
                },
            )?;
        }

        // Roadmap graph mapping (deterministic): each stage becomes a
        // stage node; consecutive stages chain prev -> next; inside a
        // stage the stage node points at the first course node and
        // course nodes chain in `courseIds` order. Unresolved course
        // references become course nodes with no referenced course
        // (blocked, never counted complete by graph consumers).
        let mut edge_pairs: Vec<(RoadmapNodeId, RoadmapNodeId)> = Vec::new();
        let mut edge_seen: HashSet<(String, String)> = HashSet::new();
        for roadmap in &plan.roadmaps {
            let roadmap_id = RoadmapId::parse(&roadmap.id)?;
            let roadmap_stages: Vec<&StagePlan> = plan
                .stages
                .iter()
                .filter(|stage| stage.roadmap_id == roadmap.id)
                .collect();
            let mut node_position: i64 = 0;
            let mut previous_stage: Option<RoadmapNodeId> = None;
            for stage in &roadmap_stages {
                let stage_node_id = RoadmapNodeId::parse(&stage.id)?;
                add_roadmap_node(
                    db,
                    &NewRoadmapNode {
                        id: stage_node_id.clone(),
                        legacy_id: Some(stage.id.clone()),
                        roadmap_id: roadmap_id.clone(),
                        kind: crate::domain::RoadmapNodeKind::Stage,
                        referenced_course_id: None,
                        title: stage.title.clone(),
                        layout_x: None,
                        layout_y: None,
                        position: node_position,
                    },
                )?;
                node_position += 1;
                let queue_edge =
                    |from: &RoadmapNodeId,
                     to: &RoadmapNodeId,
                     pairs: &mut Vec<(RoadmapNodeId, RoadmapNodeId)>,
                     seen: &mut HashSet<(String, String)>| {
                        let key = (from.as_str().to_owned(), to.as_str().to_owned());
                        if seen.insert(key) {
                            pairs.push((from.clone(), to.clone()));
                        }
                    };
                if let Some(previous) = &previous_stage {
                    queue_edge(previous, &stage_node_id, &mut edge_pairs, &mut edge_seen);
                }
                previous_stage = Some(stage_node_id.clone());

                let mut previous_course_node: Option<RoadmapNodeId> = None;
                for course_ref in plan
                    .course_refs
                    .iter()
                    .filter(|course_ref| course_ref.stage_id == stage.id)
                {
                    let course_node_id = RoadmapNodeId::new_uuid();
                    add_roadmap_node(
                        db,
                        &NewRoadmapNode {
                            id: course_node_id.clone(),
                            legacy_id: None,
                            roadmap_id: roadmap_id.clone(),
                            kind: crate::domain::RoadmapNodeKind::Course,
                            referenced_course_id: if course_ref.resolved {
                                Some(CourseId::parse(&course_ref.course_id)?)
                            } else {
                                None
                            },
                            title: course_ref.title.clone(),
                            layout_x: None,
                            layout_y: None,
                            position: node_position,
                        },
                    )?;
                    node_position += 1;
                    match &previous_course_node {
                        Some(previous_course) => {
                            queue_edge(
                                previous_course,
                                &course_node_id,
                                &mut edge_pairs,
                                &mut edge_seen,
                            );
                        }
                        None => {
                            queue_edge(
                                &stage_node_id,
                                &course_node_id,
                                &mut edge_pairs,
                                &mut edge_seen,
                            );
                        }
                    }
                    previous_course_node = Some(course_node_id);
                }
            }
        }

        // Insert edges inside this transaction after in-memory acyclicity
        // validation (the repository edge command owns its own
        // transaction, so the importer validates with the same pure rule
        // and inserts atomically here). Edge IDs are fresh UUIDs.
        let mut accepted_edges: Vec<(RoadmapNodeId, RoadmapNodeId)> = Vec::new();
        for roadmap in &plan.roadmaps {
            let roadmap_id = RoadmapId::parse(&roadmap.id)?;
            let roadmap_node_ids: HashSet<String> = {
                let mut stmt = db.prepare("SELECT id FROM roadmap_nodes WHERE roadmap_id = ?1")?;
                let ids = stmt
                    .query_map(rusqlite::params![roadmap_id], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                ids.into_iter().collect()
            };
            for (from, to) in &edge_pairs {
                if !roadmap_node_ids.contains(from.as_str())
                    || !roadmap_node_ids.contains(to.as_str())
                {
                    continue;
                }
                if crate::domain::would_create_cycle(
                    accepted_edges.iter().filter(|_| true).map(|(f, t)| (f, t)),
                    from,
                    to,
                ) {
                    return Err(StudyError::Cycle(format!(
                        "edge {} -> {} would create a cycle",
                        truncate_for_error(from.as_str(), 80),
                        truncate_for_error(to.as_str(), 80)
                    )));
                }
                accepted_edges.push((from.clone(), to.clone()));
                db.execute(
                    "INSERT INTO roadmap_edges (id, legacy_id, roadmap_id, from_node_id, to_node_id) \
                     VALUES (?1, NULL, ?2, ?3, ?4)",
                    rusqlite::params![
                        RoadmapEdgeId::new_uuid(),
                        roadmap_id,
                        from,
                        to
                    ],
                )?;
            }
        }

        for task in &plan.tasks {
            insert_task(
                db,
                &NewTask {
                    id: TaskId::parse(&task.id)?,
                    legacy_id: Some(task.id.clone()),
                    owner: owner_ref(task.owner_kind, task.owner_id.as_deref())?,
                    text: task.text.clone(),
                    tag: task.tag.clone(),
                    done: task.done,
                    created_at: task.created_at,
                    done_at: task.done_at,
                    position: task.position,
                },
            )?;
        }

        for link in &plan.links {
            insert_link(
                db,
                &NewLink {
                    id: LinkId::parse(&link.id)?,
                    legacy_id: Some(link.id.clone()),
                    owner: owner_ref(link.owner_kind, link.owner_id.as_deref())?,
                    kind: link.kind.clone(),
                    title: link.title.clone(),
                    url_or_text: link.url_or_text.clone(),
                    created_at: link.created_at,
                    position: link.position,
                    metadata: link.metadata.clone(),
                },
            )?;
        }

        for session in &plan.sessions {
            insert_focus_session(
                db,
                &NewFocusSession {
                    id: FocusSessionId::parse(&session.id)?,
                    legacy_id: Some(session.id.clone()),
                    source: session.source,
                    label: session.label.clone(),
                    focus_area_id: session
                        .focus_area_id
                        .as_deref()
                        .map(FocusAreaId::parse)
                        .transpose()?,
                    seconds: session.seconds,
                    ended_at: session.ended_at,
                    local_date: session.local_date,
                    external_key: session.external_key.clone(),
                },
            )?;
        }
    }
    let health = health_check(&tx)?;
    if !health.integrity_ok {
        return Err(StudyError::invalid(
            "database",
            "integrity check failed after import writes",
        ));
    }
    tx.commit()?;
    Ok(())
}

fn cleanup_staging(staging: &Path) {
    let _ = std::fs::remove_file(staging);
    for suffix in ["-wal", "-shm", "-journal"] {
        let sibling = PathBuf::from(format!("{}{suffix}", staging.display()));
        let _ = std::fs::remove_file(sibling);
    }
}

/// Raw absolute form of `path`: relative paths are anchored at the
/// current directory, but `.`/`..` components are deliberately NOT
/// folded lexically — folding `link/..` without resolving `link` first
/// names a different directory than the kernel does (for
/// `link -> a/b`, the kernel resolves `link/..` to `a`, not to
/// `link`'s parent). Folding happens only in [`resolved_for_compare`],
/// after the existing prefix has been canonicalized.
fn raw_absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    }
}

/// Canonical form for overlap comparisons, following kernel semantics:
///
/// 1. Find the longest *existing* prefix of the raw absolute path.
///    Existence and canonicalization of that prefix go through the
///    filesystem as spelled, so symlinks and `..` inside the prefix
///    resolve exactly as the kernel resolves them (`link/../x` where
///    `link -> a/b` canonicalizes via `a`).
/// 2. Reduce the remaining (non-existent) suffix against the canonical
///    prefix components: `.` is dropped, `..` pops one canonical
///    component, names are pushed. Suffix components do not exist as
///    spelled, so none of them can be a symlink *in place* — but a
///    mid-suffix `..` can climb back into the canonical prefix and
///    re-descend onto a path that does exist; after every such step an
///    existing result is re-canonicalized, keeping the reduction
///    kernel-correct in that case too.
///
/// Two paths that name the same file through different spellings or
/// symlinks compare equal here.
fn resolved_for_compare(path: &Path) -> PathBuf {
    use std::path::Component;

    let raw = raw_absolute_path(path);
    let mut segments: Vec<std::ffi::OsString> = Vec::new();
    for component in raw.components() {
        match component {
            Component::RootDir | Component::Prefix(_) => {}
            Component::CurDir => segments.push(std::ffi::OsString::from(".")),
            Component::ParentDir => segments.push(std::ffi::OsString::from("..")),
            Component::Normal(name) => segments.push(name.to_os_string()),
        }
    }

    // Longest existing raw segment-prefix, spelled exactly as given so
    // the kernel (via exists/canonicalize) resolves any symlinks and
    // `..` components it contains.
    let build = |count: usize| -> PathBuf {
        let mut out = PathBuf::from("/");
        for segment in &segments[..count] {
            out.push(segment);
        }
        out
    };
    let mut prefix_len = segments.len();
    while prefix_len > 0 && !build(prefix_len).exists() {
        prefix_len -= 1;
    }
    let mut resolved =
        std::fs::canonicalize(build(prefix_len)).unwrap_or_else(|_| build(prefix_len));

    // Reduce the non-existent suffix against the (symlink-free)
    // canonical prefix. Re-canonicalize whenever a step lands on an
    // existing path (possible after a mid-suffix `..` climbs back and
    // re-descends onto a symlink).
    for segment in &segments[prefix_len..] {
        if segment == ".." {
            resolved.pop();
        } else if segment != "." {
            resolved.push(segment);
        }
        if resolved.exists()
            && let Ok(canonical) = std::fs::canonicalize(&resolved)
        {
            resolved = canonical;
        }
    }
    resolved
}

fn path_within(child: &Path, parent: &Path) -> bool {
    child == parent || child.starts_with(parent)
}

/// Refuse any destination/report placement that could overwrite legacy
/// sources: inside the source root, exactly on a source file, or with
/// the report and destination naming the same file. Checked before any
/// parsing or writing, on canonicalized paths.
fn check_path_overlaps(
    root: &Path,
    dest: Option<&Path>,
    report: Option<&Path>,
) -> Result<(), String> {
    let resolved_root = resolved_for_compare(root);
    let source_files: Vec<PathBuf> = [
        CONFIG_FILE.relative,
        LIBRARY_FILE.relative,
        STATE_FILE.relative,
        SCAN_FILE.relative,
        DATA_FILE.relative,
    ]
    .iter()
    .map(|relative| resolved_for_compare(&resolved_root.join(relative)))
    .collect();
    let resolved_dest = dest.map(resolved_for_compare);
    let resolved_report = report.map(resolved_for_compare);
    if let Some(dest) = &resolved_dest
        && source_files.contains(dest)
    {
        return Err(
            "destination database path matches a legacy source file; refusing to overwrite it"
                .to_owned(),
        );
    }
    if let Some(report) = &resolved_report
        && source_files.contains(report)
    {
        return Err(
            "report path matches a legacy source file; refusing to overwrite it".to_owned(),
        );
    }
    if let (Some(dest), Some(report)) = (&resolved_dest, &resolved_report)
        && dest == report
    {
        return Err(
            "report path and destination database path are the same file; refusing".to_owned(),
        );
    }
    if let Some(dest) = &resolved_dest
        && path_within(dest, &resolved_root)
    {
        return Err(
            "destination database path is inside the legacy source root; refusing".to_owned(),
        );
    }
    if let Some(report) = &resolved_report
        && path_within(report, &resolved_root)
    {
        return Err("report path is inside the legacy source root; refusing".to_owned());
    }
    Ok(())
}

/// What the destination looked like when the run claimed it. Publication
/// re-validates this claim atomically (see [`publish_staging`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DestClaim {
    /// Nothing existed at the destination.
    Absent,
    /// A zero-byte regular file existed (safe to replace only if it is
    /// still that exact file at publish time).
    EmptyPlaceholder { dev: u64, ino: u64 },
}

fn file_identity(metadata: &std::fs::Metadata) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        (metadata.dev(), metadata.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        (0, 0)
    }
}

/// Claim check performed before staging: a missing destination is
/// `Absent`, a zero-byte regular file is an `EmptyPlaceholder`, and
/// anything else (non-empty file, directory, symlink) is refused with a
/// ready-made report message.
fn claim_destination(dest: &Path) -> Result<DestClaim, String> {
    match std::fs::symlink_metadata(dest) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                Err(
                    "destination database path is a symbolic link; refusing to overwrite it"
                        .to_owned(),
                )
            } else if metadata.is_dir() {
                Err("destination database path is a directory; refusing".to_owned())
            } else if metadata.len() > 0 {
                Err(
                    "destination database already exists and is not empty; refusing to overwrite"
                        .to_owned(),
                )
            } else {
                let (dev, ino) = file_identity(&metadata);
                Ok(DestClaim::EmptyPlaceholder { dev, ino })
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(DestClaim::Absent),
        Err(error) => Err(format!(
            "destination database path cannot be checked: {}",
            error_preview(&error.to_string())
        )),
    }
}

fn placeholder_unchanged(dest: &Path, dev: u64, ino: u64) -> bool {
    match std::fs::symlink_metadata(dest) {
        Ok(metadata) => {
            metadata.is_file() && metadata.len() == 0 && file_identity(&metadata) == (dev, ino)
        }
        Err(_) => false,
    }
}

/// Atomically publish the staged database with a no-replace hard link:
/// `link(2)` fails rather than overwriting if anything appeared (or was
/// replaced) at the destination while staging ran. An empty placeholder
/// is replaced only after re-validating it is still the exact zero-byte
/// file claimed before staging; it is moved aside first and restored on
/// failure. On success the staging name is unlinked (the destination
/// keeps the inode). This function never unlinks the destination path
/// unconditionally.
fn publish_staging(staging: &Path, dest: &Path, claim: DestClaim) -> Result<(), StudyError> {
    publish_staging_inner(staging, dest, claim, &|_, _| {})
}

/// Test seam around the placeholder rename window: `after_rename` runs
/// immediately after the placeholder has been moved aside (`dest` is
/// absent, the placeholder lives at `trash`) and before the identity
/// re-check and the no-replace link. Production passes a no-op (see
/// [`publish_staging`]); unit tests use it to deterministically recreate
/// the destination inside that window.
fn publish_staging_inner(
    staging: &Path,
    dest: &Path,
    claim: DestClaim,
    after_rename: &dyn Fn(&Path, &Path),
) -> Result<(), StudyError> {
    match claim {
        DestClaim::Absent => match std::fs::hard_link(staging, dest) {
            Ok(()) => {
                let _ = std::fs::remove_file(staging);
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(StudyError::Conflict(
                    "destination database appeared during import; refusing to overwrite it"
                        .to_owned(),
                ))
            }
            Err(error) => Err(StudyError::io_at(dest, error)),
        },
        DestClaim::EmptyPlaceholder { dev, ino } => {
            if !placeholder_unchanged(dest, dev, ino) {
                return Err(StudyError::Conflict(
                    "destination placeholder changed during import; refusing to overwrite it"
                        .to_owned(),
                ));
            }
            let parent = dest
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            let dest_name = dest.file_name().map_or_else(
                || "studia.sqlite3".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
            let trash = parent.join(format!(".{dest_name}.replaced-{}", uuid::Uuid::new_v4()));
            std::fs::rename(dest, &trash).map_err(|e| StudyError::io_at(dest, e))?;
            after_rename(dest, &trash);
            if !placeholder_unchanged(&trash, dev, ino) {
                // Swapped during the rename window: put the moved file
                // back if the destination is still absent, and refuse.
                // The trash name is unlinked ONLY after a successful
                // restore link; if restoring fails (something else now
                // owns the destination), the moved file stays at the
                // trash path and the error names it -- never silently
                // orphaned or destroyed.
                if std::fs::hard_link(&trash, dest).is_ok() {
                    let _ = std::fs::remove_file(&trash);
                    return Err(StudyError::Conflict(
                        "destination placeholder changed during import; refusing to overwrite it"
                            .to_owned(),
                    ));
                }
                return Err(StudyError::Conflict(format!(
                    "destination placeholder changed during import; refusing to overwrite it (moved file preserved at {})",
                    trash.display()
                )));
            }
            match std::fs::hard_link(staging, dest) {
                Ok(()) => {
                    let _ = std::fs::remove_file(staging);
                    let _ = std::fs::remove_file(&trash);
                    Ok(())
                }
                Err(error) => {
                    // Restore the placeholder if the destination is
                    // still absent; a racer's file at dest stays intact.
                    // Unlink the trash name only after the restore link
                    // succeeds; on failure the placeholder stays at the
                    // trash path and the error names it.
                    if std::fs::hard_link(&trash, dest).is_ok() {
                        let _ = std::fs::remove_file(&trash);
                        if error.kind() == std::io::ErrorKind::AlreadyExists {
                            Err(StudyError::Conflict(
                                "destination database appeared during import; refusing to overwrite it"
                                    .to_owned(),
                            ))
                        } else {
                            Err(StudyError::io_at(dest, error))
                        }
                    } else if error.kind() == std::io::ErrorKind::AlreadyExists {
                        Err(StudyError::Conflict(format!(
                            "destination database appeared during import; refusing to overwrite it (previous empty placeholder preserved at {})",
                            trash.display()
                        )))
                    } else {
                        Err(StudyError::Conflict(format!(
                            "publishing failed ({error}); previous empty placeholder preserved at {}",
                            trash.display()
                        )))
                    }
                }
            }
        }
    }
}

/// Write the report atomically (temp sibling + rename) so a failure
/// never leaves a truncated report at the requested path.
fn write_report_file(report: &ImportReport, report_path: &Path) -> Result<(), StudyError> {
    let parent = report_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    std::fs::create_dir_all(&parent).map_err(|e| StudyError::io_at(&parent, e))?;
    let text = report.to_json_string()?;
    let file_name = report_path.file_name().map_or_else(
        || "report".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let tmp = parent.join(format!(".{file_name}.report-{}.tmp", uuid::Uuid::new_v4()));
    if let Err(error) = std::fs::write(&tmp, text) {
        let _ = std::fs::remove_file(&tmp);
        return Err(StudyError::io_at(report_path, error));
    }
    if let Err(error) = std::fs::rename(&tmp, report_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(StudyError::io_at(report_path, error));
    }
    Ok(())
}

fn fatal_outcome(
    builder: &Builder,
    sources: &BTreeMap<String, String>,
    notes_skipped: u64,
    message: &str,
    options: &ImportOptions,
) -> ImportError {
    let shown = truncate_for_error(&redact_text(message), 300);
    let mut report = ImportReport {
        schema_version: crate::SCHEMA_VERSION,
        dry_run: options.dry_run,
        sources: sources.clone(),
        counts: BTreeMap::new(),
        warnings: builder.warnings.clone(),
        errors: vec![shown.clone()],
        notes_skipped,
        passwords_skipped: builder.passwords_skipped,
    };
    // Fatal parse failures import nothing: report the full zeroed count
    // shape so consumers never have to guess which keys are missing.
    for key in [
        "areas",
        "bookmarks",
        "cached_file_records",
        "course_links",
        "course_tasks",
        "course_watch_day_dates",
        "course_watch_days",
        "courses",
        "downloads_detected",
        "downloads_imported",
        "folders",
        "global_tasks",
        "habit_log_dates",
        "habit_log_marks",
        "habits",
        "last_playback",
        "lesson_overrides",
        "lessons",
        "links",
        "probe_cache",
        "progress_entries",
        "roadmap_links",
        "roadmap_tasks",
        "roadmaps",
        "roots",
        "scan_courses",
        "scan_docs",
        "scan_lessons",
        "scan_roots",
        "sessions",
        "stage_course_refs",
        "stage_links",
        "stage_tasks",
        "stages",
        "tasks",
        "timer_preferences",
        "unresolved_course_refs",
        "unresolved_lessons",
        "watch_day_dates",
        "watch_day_entries",
        "web_definitions",
        "web_sources",
    ] {
        report.counts.insert(key.to_owned(), 0);
    }
    report
        .counts
        .insert("notes_skipped".to_owned(), notes_skipped);
    report
        .counts
        .insert("passwords_skipped".to_owned(), builder.passwords_skipped);
    if let Some(report_path) = &options.report_path {
        let _ = write_report_file(&report, report_path);
    }
    ImportError {
        message: shown,
        report: Some(Box::new(report)),
    }
}

/// Run one legacy import. See the module docs for the safety contract.
///
/// # Errors
///
/// Returns [`ImportError`] (with a redacted report attached whenever one
/// was produced) when a durable source is malformed or not an object, a
/// real run finds no legacy sources at all, the destination database
/// exists and is non-empty, or staging/writing/publishing fails. The
/// destination is left without a new ready database in every failure
/// case and legacy sources are never modified.
// One linear run: discover -> plan -> (dry-run report | stage in one
// transaction -> publish). Splitting it would scatter the failure paths
// that must all leave no ready database behind.
#[allow(clippy::too_many_lines)]
pub fn import_legacy(options: &ImportOptions) -> Result<ImportReport, ImportError> {
    let mut builder = Builder::default();
    let mut sources: BTreeMap<String, String> = BTreeMap::new();
    let root = options.source_root.clone();

    // Path-overlap guard runs before any parsing or writing: neither
    // the destination database nor the report may name (or live under)
    // the legacy source root, and they may not name each other. The
    // default XDG destination is resolved here only for real runs.
    let dest_for_check = match &options.dest_db {
        Some(dest) => Some(dest.clone()),
        None if !options.dry_run => Some(
            crate::paths::XdgPaths::resolve()
                .map(|paths| paths.database_path())
                .map_err(ImportError::from)?,
        ),
        // Dry run with no explicit destination: still resolve the
        // default database path (best effort) so a report path naming
        // it is refused instead of overwriting a real database.
        None => crate::paths::XdgPaths::resolve()
            .ok()
            .map(|paths| paths.database_path()),
    };
    if let Err(message) = check_path_overlaps(
        &root,
        dest_for_check.as_deref(),
        options.report_path.as_deref(),
    ) {
        return Err(ImportError {
            message,
            report: None,
        });
    }

    let plan_result = build_plan(&root, &mut builder, &mut sources);
    let (plan, notes_skipped, valid_source_count) = match plan_result {
        Ok(tuple) => tuple,
        Err(Fatal(message)) => {
            // Sources discovered before the fatal parse: fill missing
            // entries so the report still names what was present.
            for label in [
                "config.json",
                "library.json",
                "state.json",
                "scan.json",
                "data.json",
            ] {
                sources.entry(label.to_owned()).or_insert_with(|| {
                    if root
                        .join(match label {
                            "config.json" => CONFIG_FILE.relative,
                            "library.json" => LIBRARY_FILE.relative,
                            "state.json" => STATE_FILE.relative,
                            "scan.json" => SCAN_FILE.relative,
                            _ => DATA_FILE.relative,
                        })
                        .is_file()
                    {
                        "found".to_owned()
                    } else {
                        "missing".to_owned()
                    }
                });
            }
            sources.entry("notes".to_owned()).or_insert_with(|| {
                if count_notes(&root) > 0 {
                    "present".to_owned()
                } else {
                    "absent".to_owned()
                }
            });
            return Err(fatal_outcome(
                &builder,
                &sources,
                count_notes(&root),
                &message,
                options,
            ));
        }
    };

    let counts = plan.counts(notes_skipped, builder.passwords_skipped);
    let mut report = ImportReport {
        schema_version: crate::SCHEMA_VERSION,
        dry_run: options.dry_run,
        sources: sources.clone(),
        counts,
        warnings: builder.warnings.clone(),
        errors: Vec::new(),
        notes_skipped,
        passwords_skipped: builder.passwords_skipped,
    };

    if options.dry_run {
        if let Some(report_path) = &options.report_path
            && let Err(error) = write_report_file(&report, report_path)
        {
            return Err(ImportError {
                message: truncate_for_error(&redact_text(&error.to_string()), 300),
                report: Some(Box::new(report)),
            });
        }
        return Ok(report);
    }

    // Real run: resolve destination, refuse non-empty destinations and
    // empty legacy roots before creating anything.
    let dest = match &options.dest_db {
        Some(dest) => dest.clone(),
        None => crate::paths::XdgPaths::resolve()
            .map(|paths| paths.database_path())
            .map_err(ImportError::from)?,
    };
    let claim = match claim_destination(&dest) {
        Ok(claim) => claim,
        Err(message) => {
            report.errors.push(message.clone());
            if let Some(report_path) = &options.report_path {
                let _ = write_report_file(&report, report_path);
            }
            return Err(ImportError {
                message,
                report: Some(Box::new(report)),
            });
        }
    };
    if valid_source_count == 0 {
        let message = "no legacy sources found; refusing to publish an empty database".to_owned();
        report.errors.push(message.clone());
        if let Some(report_path) = &options.report_path {
            let _ = write_report_file(&report, report_path);
        }
        return Err(ImportError {
            message,
            report: Some(Box::new(report)),
        });
    }

    // Stage next to the destination (same filesystem for atomic rename),
    // write everything in one transaction, then publish.
    let parent = dest
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let dest_name = dest.file_name().map_or_else(
        || "studia.sqlite3".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let staging = parent.join(format!(".{dest_name}.staging-{}", uuid::Uuid::new_v4()));

    let stage_result = (|| -> Result<(), StudyError> {
        std::fs::create_dir_all(&parent).map_err(|e| StudyError::io_at(&parent, e))?;
        let mut conn = Connection::open(&staging)?;
        configure_connection(&conn)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        run_migrations(&mut conn, MIGRATIONS, None)?;
        write_plan(&mut conn, &plan)?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
        Ok(())
    })();
    if let Err(error) = stage_result {
        cleanup_staging(&staging);
        let message = format!(
            "import failed and was rolled back: {}",
            truncate_for_error(&redact_text(&error.to_string()), 250)
        );
        report.errors.push(message.clone());
        if let Some(report_path) = &options.report_path {
            let _ = write_report_file(&report, report_path);
        }
        return Err(ImportError {
            message,
            report: Some(Box::new(report)),
        });
    }

    // The report is written BEFORE publishing: if it cannot be written
    // the import fails with the staging database discarded and no
    // database at the destination -- a successful return always means
    // a complete database was published and its report was written.
    if let Some(report_path) = &options.report_path
        && let Err(error) = write_report_file(&report, report_path)
    {
        cleanup_staging(&staging);
        let message = format!(
            "import failed before publishing (could not write report): {}",
            truncate_for_error(&redact_text(&error.to_string()), 250)
        );
        report.errors.push(message.clone());
        return Err(ImportError {
            message,
            report: Some(Box::new(report)),
        });
    }

    // Atomic no-replace publish (hard link): fails instead of
    // overwriting if the destination appeared or changed during
    // staging. The destination is never unlinked unconditionally.
    if let Err(error) = publish_staging(&staging, &dest, claim) {
        cleanup_staging(&staging);
        let message = format!(
            "import failed while publishing the database: {}",
            truncate_for_error(&redact_text(&error.to_string()), 250)
        );
        report.errors.push(message.clone());
        if let Some(report_path) = &options.report_path {
            // Best effort: rewrite the just-written report so it records
            // the publish failure instead of claiming success.
            let _ = write_report_file(&report, report_path);
        }
        return Err(ImportError {
            message,
            report: Some(Box::new(report)),
        });
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let sibling = PathBuf::from(format!("{}{suffix}", staging.display()));
        if std::fs::metadata(&sibling).is_ok_and(|meta| meta.len() == 0) {
            let _ = std::fs::remove_file(sibling);
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staging_file(dir: &Path) -> PathBuf {
        let staging = dir.join("staging.sqlite3");
        std::fs::write(&staging, b"staged-db").unwrap();
        staging
    }

    #[test]
    fn publish_to_absent_destination_links_and_unlinks_staging() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("studia.sqlite3");
        let staging = staging_file(dir.path());
        let claim = claim_destination(&dest).unwrap();
        assert_eq!(claim, DestClaim::Absent);
        publish_staging(&staging, &dest, claim).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"staged-db");
        assert!(
            !staging.exists(),
            "staging name must be unlinked after link"
        );
    }

    #[test]
    fn publish_refuses_when_destination_appears_during_staging() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("studia.sqlite3");
        let staging = staging_file(dir.path());
        // Claim recorded before staging; a racer creates dest meanwhile.
        let claim = claim_destination(&dest).unwrap();
        std::fs::write(&dest, b"racer").unwrap();
        let err = publish_staging(&staging, &dest, claim).unwrap_err();
        assert!(format!("{err}").contains("appeared during import"), "{err}");
        assert_eq!(
            std::fs::read(&dest).unwrap(),
            b"racer",
            "racer file must stay intact"
        );
        assert!(staging.exists(), "staging is left for caller cleanup");
    }

    #[test]
    fn publish_replaces_only_the_claimed_empty_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("studia.sqlite3");
        std::fs::write(&dest, b"").unwrap();
        let staging = staging_file(dir.path());
        let claim = claim_destination(&dest).unwrap();
        assert!(matches!(claim, DestClaim::EmptyPlaceholder { .. }));
        publish_staging(&staging, &dest, claim).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"staged-db");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec!["studia.sqlite3"], "{leftovers:?}");
    }

    #[test]
    fn publish_refuses_a_replaced_placeholder_and_keeps_it_intact() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("studia.sqlite3");
        std::fs::write(&dest, b"").unwrap();
        let staging = staging_file(dir.path());
        let claim = claim_destination(&dest).unwrap();
        // Placeholder replaced (new file, new content) during staging.
        std::fs::remove_file(&dest).unwrap();
        std::fs::write(&dest, b"racer").unwrap();
        let err = publish_staging(&staging, &dest, claim).unwrap_err();
        assert!(format!("{err}").contains("changed during import"), "{err}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"racer");
    }

    #[test]
    fn overlap_guard_catches_symlinked_and_lexical_spellings() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        std::fs::create_dir_all(source.join("config/study")).unwrap();
        std::fs::write(source.join("config/study/config.json"), b"{}").unwrap();
        let link = dir.path().join("source-link");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        // Destination named through a symlinked parent directory.
        let dest = link.join("config/study/config.json");
        let message = check_path_overlaps(&source, Some(&dest), None).unwrap_err();
        assert!(
            message.contains("matches a legacy source file"),
            "{message}"
        );
        // Lexical `..` spelling that stays inside after folding.
        let dest2 = source.join("config/../config/study/config.json");
        let message = check_path_overlaps(&source, Some(&dest2), None).unwrap_err();
        assert!(
            message.contains("matches a legacy source file"),
            "{message}"
        );
        // Report inside the root (even via symlink) is refused.
        let report = link.join("report.json");
        let message = check_path_overlaps(&source, None, Some(&report)).unwrap_err();
        assert!(
            message.contains("inside the legacy source root"),
            "{message}"
        );
    }

    #[test]
    fn resolved_compare_uses_kernel_semantics_for_link_dotdot() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        let sub = elsewhere.join("sub");
        let source = elsewhere.join("source");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&source).unwrap();
        let db = source.join("db.sqlite3");
        std::fs::write(&db, b"").unwrap();
        // link -> elsewhere/sub, so kernel-wise link/.. == elsewhere.
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&sub, &link).unwrap();
        let expected = std::fs::canonicalize(&db).unwrap();
        // `..` must climb from the symlink TARGET (elsewhere), not from
        // link's parent (dir). Lexical folding would give dir/source/...
        let spelled = link.join("../source/db.sqlite3");
        assert_eq!(resolved_for_compare(&spelled), expected);
        // A mid-suffix `..` climbing back and re-descending resolves too.
        let spelled2 = link.join("../link/../source/db.sqlite3");
        assert_eq!(resolved_for_compare(&spelled2), expected);
        // And a plain `..` inside the real tree still folds normally.
        let spelled3 = source.join("../source/db.sqlite3");
        assert_eq!(resolved_for_compare(&spelled3), expected);
    }

    fn placeholder_setup(dir: &Path) -> (PathBuf, PathBuf, DestClaim) {
        let dest = dir.join("studia.sqlite3");
        std::fs::write(&dest, b"").unwrap();
        let staging = staging_file(dir);
        let claim = claim_destination(&dest).unwrap();
        (dest, staging, claim)
    }

    #[test]
    fn publish_hook_dest_recreated_in_rename_window_keeps_both_files() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let (dest, staging, claim) = placeholder_setup(dir.path());
        let trash_seen: RefCell<Option<PathBuf>> = RefCell::new(None);
        let err = publish_staging_inner(&staging, &dest, claim, &|dest, trash| {
            *trash_seen.borrow_mut() = Some(trash.to_path_buf());
            // Racer recreates dest inside the rename window.
            std::fs::write(dest, b"racer").unwrap();
        })
        .unwrap_err();
        let trash = trash_seen.borrow().clone().expect("hook ran");
        assert_eq!(std::fs::read(&dest).unwrap(), b"racer", "racer dest intact");
        assert!(trash.exists(), "placeholder trash must be left in place");
        assert_eq!(
            std::fs::metadata(&trash).unwrap().len(),
            0,
            "trash is the original empty placeholder"
        );
        assert!(
            format!("{err}").contains(&trash.display().to_string()),
            "error must name the preserved trash path: {err}"
        );
        assert!(staging.exists(), "staging left for caller cleanup");
    }

    #[test]
    fn publish_hook_swapped_trash_restore_failure_names_trash() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let (dest, staging, claim) = placeholder_setup(dir.path());
        let trash_seen: RefCell<Option<PathBuf>> = RefCell::new(None);
        let err = publish_staging_inner(&staging, &dest, claim, &|dest, trash| {
            *trash_seen.borrow_mut() = Some(trash.to_path_buf());
            // Swap the moved file inside the window AND recreate dest,
            // so the restore link must fail.
            std::fs::remove_file(trash).unwrap();
            std::fs::write(trash, b"swapped-content").unwrap();
            std::fs::write(dest, b"racer").unwrap();
        })
        .unwrap_err();
        let trash = trash_seen.borrow().clone().expect("hook ran");
        assert_eq!(std::fs::read(&dest).unwrap(), b"racer", "racer dest intact");
        assert!(trash.exists(), "moved file must not be destroyed");
        assert_eq!(std::fs::read(&trash).unwrap(), b"swapped-content");
        assert!(
            format!("{err}").contains("preserved at"),
            "error must say the moved file is preserved: {err}"
        );
        assert!(
            format!("{err}").contains(&trash.display().to_string()),
            "error must name the trash path: {err}"
        );
        assert!(staging.exists(), "staging left for caller cleanup");
    }

    #[test]
    fn publish_hook_swapped_trash_restored_when_dest_still_free() {
        use std::cell::RefCell;
        let dir = tempfile::tempdir().unwrap();
        let (dest, staging, claim) = placeholder_setup(dir.path());
        let trash_seen: RefCell<Option<PathBuf>> = RefCell::new(None);
        let err = publish_staging_inner(&staging, &dest, claim, &|_dest, trash| {
            *trash_seen.borrow_mut() = Some(trash.to_path_buf());
            std::fs::remove_file(trash).unwrap();
            std::fs::write(trash, b"swapped-content").unwrap();
            // dest deliberately left absent: restore must succeed.
        })
        .unwrap_err();
        let trash = trash_seen.borrow().clone().expect("hook ran");
        assert!(format!("{err}").contains("changed during import"), "{err}");
        assert!(
            !format!("{err}").contains("preserved at"),
            "successful restore needs no preservation note: {err}"
        );
        assert_eq!(
            std::fs::read(&dest).unwrap(),
            b"swapped-content",
            "moved file restored to the destination name"
        );
        assert!(!trash.exists(), "trash unlinked only after restore link");
        assert!(staging.exists(), "staging left for caller cleanup");
    }
}
