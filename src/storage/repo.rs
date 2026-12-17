//! Repository commands for the durable schema.
//!
//! These functions run on the storage worker's connection. Read/write
//! helpers take `&Connection`; [`add_roadmap_edge`] takes `&mut Connection`
//! because it must validate acyclicity and insert inside one transaction.
//! Constraint failures are mapped to typed [`StudyError`] variants:
//! uniqueness to [`StudyError::Conflict`], foreign keys to
//! [`StudyError::ForeignKeyViolation`],CHECK failures to
//! [`StudyError::InvalidInput`].
//!
//! This slice provides the commands needed to prove the schema invariants
//! (habits, typed sessions, roadmap DAG). Per-feature CRUD lands with the
//! feature phases that own it, per `docs/plans/02-core-and-import.md`.

use std::str::FromStr as _;

use rusqlite::{Connection, OptionalExtension, params};

use crate::domain::{OwnerKind, RoadmapNodeKind, SessionSource, would_create_cycle};
use crate::error::StudyError;
use crate::ids::{
    CourseId, FocusAreaId, FocusSessionId, HabitId, LinkId, RoadmapEdgeId, RoadmapId,
    RoadmapNodeId, TaskId,
};
use crate::time::{InstantUtc, LocalDate};

// SQLite extended result codes for constraint failures
// (SQLITE_CONSTRAINT = 19, shifted by the specific constraint kind).
const SQLITE_CONSTRAINT_CHECK: i32 = 275;
const SQLITE_CONSTRAINT_FOREIGNKEY: i32 = 787;
const SQLITE_CONSTRAINT_NOTNULL: i32 = 1299;
const SQLITE_CONSTRAINT_PRIMARYKEY: i32 = 1555;
const SQLITE_CONSTRAINT_UNIQUE: i32 = 2067;

fn map_db_error(error: rusqlite::Error) -> StudyError {
    if let rusqlite::Error::SqliteFailure(ffi_error, _) = &error {
        return match ffi_error.extended_code {
            SQLITE_CONSTRAINT_UNIQUE | SQLITE_CONSTRAINT_PRIMARYKEY => {
                StudyError::Conflict("a record with this identifier already exists".to_owned())
            }
            SQLITE_CONSTRAINT_FOREIGNKEY => {
                StudyError::ForeignKeyViolation("a referenced record does not exist".to_owned())
            }
            SQLITE_CONSTRAINT_CHECK | SQLITE_CONSTRAINT_NOTNULL => {
                StudyError::invalid("value", "value violates a schema constraint")
            }
            _ => StudyError::Database(error),
        };
    }
    StudyError::Database(error)
}

fn require_non_blank(field: &'static str, value: &str) -> Result<(), StudyError> {
    if value.trim().is_empty() {
        return Err(StudyError::invalid(field, "must not be blank"));
    }
    Ok(())
}

/// A habit row as stored, with typed identifiers and dates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HabitRecord {
    /// Habit identifier.
    pub id: HabitId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Display name.
    pub name: String,
    /// Local date the habit was created.
    pub created_date: LocalDate,
    /// Ordering position.
    pub position: i64,
    /// Whether the habit is archived.
    pub archived: bool,
}

/// Data needed to create a habit.
#[derive(Clone, Debug)]
pub struct NewHabit {
    /// Habit identifier (legacy text or fresh UUID).
    pub id: HabitId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Display name.
    pub name: String,
    /// Local date the habit was created.
    pub created_date: LocalDate,
    /// Ordering position.
    pub position: i64,
    /// Whether the habit starts archived.
    pub archived: bool,
}

/// Insert a habit.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for a blank name;
/// [`StudyError::Conflict`] on duplicate id/legacy id.
pub fn insert_habit(conn: &Connection, habit: &NewHabit) -> Result<(), StudyError> {
    require_non_blank("name", &habit.name)?;
    conn.execute(
        "INSERT INTO habits (id, legacy_id, name, created_date, position, archived) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            habit.id,
            habit.legacy_id,
            habit.name,
            habit.created_date,
            habit.position,
            i64::from(habit.archived)
        ],
    )
    .map_err(map_db_error)?;
    Ok(())
}

fn habit_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HabitRecord> {
    Ok(HabitRecord {
        id: row.get(0)?,
        legacy_id: row.get(1)?,
        name: row.get(2)?,
        created_date: row.get(3)?,
        position: row.get(4)?,
        archived: row.get::<_, i64>(5)? != 0,
    })
}

/// All habits in position order.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn list_habits(conn: &Connection) -> Result<Vec<HabitRecord>, StudyError> {
    let mut stmt = conn.prepare(
        "SELECT id, legacy_id, name, created_date, position, archived \
         FROM habits ORDER BY position, name",
    )?;
    let habits = stmt
        .query_map([], habit_from_row)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(habits)
}

/// One habit by identifier, if it exists.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn get_habit(conn: &Connection, habit_id: &HabitId) -> Result<Option<HabitRecord>, StudyError> {
    conn.query_row(
        "SELECT id, legacy_id, name, created_date, position, archived \
         FROM habits WHERE id = ?1",
        params![habit_id],
        habit_from_row,
    )
    .optional()
    .map_err(map_db_error)
}

/// Number of stored habits (including imported and archived rows).
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn count_habits(conn: &Connection) -> Result<i64, StudyError> {
    conn.query_row("SELECT COUNT(*) FROM habits", [], |row| row.get(0))
        .map_err(map_db_error)
}

/// Position for appending a new habit after all existing habits.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn next_habit_position(conn: &Connection) -> Result<i64, StudyError> {
    conn.query_row(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM habits",
        [],
        |row| row.get(0),
    )
    .map_err(map_db_error)
}

/// Rename a habit.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for a blank name;
/// [`StudyError::NotFound`] when the habit does not exist;
/// [`StudyError::Database`] on failure.
pub fn rename_habit(conn: &Connection, habit_id: &HabitId, name: &str) -> Result<(), StudyError> {
    require_non_blank("name", name)?;
    let updated = conn
        .execute(
            "UPDATE habits SET name = ?1 WHERE id = ?2",
            params![name, habit_id],
        )
        .map_err(map_db_error)?;
    if updated == 0 {
        return Err(StudyError::not_found("habit", habit_id.as_str()));
    }
    Ok(())
}

/// Delete a habit. Its `habit_logs` rows are removed by the schema's
/// `ON DELETE CASCADE`.
///
/// # Errors
///
/// [`StudyError::NotFound`] when the habit does not exist;
/// [`StudyError::Database`] on failure.
pub fn delete_habit(conn: &Connection, habit_id: &HabitId) -> Result<(), StudyError> {
    let deleted = conn
        .execute("DELETE FROM habits WHERE id = ?1", params![habit_id])
        .map_err(map_db_error)?;
    if deleted == 0 {
        return Err(StudyError::not_found("habit", habit_id.as_str()));
    }
    Ok(())
}

/// A stored habit completion mark.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HabitLogRecord {
    /// Completed habit.
    pub habit_id: HabitId,
    /// Local calendar date on which the habit was completed.
    pub local_date: LocalDate,
}

/// Whether a habit was logged complete on `date`.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn habit_log_exists(
    conn: &Connection,
    habit_id: &HabitId,
    date: LocalDate,
) -> Result<bool, StudyError> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM habit_logs WHERE habit_id = ?1 AND local_date = ?2",
            params![habit_id, date],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_db_error)?;
    Ok(found.is_some())
}

/// Toggle a habit completion on `date`, returning whether it is now done.
///
/// The read-then-write is safe when called inside a transaction (the
/// service wraps every command in one) or on the storage worker's single
/// connection.
///
/// # Errors
///
/// [`StudyError::ForeignKeyViolation`] when the habit does not exist.
pub fn toggle_habit_log(
    conn: &Connection,
    habit_id: &HabitId,
    date: LocalDate,
) -> Result<bool, StudyError> {
    if habit_log_exists(conn, habit_id, date)? {
        unlog_habit_day(conn, habit_id, date)?;
        Ok(false)
    } else {
        log_habit_day(conn, habit_id, date)?;
        Ok(true)
    }
}

/// Habit IDs completed on `date`, in deterministic order.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn list_habit_logs_on(conn: &Connection, date: LocalDate) -> Result<Vec<HabitId>, StudyError> {
    let mut stmt =
        conn.prepare("SELECT habit_id FROM habit_logs WHERE local_date = ?1 ORDER BY habit_id")?;
    let ids = stmt
        .query_map(params![date], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(ids)
}

/// Habit completion marks in the inclusive local-date range
/// `[start, end]`, ordered by date then habit.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn list_habit_logs_between(
    conn: &Connection,
    start: LocalDate,
    end: LocalDate,
) -> Result<Vec<HabitLogRecord>, StudyError> {
    let mut stmt = conn.prepare(
        "SELECT habit_id, local_date FROM habit_logs \
         WHERE local_date >= ?1 AND local_date <= ?2 \
         ORDER BY local_date, habit_id",
    )?;
    let logs = stmt
        .query_map(params![start, end], |row| {
            Ok(HabitLogRecord {
                habit_id: row.get(0)?,
                local_date: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(logs)
}

/// Mark a habit complete on a local date. Unique per habit/date.
///
/// # Errors
///
/// [`StudyError::Conflict`] when already logged that day;
/// [`StudyError::ForeignKeyViolation`] when the habit does not exist.
pub fn log_habit_day(
    conn: &Connection,
    habit_id: &HabitId,
    date: LocalDate,
) -> Result<(), StudyError> {
    conn.execute(
        "INSERT INTO habit_logs (habit_id, local_date) VALUES (?1, ?2)",
        params![habit_id, date],
    )
    .map_err(map_db_error)?;
    Ok(())
}

/// Remove a habit completion for a local date (no-op if absent).
///
/// # Errors
///
/// [`StudyError::Database`] on failure.
pub fn unlog_habit_day(
    conn: &Connection,
    habit_id: &HabitId,
    date: LocalDate,
) -> Result<(), StudyError> {
    conn.execute(
        "DELETE FROM habit_logs WHERE habit_id = ?1 AND local_date = ?2",
        params![habit_id, date],
    )
    .map_err(map_db_error)?;
    Ok(())
}

/// Data needed to insert one typed time record.
#[derive(Clone, Debug)]
pub struct NewFocusSession {
    /// Session identifier. Imported legacy session IDs (including `mpv:`
    /// IDs) are preserved here.
    pub id: FocusSessionId,
    /// Preserved legacy identifier, when imported separately from `id`.
    pub legacy_id: Option<String>,
    /// Manual, focus-timer, or video watch time.
    pub source: SessionSource,
    /// Display label (area name or course title snapshot).
    pub label: String,
    /// Owning focus area, for focus sessions.
    pub focus_area_id: Option<FocusAreaId>,
    /// Duration in seconds. Must be positive.
    pub seconds: i64,
    /// When the session ended (UTC instant).
    pub ended_at: InstantUtc,
    /// Local study day the session belongs to.
    pub local_date: LocalDate,
    /// External deduplication key, e.g. the legacy `mpv:` session ID for
    /// video records. Unique per source when present.
    pub external_key: Option<String>,
}

/// Insert one session record.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] when `seconds <= 0`;
/// [`StudyError::Conflict`] on duplicate id, legacy id, or
/// `(source, external_key)`;
/// [`StudyError::ForeignKeyViolation`] for an unknown focus area.
pub fn insert_focus_session(
    conn: &Connection,
    session: &NewFocusSession,
) -> Result<(), StudyError> {
    if session.seconds <= 0 {
        return Err(StudyError::invalid(
            "seconds",
            "session seconds must be positive",
        ));
    }
    conn.execute(
        "INSERT INTO focus_sessions \
         (id, legacy_id, source, label, focus_area_id, seconds, ended_at, local_date, external_key) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            session.id,
            session.legacy_id,
            session.source.as_str(),
            session.label,
            session.focus_area_id,
            session.seconds,
            session.ended_at,
            session.local_date,
            session.external_key
        ],
    )
    .map_err(map_db_error)?;
    Ok(())
}

/// Data needed to create a roadmap.
#[derive(Clone, Debug)]
pub struct NewRoadmap {
    /// Roadmap identifier.
    pub id: RoadmapId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Display title.
    pub title: String,
    /// Optional Readily tag.
    pub readily_tag: Option<String>,
    /// Ordering position.
    pub position: i64,
    /// Presentation preferences (never affects progress).
    pub view_preferences: Option<String>,
}

/// Create a roadmap.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for a blank title;
/// [`StudyError::Conflict`] on duplicate id/legacy id.
pub fn create_roadmap(conn: &Connection, roadmap: &NewRoadmap) -> Result<(), StudyError> {
    require_non_blank("title", &roadmap.title)?;
    conn.execute(
        "INSERT INTO roadmaps (id, legacy_id, title, readily_tag, position, view_preferences) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            roadmap.id,
            roadmap.legacy_id,
            roadmap.title,
            roadmap.readily_tag,
            roadmap.position,
            roadmap.view_preferences
        ],
    )
    .map_err(map_db_error)?;
    Ok(())
}

/// Data needed to add a node to a roadmap.
#[derive(Clone, Debug)]
pub struct NewRoadmapNode {
    /// Node identifier.
    pub id: RoadmapNodeId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Owning roadmap.
    pub roadmap_id: RoadmapId,
    /// Stage, course, or milestone.
    pub kind: RoadmapNodeKind,
    /// Referenced course for course nodes. Nullable so missing content is
    /// represented as blocked/unresolved, never counted complete.
    pub referenced_course_id: Option<CourseId>,
    /// Display title.
    pub title: String,
    /// Canvas layout coordinates (presentation only).
    pub layout_x: Option<f64>,
    /// Canvas layout coordinates (presentation only).
    pub layout_y: Option<f64>,
    /// Outline ordering position.
    pub position: i64,
}

/// Add a node to a roadmap.
///
/// # Errors
///
/// [`StudyError::Conflict`] on duplicate id/legacy id;
/// [`StudyError::ForeignKeyViolation`] when the roadmap or referenced
/// course does not exist.
pub fn add_roadmap_node(conn: &Connection, node: &NewRoadmapNode) -> Result<(), StudyError> {
    conn.execute(
        "INSERT INTO roadmap_nodes \
         (id, legacy_id, roadmap_id, kind, referenced_course_id, title, layout_x, layout_y, position) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            node.id,
            node.legacy_id,
            node.roadmap_id,
            node.kind.as_str(),
            node.referenced_course_id,
            node.title,
            node.layout_x,
            node.layout_y,
            node.position
        ],
    )
    .map_err(map_db_error)?;
    Ok(())
}

/// Data needed to add a prerequisite edge (`from` before `to`).
#[derive(Clone, Debug)]
pub struct NewRoadmapEdge {
    /// Opaque edge identifier. New edges use [`RoadmapEdgeId::new_uuid`].
    pub id: RoadmapEdgeId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Owning roadmap. Both nodes must belong to it.
    pub roadmap_id: RoadmapId,
    /// Prerequisite node.
    pub from_node_id: RoadmapNodeId,
    /// Dependent node.
    pub to_node_id: RoadmapNodeId,
}

/// A stored roadmap edge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoadmapEdgeRecord {
    /// Edge identifier.
    pub id: RoadmapEdgeId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Owning roadmap.
    pub roadmap_id: RoadmapId,
    /// Prerequisite node.
    pub from_node_id: RoadmapNodeId,
    /// Dependent node.
    pub to_node_id: RoadmapNodeId,
}

fn node_roadmap(
    conn: &Connection,
    node_id: &RoadmapNodeId,
) -> Result<Option<RoadmapId>, StudyError> {
    let found: Option<RoadmapId> = conn
        .query_row(
            "SELECT roadmap_id FROM roadmap_nodes WHERE id = ?1",
            params![node_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_db_error)?;
    Ok(found)
}

/// Add a prerequisite edge, enforcing acyclicity atomically.
///
/// Validation and insertion happen in one transaction: the roadmap and
/// both nodes must exist, both nodes must belong to the roadmap (the
/// schema's composite foreign keys backstop this), the edge must not
/// already exist, and it must not close a cycle. On any failure nothing
/// is written.
///
/// # Errors
///
/// [`StudyError::NotFound`] for an unknown roadmap or node;
/// [`StudyError::InvalidInput`] when a node belongs to another roadmap;
/// [`StudyError::Conflict`] for a duplicate edge;
/// [`StudyError::Cycle`] when the edge would create a cycle.
pub fn add_roadmap_edge(conn: &mut Connection, edge: &NewRoadmapEdge) -> Result<(), StudyError> {
    let tx = conn.transaction().map_err(map_db_error)?;

    let roadmap_exists: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM roadmaps WHERE id = ?1",
            params![edge.roadmap_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_db_error)?;
    if roadmap_exists.is_none() {
        return Err(StudyError::not_found("roadmap", edge.roadmap_id.as_str()));
    }
    for node_id in [&edge.from_node_id, &edge.to_node_id] {
        match node_roadmap(&tx, node_id)? {
            None => return Err(StudyError::not_found("roadmap node", node_id.as_str())),
            Some(owner) if owner != edge.roadmap_id => {
                return Err(StudyError::invalid(
                    "roadmap_id",
                    format!(
                        "node {} belongs to roadmap {}, not {}",
                        node_id.as_str(),
                        owner.as_str(),
                        edge.roadmap_id.as_str()
                    ),
                ));
            }
            Some(_) => {}
        }
    }

    let existing = list_roadmap_edges(&tx, &edge.roadmap_id)?;
    if existing
        .iter()
        .any(|e| e.from_node_id == edge.from_node_id && e.to_node_id == edge.to_node_id)
    {
        return Err(StudyError::Conflict(format!(
            "roadmap edge {} -> {} already exists",
            edge.from_node_id.as_str(),
            edge.to_node_id.as_str()
        )));
    }
    if would_create_cycle(
        existing.iter().map(|e| (&e.from_node_id, &e.to_node_id)),
        &edge.from_node_id,
        &edge.to_node_id,
    ) {
        return Err(StudyError::Cycle(format!(
            "edge {} -> {} would create a cycle",
            edge.from_node_id.as_str(),
            edge.to_node_id.as_str()
        )));
    }

    tx.execute(
        "INSERT INTO roadmap_edges (id, legacy_id, roadmap_id, from_node_id, to_node_id) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            edge.id,
            edge.legacy_id,
            edge.roadmap_id,
            edge.from_node_id,
            edge.to_node_id
        ],
    )
    .map_err(map_db_error)?;
    tx.commit().map_err(map_db_error)
}

/// All edges of a roadmap, in insertion-independent deterministic order.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn list_roadmap_edges(
    conn: &Connection,
    roadmap_id: &RoadmapId,
) -> Result<Vec<RoadmapEdgeRecord>, StudyError> {
    let mut stmt = conn.prepare(
        "SELECT id, legacy_id, roadmap_id, from_node_id, to_node_id \
         FROM roadmap_edges WHERE roadmap_id = ?1 \
         ORDER BY from_node_id, to_node_id, id",
    )?;
    let edges = stmt
        .query_map(params![roadmap_id], |row| {
            Ok(RoadmapEdgeRecord {
                id: row.get(0)?,
                legacy_id: row.get(1)?,
                roadmap_id: row.get(2)?,
                from_node_id: row.get(3)?,
                to_node_id: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(edges)
}

/// Delete a roadmap node. Attached edges are removed by cascade; the
/// referenced course and its history are never touched.
///
/// # Errors
///
/// [`StudyError::NotFound`] when the node is not in this roadmap.
pub fn delete_roadmap_node(
    conn: &mut Connection,
    roadmap_id: &RoadmapId,
    node_id: &RoadmapNodeId,
) -> Result<(), StudyError> {
    // One transaction: the ownership check and every DELETE either all
    // land or none do.
    let tx = conn.transaction().map_err(map_db_error)?;
    match node_roadmap(&tx, node_id)? {
        Some(owner) if owner == *roadmap_id => {}
        _ => return Err(StudyError::not_found("roadmap node", node_id.as_str())),
    }
    // Stage-owned tasks/links reference the node polymorphically (no FK
    // can express it), so the repository removes them with the node.
    tx.execute(
        "DELETE FROM tasks WHERE owner_kind = 'stage' AND owner_id = ?1",
        params![node_id],
    )
    .map_err(map_db_error)?;
    tx.execute(
        "DELETE FROM links WHERE owner_kind = 'stage' AND owner_id = ?1",
        params![node_id],
    )
    .map_err(map_db_error)?;
    tx.execute(
        "DELETE FROM roadmap_nodes WHERE id = ?1 AND roadmap_id = ?2",
        params![node_id, roadmap_id],
    )
    .map_err(map_db_error)?;
    tx.commit().map_err(map_db_error)
}

/// Typed polymorphic owner of a task or link.
///
/// `owner_id` columns cannot carry a single foreign key across course,
/// roadmap, and stage-node tables, so existence is enforced by
/// [`validate_owner`] inside every task/link write below. `Stage`
/// references a roadmap node of kind `stage` (legacy stages become stage
/// nodes during import).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OwnerRef {
    /// No owner; stored with a NULL `owner_id`.
    Global,
    /// A course.
    Course(CourseId),
    /// A roadmap.
    Roadmap(RoadmapId),
    /// A roadmap stage node.
    Stage(RoadmapNodeId),
}

impl OwnerRef {
    /// Stored `owner_kind` text.
    #[must_use]
    pub const fn kind(&self) -> OwnerKind {
        match self {
            Self::Global => OwnerKind::Global,
            Self::Course(_) => OwnerKind::Course,
            Self::Roadmap(_) => OwnerKind::Roadmap,
            Self::Stage(_) => OwnerKind::Stage,
        }
    }

    /// Stored `owner_id` text, when owned.
    #[must_use]
    pub fn id_str(&self) -> Option<&str> {
        match self {
            Self::Global => None,
            Self::Course(id) => Some(id.as_str()),
            Self::Roadmap(id) => Some(id.as_str()),
            Self::Stage(id) => Some(id.as_str()),
        }
    }

    /// Rebuild from stored columns (used when reading rows back).
    fn from_columns(kind: &str, owner_id: Option<&str>) -> Result<Self, StudyError> {
        let parsed = OwnerKind::from_str(kind)?;
        Ok(match (parsed, owner_id) {
            (OwnerKind::Global, None) => Self::Global,
            (OwnerKind::Course, Some(id)) => Self::Course(CourseId::parse(id)?),
            (OwnerKind::Roadmap, Some(id)) => Self::Roadmap(RoadmapId::parse(id)?),
            (OwnerKind::Stage, Some(id)) => Self::Stage(RoadmapNodeId::parse(id)?),
            _ => {
                return Err(StudyError::invalid(
                    "owner",
                    "owner_kind/owner_id combination violates the schema rule",
                ));
            }
        })
    }
}

/// Verify that a polymorphic owner exists (and, for stages, really is a
/// stage node). Global owners always pass.
///
/// # Errors
///
/// [`StudyError::NotFound`] when the owner record does not exist;
/// [`StudyError::InvalidInput`] when a stage reference points at a
/// non-stage node.
pub fn validate_owner(conn: &Connection, owner: &OwnerRef) -> Result<(), StudyError> {
    match owner {
        OwnerRef::Global => Ok(()),
        OwnerRef::Course(id) => {
            let found: Option<i64> = conn
                .query_row("SELECT 1 FROM courses WHERE id = ?1", params![id], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(map_db_error)?;
            if found.is_none() {
                return Err(StudyError::not_found("course", id.as_str()));
            }
            Ok(())
        }
        OwnerRef::Roadmap(id) => {
            let found: Option<i64> = conn
                .query_row("SELECT 1 FROM roadmaps WHERE id = ?1", params![id], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(map_db_error)?;
            if found.is_none() {
                return Err(StudyError::not_found("roadmap", id.as_str()));
            }
            Ok(())
        }
        OwnerRef::Stage(id) => {
            let kind: Option<String> = conn
                .query_row(
                    "SELECT kind FROM roadmap_nodes WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(map_db_error)?;
            match kind.as_deref() {
                Some("stage") => Ok(()),
                Some(_) => Err(StudyError::invalid(
                    "owner",
                    format!("roadmap node {} is not a stage", id.as_str()),
                )),
                None => Err(StudyError::not_found("roadmap stage", id.as_str())),
            }
        }
    }
}

/// Data needed to create a task.
#[derive(Clone, Debug)]
pub struct NewTask {
    /// Task identifier.
    pub id: TaskId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Polymorphic owner (validated against the owner tables).
    pub owner: OwnerRef,
    /// Task text.
    pub text: String,
    /// Optional tag (inline `#tag` value without the `#`).
    pub tag: Option<String>,
    /// Completion flag.
    pub done: bool,
    /// Creation instant (UTC). Typed, so stored timestamps always match
    /// the fixed-width storage format enforced by the schema triggers.
    pub created_at: InstantUtc,
    /// Completion instant for completed tasks. Legacy imports may leave
    /// this unset for tasks completed before timestamps were recorded;
    /// an open task must not carry one.
    pub done_at: Option<InstantUtc>,
    /// Ordering position within the owner group.
    pub position: i64,
}

/// Insert a task after repository-level owner validation.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for blank text or an inconsistent
/// `done`/`done_at` pair; [`StudyError::NotFound`] for a missing owner;
/// [`StudyError::Conflict`] on duplicate id/legacy id.
pub fn insert_task(conn: &Connection, task: &NewTask) -> Result<(), StudyError> {
    require_non_blank("text", &task.text)?;
    if !task.done && task.done_at.is_some() {
        return Err(StudyError::invalid(
            "done_at",
            "an open task must not have a completion timestamp",
        ));
    }
    validate_owner(conn, &task.owner)?;
    conn.execute(
        "INSERT INTO tasks \
         (id, legacy_id, owner_kind, owner_id, text, tag, done, created_at, done_at, position) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            task.id,
            task.legacy_id,
            task.owner.kind().as_str(),
            task.owner.id_str(),
            task.text,
            task.tag,
            i64::from(task.done),
            task.created_at,
            task.done_at,
            task.position
        ],
    )
    .map_err(map_db_error)?;
    Ok(())
}

/// A stored task.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskRecord {
    /// Task identifier.
    pub id: TaskId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Polymorphic owner.
    pub owner: OwnerRef,
    /// Task text.
    pub text: String,
    /// Optional tag.
    pub tag: Option<String>,
    /// Completion flag.
    pub done: bool,
    /// Creation instant.
    pub created_at: InstantUtc,
    /// Completion instant, when recorded.
    pub done_at: Option<InstantUtc>,
    /// Ordering position.
    pub position: i64,
}

const TASK_COLUMNS: &str =
    "id, legacy_id, owner_kind, owner_id, text, tag, done, created_at, done_at, position";

fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRecord> {
    let kind: String = row.get(2)?;
    let owner_id: Option<String> = row.get(3)?;
    Ok(TaskRecord {
        id: row.get(0)?,
        legacy_id: row.get(1)?,
        owner: OwnerRef::from_columns(&kind, owner_id.as_deref()).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
        })?,
        text: row.get(4)?,
        tag: row.get(5)?,
        done: row.get::<_, i64>(6)? != 0,
        created_at: row.get(7)?,
        done_at: row.get(8)?,
        position: row.get(9)?,
    })
}

/// Tasks owned by `owner`, in position order.
///
/// # Errors
///
/// [`StudyError::NotFound`] for a missing non-global owner;
/// [`StudyError::Database`] on query failure.
pub fn list_tasks_by_owner(
    conn: &Connection,
    owner: &OwnerRef,
) -> Result<Vec<TaskRecord>, StudyError> {
    validate_owner(conn, owner)?;
    let sql = format!(
        "SELECT {TASK_COLUMNS} FROM tasks \
         WHERE owner_kind = ?1 AND owner_id IS ?2 ORDER BY position, id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(
            params![owner.kind().as_str(), owner.id_str()],
            task_from_row,
        )?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(rows)
}

/// All global tasks (`owner_kind = 'global'`, `owner_id IS NULL`) in
/// position order, preserving imported and newly created ordering.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn list_global_tasks(conn: &Connection) -> Result<Vec<TaskRecord>, StudyError> {
    let sql = format!(
        "SELECT {TASK_COLUMNS} FROM tasks \
         WHERE owner_kind = 'global' AND owner_id IS NULL ORDER BY position, id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map([], task_from_row)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(rows)
}

/// Global tasks carrying exactly `tag`, in position order.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn list_global_tasks_by_tag(
    conn: &Connection,
    tag: &str,
) -> Result<Vec<TaskRecord>, StudyError> {
    require_non_blank("tag", tag)?;
    let sql = format!(
        "SELECT {TASK_COLUMNS} FROM tasks \
         WHERE owner_kind = 'global' AND owner_id IS NULL AND tag = ?1 \
         ORDER BY position, id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params![tag], task_from_row)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(rows)
}

/// One global task by identifier, if it exists and is global-owned.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn get_global_task(
    conn: &Connection,
    task_id: &TaskId,
) -> Result<Option<TaskRecord>, StudyError> {
    let sql = format!(
        "SELECT {TASK_COLUMNS} FROM tasks \
         WHERE id = ?1 AND owner_kind = 'global' AND owner_id IS NULL"
    );
    conn.query_row(&sql, params![task_id], task_from_row)
        .optional()
        .map_err(map_db_error)
}

/// Number of global tasks.
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn count_global_tasks(conn: &Connection) -> Result<i64, StudyError> {
    conn.query_row(
        "SELECT COUNT(*) FROM tasks WHERE owner_kind = 'global' AND owner_id IS NULL",
        [],
        |row| row.get(0),
    )
    .map_err(map_db_error)
}

/// Position for a new global task placed at the front of the list
/// (matching the legacy store's `unshift` insertion order).
///
/// # Errors
///
/// [`StudyError::Database`] on query failure.
pub fn next_global_task_position(conn: &Connection) -> Result<i64, StudyError> {
    conn.query_row(
        "SELECT COALESCE(MIN(position) - 1, 0) FROM tasks \
         WHERE owner_kind = 'global' AND owner_id IS NULL",
        [],
        |row| row.get(0),
    )
    .map_err(map_db_error)
}

/// Update the text and tag of a global task. Never touches non-global
/// tasks: a non-global identifier is reported as not found.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for a blank text or blank tag;
/// [`StudyError::NotFound`] when no global task has this identifier;
/// [`StudyError::Database`] on failure.
pub fn update_global_task(
    conn: &Connection,
    task_id: &TaskId,
    text: &str,
    tag: Option<&str>,
) -> Result<(), StudyError> {
    require_non_blank("text", text)?;
    if let Some(tag) = tag {
        require_non_blank("tag", tag)?;
    }
    let updated = conn
        .execute(
            "UPDATE tasks SET text = ?1, tag = ?2 \
             WHERE id = ?3 AND owner_kind = 'global' AND owner_id IS NULL",
            params![text, tag, task_id],
        )
        .map_err(map_db_error)?;
    if updated == 0 {
        return Err(StudyError::not_found("task", task_id.as_str()));
    }
    Ok(())
}

/// Set or clear a global task's completion state and timestamp.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] when an open task is given a completion
/// timestamp; [`StudyError::NotFound`] when no global task has this
/// identifier; [`StudyError::Database`] on failure.
pub fn set_global_task_done(
    conn: &Connection,
    task_id: &TaskId,
    done: bool,
    done_at: Option<InstantUtc>,
) -> Result<(), StudyError> {
    if !done && done_at.is_some() {
        return Err(StudyError::invalid(
            "done_at",
            "an open task must not have a completion timestamp",
        ));
    }
    let updated = conn
        .execute(
            "UPDATE tasks SET done = ?1, done_at = ?2 \
             WHERE id = ?3 AND owner_kind = 'global' AND owner_id IS NULL",
            params![i64::from(done), done_at, task_id],
        )
        .map_err(map_db_error)?;
    if updated == 0 {
        return Err(StudyError::not_found("task", task_id.as_str()));
    }
    Ok(())
}

/// Delete a global task. Non-global tasks are never touched.
///
/// # Errors
///
/// [`StudyError::NotFound`] when no global task has this identifier;
/// [`StudyError::Database`] on failure.
pub fn delete_global_task(conn: &Connection, task_id: &TaskId) -> Result<(), StudyError> {
    let deleted = conn
        .execute(
            "DELETE FROM tasks \
             WHERE id = ?1 AND owner_kind = 'global' AND owner_id IS NULL",
            params![task_id],
        )
        .map_err(map_db_error)?;
    if deleted == 0 {
        return Err(StudyError::not_found("task", task_id.as_str()));
    }
    Ok(())
}

/// Delete all completed global tasks, returning how many rows were
/// removed. Non-global completed tasks are untouched.
///
/// # Errors
///
/// [`StudyError::Database`] on failure.
pub fn clear_completed_global_tasks(conn: &Connection) -> Result<usize, StudyError> {
    conn.execute(
        "DELETE FROM tasks \
         WHERE owner_kind = 'global' AND owner_id IS NULL AND done = 1",
        [],
    )
    .map_err(map_db_error)
}

/// Rename a tag across global tasks, returning how many rows matched.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for blank tags;
/// [`StudyError::Database`] on failure.
pub fn rename_global_task_tag(
    conn: &Connection,
    old_tag: &str,
    new_tag: &str,
) -> Result<usize, StudyError> {
    require_non_blank("tag", old_tag)?;
    require_non_blank("tag", new_tag)?;
    conn.execute(
        "UPDATE tasks SET tag = ?1 \
         WHERE owner_kind = 'global' AND owner_id IS NULL AND tag = ?2",
        params![new_tag, old_tag],
    )
    .map_err(map_db_error)
}

/// Remove a tag from global tasks, returning how many rows matched.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for a blank tag;
/// [`StudyError::Database`] on failure.
pub fn remove_global_task_tag(conn: &Connection, tag: &str) -> Result<usize, StudyError> {
    require_non_blank("tag", tag)?;
    conn.execute(
        "UPDATE tasks SET tag = NULL \
         WHERE owner_kind = 'global' AND owner_id IS NULL AND tag = ?1",
        params![tag],
    )
    .map_err(map_db_error)
}

/// Data needed to create a link.
#[derive(Clone, Debug)]
pub struct NewLink {
    /// Link identifier.
    pub id: LinkId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Polymorphic owner (validated against the owner tables).
    pub owner: OwnerRef,
    /// Link kind (`link`, `snippet`, ...). Stored verbatim.
    pub kind: String,
    /// Display title.
    pub title: String,
    /// URL or snippet text. Callers must strip URL credentials before
    /// storing (see `redact::strip_url_credentials`).
    pub url_or_text: String,
    /// Creation instant (UTC).
    pub created_at: InstantUtc,
    /// Ordering position within the owner group.
    pub position: i64,
    /// Optional small structured metadata (e.g. snippet truncation flag).
    pub metadata: Option<String>,
}

/// Insert a link after repository-level owner validation.
///
/// # Errors
///
/// [`StudyError::InvalidInput`] for a blank kind;
/// [`StudyError::NotFound`] for a missing owner;
/// [`StudyError::Conflict`] on duplicate id/legacy id.
pub fn insert_link(conn: &Connection, link: &NewLink) -> Result<(), StudyError> {
    require_non_blank("kind", &link.kind)?;
    validate_owner(conn, &link.owner)?;
    conn.execute(
        "INSERT INTO links \
         (id, legacy_id, owner_kind, owner_id, kind, title, url_or_text, created_at, position, metadata) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            link.id,
            link.legacy_id,
            link.owner.kind().as_str(),
            link.owner.id_str(),
            link.kind,
            link.title,
            link.url_or_text,
            link.created_at,
            link.position,
            link.metadata
        ],
    )
    .map_err(map_db_error)?;
    Ok(())
}

/// A stored link.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkRecord {
    /// Link identifier.
    pub id: LinkId,
    /// Preserved legacy identifier, when imported.
    pub legacy_id: Option<String>,
    /// Polymorphic owner.
    pub owner: OwnerRef,
    /// Link kind.
    pub kind: String,
    /// Display title.
    pub title: String,
    /// URL or snippet text.
    pub url_or_text: String,
    /// Creation instant.
    pub created_at: InstantUtc,
    /// Ordering position.
    pub position: i64,
    /// Optional structured metadata.
    pub metadata: Option<String>,
}

/// Links owned by `owner`, in position order.
///
/// # Errors
///
/// [`StudyError::NotFound`] for a missing non-global owner;
/// [`StudyError::Database`] on query failure.
pub fn list_links_by_owner(
    conn: &Connection,
    owner: &OwnerRef,
) -> Result<Vec<LinkRecord>, StudyError> {
    validate_owner(conn, owner)?;
    let mut stmt = conn.prepare(
        "SELECT id, legacy_id, owner_kind, owner_id, kind, title, url_or_text, created_at, position, metadata \
         FROM links WHERE owner_kind = ?1 AND owner_id IS ?2 ORDER BY position, id",
    )?;
    let rows = stmt
        .query_map(params![owner.kind().as_str(), owner.id_str()], |row| {
            let kind: String = row.get(2)?;
            let owner_id: Option<String> = row.get(3)?;
            Ok(LinkRecord {
                id: row.get(0)?,
                legacy_id: row.get(1)?,
                owner: OwnerRef::from_columns(&kind, owner_id.as_deref()).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })?,
                kind: row.get(4)?,
                title: row.get(5)?,
                url_or_text: row.get(6)?,
                created_at: row.get(7)?,
                position: row.get(8)?,
                metadata: row.get(9)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(rows)
}

/// Delete a course together with its course-owned tasks/links.
///
/// Lessons, progress, bookmarks, downloads, last playback, and watch
/// days are removed by the schema's `ON DELETE CASCADE`; roadmap nodes
/// keep existing with a NULL course reference; stage/roadmap/global
/// tasks are untouched.
///
/// # Errors
///
/// [`StudyError::NotFound`] when the course does not exist.
pub fn delete_course(conn: &mut Connection, course_id: &CourseId) -> Result<(), StudyError> {
    // One transaction: existence check, polymorphic cleanup, and the
    // course delete (with schema cascades) land together or not at all.
    let tx = conn.transaction().map_err(map_db_error)?;
    let found: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM courses WHERE id = ?1",
            params![course_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_db_error)?;
    if found.is_none() {
        return Err(StudyError::not_found("course", course_id.as_str()));
    }
    tx.execute(
        "DELETE FROM tasks WHERE owner_kind = 'course' AND owner_id = ?1",
        params![course_id],
    )
    .map_err(map_db_error)?;
    tx.execute(
        "DELETE FROM links WHERE owner_kind = 'course' AND owner_id = ?1",
        params![course_id],
    )
    .map_err(map_db_error)?;
    tx.execute("DELETE FROM courses WHERE id = ?1", params![course_id])
        .map_err(map_db_error)?;
    tx.commit().map_err(map_db_error)
}

/// Delete a roadmap together with its roadmap- and stage-owned
/// tasks/links. Nodes and edges are removed by cascade; referenced
/// courses and their history are never touched.
///
/// # Errors
///
/// [`StudyError::NotFound`] when the roadmap does not exist.
pub fn delete_roadmap(conn: &mut Connection, roadmap_id: &RoadmapId) -> Result<(), StudyError> {
    // One transaction: existence check, stage collection, polymorphic
    // cleanup, and the roadmap delete (with node/edge cascades) land
    // together or not at all.
    let tx = conn.transaction().map_err(map_db_error)?;
    let found: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM roadmaps WHERE id = ?1",
            params![roadmap_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_db_error)?;
    if found.is_none() {
        return Err(StudyError::not_found("roadmap", roadmap_id.as_str()));
    }
    let stage_ids: Vec<RoadmapNodeId> = {
        let mut stmt =
            tx.prepare("SELECT id FROM roadmap_nodes WHERE roadmap_id = ?1 AND kind = 'stage'")?;
        stmt.query_map(params![roadmap_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(map_db_error)?
    };
    tx.execute(
        "DELETE FROM tasks WHERE owner_kind = 'roadmap' AND owner_id = ?1",
        params![roadmap_id],
    )
    .map_err(map_db_error)?;
    tx.execute(
        "DELETE FROM links WHERE owner_kind = 'roadmap' AND owner_id = ?1",
        params![roadmap_id],
    )
    .map_err(map_db_error)?;
    for stage_id in &stage_ids {
        tx.execute(
            "DELETE FROM tasks WHERE owner_kind = 'stage' AND owner_id = ?1",
            params![stage_id],
        )
        .map_err(map_db_error)?;
        tx.execute(
            "DELETE FROM links WHERE owner_kind = 'stage' AND owner_id = ?1",
            params![stage_id],
        )
        .map_err(map_db_error)?;
    }
    tx.execute("DELETE FROM roadmaps WHERE id = ?1", params![roadmap_id])
        .map_err(map_db_error)?;
    tx.commit().map_err(map_db_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{MIGRATIONS, configure_connection, run_migrations};

    fn migrated_memory() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn).unwrap();
        run_migrations(&mut conn, MIGRATIONS, None).unwrap();
        conn
    }

    fn habit(id: &str, position: i64) -> NewHabit {
        NewHabit {
            id: HabitId::parse(id).unwrap(),
            legacy_id: None,
            name: format!("Habit {id}"),
            created_date: LocalDate::parse("2026-01-01").unwrap(),
            position,
            archived: false,
        }
    }

    fn day(text: &str) -> LocalDate {
        LocalDate::parse(text).unwrap()
    }

    #[test]
    fn habit_logs_are_unique_per_day_and_require_a_habit() {
        let conn = migrated_memory();
        insert_habit(&conn, &habit("h1", 0)).unwrap();
        log_habit_day(&conn, &HabitId::parse("h1").unwrap(), day("2026-01-02")).unwrap();
        let err =
            log_habit_day(&conn, &HabitId::parse("h1").unwrap(), day("2026-01-02")).unwrap_err();
        assert!(matches!(err, StudyError::Conflict(_)), "{err:?}");

        let err =
            log_habit_day(&conn, &HabitId::parse("ghost").unwrap(), day("2026-01-02")).unwrap_err();
        assert!(matches!(err, StudyError::ForeignKeyViolation(_)), "{err:?}");

        let habits = list_habits(&conn).unwrap();
        assert_eq!(habits.len(), 1);
        assert_eq!(habits[0].created_date, day("2026-01-01"));
        assert!(!habits[0].archived);
    }

    #[test]
    fn duplicate_legacy_ids_conflict() {
        let conn = migrated_memory();
        let mut second = habit("h2", 1);
        insert_habit(&conn, &habit("h1", 0)).unwrap();
        second.legacy_id = Some("legacy-habit".to_owned());
        insert_habit(&conn, &second).unwrap();
        let mut third = habit("h3", 2);
        third.legacy_id = Some("legacy-habit".to_owned());
        let err = insert_habit(&conn, &third).unwrap_err();
        assert!(matches!(err, StudyError::Conflict(_)), "{err:?}");
    }

    fn session(id: &str, source: SessionSource, seconds: i64) -> NewFocusSession {
        NewFocusSession {
            id: FocusSessionId::parse(id).unwrap(),
            legacy_id: None,
            source,
            label: "Study".to_owned(),
            focus_area_id: None,
            seconds,
            ended_at: InstantUtc::parse_rfc3339("2026-01-02T12:00:00Z").unwrap(),
            local_date: day("2026-01-02"),
            external_key: None,
        }
    }

    #[test]
    fn sessions_require_positive_seconds_and_dedupe_external_keys() {
        let conn = migrated_memory();
        let err =
            insert_focus_session(&conn, &session("s0", SessionSource::Manual, 0)).unwrap_err();
        assert!(
            matches!(
                err,
                StudyError::InvalidInput {
                    field: "seconds",
                    ..
                }
            ),
            "{err:?}"
        );
        let err =
            insert_focus_session(&conn, &session("s9", SessionSource::Focus, -5)).unwrap_err();
        assert!(
            matches!(
                err,
                StudyError::InvalidInput {
                    field: "seconds",
                    ..
                }
            ),
            "{err:?}"
        );

        // Imported video record: legacy mpv: ID preserved as dedupe key.
        let mut video = session("mpv:2026-01-02:course1", SessionSource::Video, 600);
        video.external_key = Some("mpv:2026-01-02:course1".to_owned());
        insert_focus_session(&conn, &video).unwrap();

        // Same external key for the same source conflicts...
        let mut dupe = session("other-id", SessionSource::Video, 600);
        dupe.external_key = Some("mpv:2026-01-02:course1".to_owned());
        let err = insert_focus_session(&conn, &dupe).unwrap_err();
        assert!(matches!(err, StudyError::Conflict(_)), "{err:?}");

        // ...but the same key under a different source is distinct, and
        // NULL external keys never collide.
        let mut manual = session("m1", SessionSource::Manual, 300);
        manual.external_key = Some("mpv:2026-01-02:course1".to_owned());
        insert_focus_session(&conn, &manual).unwrap();
        insert_focus_session(&conn, &session("m2", SessionSource::Manual, 300)).unwrap();
        insert_focus_session(&conn, &session("m3", SessionSource::Manual, 300)).unwrap();
    }

    fn roadmap(id: &str) -> NewRoadmap {
        NewRoadmap {
            id: RoadmapId::parse(id).unwrap(),
            legacy_id: None,
            title: format!("Roadmap {id}"),
            readily_tag: None,
            position: 0,
            view_preferences: None,
        }
    }

    fn node(id: &str, roadmap_id: &str, position: i64) -> NewRoadmapNode {
        NewRoadmapNode {
            id: RoadmapNodeId::parse(id).unwrap(),
            legacy_id: None,
            roadmap_id: RoadmapId::parse(roadmap_id).unwrap(),
            kind: RoadmapNodeKind::Stage,
            referenced_course_id: None,
            title: format!("Node {id}"),
            layout_x: None,
            layout_y: None,
            position,
        }
    }

    fn edge(id: &str, roadmap_id: &str, from: &str, to: &str) -> NewRoadmapEdge {
        NewRoadmapEdge {
            id: RoadmapEdgeId::parse(id).unwrap(),
            legacy_id: None,
            roadmap_id: RoadmapId::parse(roadmap_id).unwrap(),
            from_node_id: RoadmapNodeId::parse(from).unwrap(),
            to_node_id: RoadmapNodeId::parse(to).unwrap(),
        }
    }

    fn roadmap_with_chain() -> (Connection, RoadmapId) {
        let conn = migrated_memory();
        create_roadmap(&conn, &roadmap("r1")).unwrap();
        for (i, id) in ["a", "b", "c"].iter().enumerate() {
            add_roadmap_node(&conn, &node(id, "r1", i64::try_from(i).unwrap())).unwrap();
        }
        (conn, RoadmapId::parse("r1").unwrap())
    }

    #[test]
    fn roadmap_edges_enforce_acyclicity_atomically() {
        let (mut conn, r1) = roadmap_with_chain();
        add_roadmap_edge(&mut conn, &edge("e1", "r1", "a", "b")).unwrap();
        add_roadmap_edge(&mut conn, &edge("e2", "r1", "b", "c")).unwrap();

        // Closing the chain is a cycle, and nothing is written.
        let err = add_roadmap_edge(&mut conn, &edge("e3", "r1", "c", "a")).unwrap_err();
        assert!(matches!(err, StudyError::Cycle(_)), "{err:?}");
        assert_eq!(list_roadmap_edges(&conn, &r1).unwrap().len(), 2);

        // A shortcut edge a -> c is not a cycle.
        add_roadmap_edge(&mut conn, &edge("e4", "r1", "a", "c")).unwrap();
        // Duplicates conflict; self-loops are cycles.
        let err = add_roadmap_edge(&mut conn, &edge("e5", "r1", "a", "b")).unwrap_err();
        assert!(matches!(err, StudyError::Conflict(_)), "{err:?}");
        let err = add_roadmap_edge(&mut conn, &edge("e6", "r1", "a", "a")).unwrap_err();
        assert!(matches!(err, StudyError::Cycle(_)), "{err:?}");
        assert_eq!(list_roadmap_edges(&conn, &r1).unwrap().len(), 3);
    }

    #[test]
    fn roadmap_edges_cannot_cross_roadmaps_or_reference_missing_nodes() {
        let (mut conn, _r1) = roadmap_with_chain();
        create_roadmap(&conn, &roadmap("r2")).unwrap();
        add_roadmap_node(&conn, &node("x", "r2", 0)).unwrap();

        let err = add_roadmap_edge(&mut conn, &edge("e1", "r1", "a", "x")).unwrap_err();
        assert!(
            matches!(
                err,
                StudyError::InvalidInput {
                    field: "roadmap_id",
                    ..
                }
            ),
            "{err:?}"
        );

        let err = add_roadmap_edge(&mut conn, &edge("e2", "r1", "a", "ghost")).unwrap_err();
        assert!(
            matches!(
                err,
                StudyError::NotFound {
                    entity: "roadmap node",
                    ..
                }
            ),
            "{err:?}"
        );

        let err = add_roadmap_edge(&mut conn, &edge("e3", "nope", "a", "b")).unwrap_err();
        assert!(
            matches!(
                err,
                StudyError::NotFound {
                    entity: "roadmap",
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn deleting_a_node_removes_edges_but_never_the_course() {
        let (mut conn, r1) = roadmap_with_chain();
        // A course referenced by node b.
        conn.execute(
            "INSERT INTO courses (id, title, position) VALUES ('course1', 'Course', 0)",
            [],
        )
        .unwrap();
        let mut course_node = node("b", "r1", 1);
        course_node.kind = RoadmapNodeKind::Course;
        course_node.referenced_course_id = Some(CourseId::parse("course1").unwrap());
        // Re-insert b as a course node is impossible (PK), so delete the
        // stage node first, then add the course node in its place.
        delete_roadmap_node(&mut conn, &r1, &RoadmapNodeId::parse("b").unwrap()).unwrap();
        add_roadmap_node(&conn, &course_node).unwrap();
        add_roadmap_edge(&mut conn, &edge("e1", "r1", "a", "b")).unwrap();
        add_roadmap_edge(&mut conn, &edge("e2", "r1", "b", "c")).unwrap();

        delete_roadmap_node(&mut conn, &r1, &RoadmapNodeId::parse("b").unwrap()).unwrap();
        assert_eq!(list_roadmap_edges(&conn, &r1).unwrap().len(), 0);
        let course_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM courses WHERE id = 'course1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            course_count, 1,
            "node deletion must not delete course history"
        );

        // Wrong-roadmap deletion is a NotFound, not a silent no-op.
        let err =
            delete_roadmap_node(&mut conn, &r1, &RoadmapNodeId::parse("b").unwrap()).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    }

    #[test]
    fn deleting_a_course_leaves_the_node_unresolved() {
        let conn = migrated_memory();
        create_roadmap(&conn, &roadmap("r1")).unwrap();
        conn.execute(
            "INSERT INTO courses (id, title, position) VALUES ('course1', 'Course', 0)",
            [],
        )
        .unwrap();
        let mut course_node = node("n1", "r1", 0);
        course_node.kind = RoadmapNodeKind::Course;
        course_node.referenced_course_id = Some(CourseId::parse("course1").unwrap());
        add_roadmap_node(&conn, &course_node).unwrap();

        conn.execute("DELETE FROM courses WHERE id = 'course1'", [])
            .unwrap();
        let unresolved: Option<CourseId> = conn
            .query_row(
                "SELECT referenced_course_id FROM roadmap_nodes WHERE id = 'n1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(unresolved, None);
    }

    #[test]
    fn new_edge_ids_are_opaque_uuids() {
        let (mut conn, r1) = roadmap_with_chain();
        let edge = NewRoadmapEdge {
            id: RoadmapEdgeId::new_uuid(),
            legacy_id: None,
            roadmap_id: r1.clone(),
            from_node_id: RoadmapNodeId::parse("a").unwrap(),
            to_node_id: RoadmapNodeId::parse("b").unwrap(),
        };
        add_roadmap_edge(&mut conn, &edge).unwrap();
        let stored = list_roadmap_edges(&conn, &r1).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].id, edge.id);
        assert_eq!(stored[0].id.as_str().len(), 36);
        assert!(!stored[0].id.as_str().contains("->"));
    }

    fn task(id: &str, owner: OwnerRef) -> NewTask {
        NewTask {
            id: TaskId::parse(id).unwrap(),
            legacy_id: None,
            owner,
            text: format!("Task {id}"),
            tag: None,
            done: false,
            created_at: InstantUtc::parse_rfc3339("2026-01-01T00:00:00Z").unwrap(),
            done_at: None,
            position: 0,
        }
    }

    fn link(id: &str, owner: OwnerRef) -> NewLink {
        NewLink {
            id: LinkId::parse(id).unwrap(),
            legacy_id: None,
            owner,
            kind: "link".to_owned(),
            title: format!("Link {id}"),
            url_or_text: "https://example.invalid/x".to_owned(),
            created_at: InstantUtc::parse_rfc3339("2026-01-01T00:00:00Z").unwrap(),
            position: 0,
            metadata: None,
        }
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn task_and_link_owners_must_exist() {
        let conn = migrated_memory();
        // Global always works.
        insert_task(&conn, &task("t-global", OwnerRef::Global)).unwrap();
        insert_link(&conn, &link("l-global", OwnerRef::Global)).unwrap();

        // Missing course / roadmap / stage owners are rejected before insert.
        for owner in [
            OwnerRef::Course(CourseId::parse("ghost-course").unwrap()),
            OwnerRef::Roadmap(RoadmapId::parse("ghost-roadmap").unwrap()),
            OwnerRef::Stage(RoadmapNodeId::parse("ghost-stage").unwrap()),
        ] {
            let err = insert_task(&conn, &task("t-ghost", owner.clone())).unwrap_err();
            assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
            let err = insert_link(&conn, &link("l-ghost", owner)).unwrap_err();
            assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
        }
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM tasks"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM links"), 1);

        // A course-kind node is not a valid stage owner.
        create_roadmap(&conn, &roadmap("r1")).unwrap();
        let mut course_node = node("cn1", "r1", 0);
        course_node.kind = RoadmapNodeKind::Course;
        add_roadmap_node(&conn, &course_node).unwrap();
        let err = insert_task(
            &conn,
            &task(
                "t-wrong-kind",
                OwnerRef::Stage(RoadmapNodeId::parse("cn1").unwrap()),
            ),
        )
        .unwrap_err();
        assert!(
            matches!(err, StudyError::InvalidInput { field: "owner", .. }),
            "{err:?}"
        );

        // Real owners work, and open tasks cannot carry done_at.
        conn.execute(
            "INSERT INTO courses (id, title, position) VALUES ('c1', 'Course', 0)",
            [],
        )
        .unwrap();
        insert_task(
            &conn,
            &task("t-course", OwnerRef::Course(CourseId::parse("c1").unwrap())),
        )
        .unwrap();
        let mut bad = task("t-bad-done", OwnerRef::Global);
        bad.done_at = Some(InstantUtc::parse_rfc3339("2026-01-02T00:00:00Z").unwrap());
        let err = insert_task(&conn, &bad).unwrap_err();
        assert!(
            matches!(
                err,
                StudyError::InvalidInput {
                    field: "done_at",
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn owner_deletion_cleans_polymorphic_tasks_and_links() {
        let (mut conn, r1) = roadmap_with_chain();
        conn.execute(
            "INSERT INTO courses (id, title, position) VALUES ('c1', 'Course', 0)",
            [],
        )
        .unwrap();
        let c1 = CourseId::parse("c1").unwrap();
        let stage_a = OwnerRef::Stage(RoadmapNodeId::parse("a").unwrap());
        insert_task(&conn, &task("t-global", OwnerRef::Global)).unwrap();
        insert_task(&conn, &task("t-course", OwnerRef::Course(c1.clone()))).unwrap();
        insert_task(&conn, &task("t-roadmap", OwnerRef::Roadmap(r1.clone()))).unwrap();
        insert_task(&conn, &task("t-stage", stage_a.clone())).unwrap();
        insert_link(&conn, &link("l-course", OwnerRef::Course(c1.clone()))).unwrap();
        insert_link(&conn, &link("l-roadmap", OwnerRef::Roadmap(r1.clone()))).unwrap();
        insert_link(&conn, &link("l-stage", stage_a)).unwrap();

        // Deleting a stage node removes only its stage-owned records.
        delete_roadmap_node(&mut conn, &r1, &RoadmapNodeId::parse("a").unwrap()).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM tasks"), 3);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM links"), 2);
        assert!(
            list_tasks_by_owner(&conn, &OwnerRef::Global)
                .unwrap()
                .iter()
                .any(|t| t.id.as_str() == "t-global")
        );

        // Deleting the course removes course-owned records but keeps the
        // roadmap task.
        delete_course(&mut conn, &c1).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM tasks"), 2);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM links"), 1);
        assert_eq!(
            list_tasks_by_owner(&conn, &OwnerRef::Roadmap(r1.clone()))
                .unwrap()
                .len(),
            1
        );

        // Deleting the roadmap removes roadmap (and remaining stage)
        // records; global tasks survive.
        delete_roadmap(&mut conn, &r1).unwrap();
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM tasks"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM links"), 0);
        assert_eq!(
            list_tasks_by_owner(&conn, &OwnerRef::Global).unwrap().len(),
            1
        );

        // Missing owners are NotFound, not silent no-ops.
        let err = delete_course(&mut conn, &c1).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
        let err = delete_roadmap(&mut conn, &r1).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    }

    #[test]
    fn timestamp_triggers_reject_raw_writes_in_wrong_formats() {
        let conn = migrated_memory();
        // Impossible calendar date (2026 is not a leap year... Feb 30 never exists).
        let err = conn
            .execute(
                "INSERT INTO habits (id, name, created_date, position) VALUES ('h1', 'H', '2026-02-30', 0)",
                [],
            )
            .unwrap_err();
        assert!(format!("{err}").contains("invalid created_date"), "{err}");
        // Loose timestamp instead of the fixed-width storage form.
        let err = conn
            .execute(
                "INSERT INTO focus_sessions (id, source, seconds, ended_at, local_date) \
                 VALUES ('s1', 'manual', 60, '2026-01-01T00:00:00Z', '2026-01-01')",
                [],
            )
            .unwrap_err();
        assert!(format!("{err}").contains("invalid ended_at"), "{err}");
        // The exact storage form is accepted.
        conn.execute(
            "INSERT INTO focus_sessions (id, source, seconds, ended_at, local_date) \
             VALUES ('s1', 'manual', 60, '2026-01-01T00:00:00.000000000Z', '2026-01-01')",
            [],
        )
        .unwrap();

        // Garbage that makes strftime return NULL must be rejected, not
        // silently pass: the comparison is COALESCE(..., 0)-wrapped.
        for bad_date in ["abcd-ef-gh", "2026/01/01", "", "2026-13-01"] {
            let err = conn
                .execute(
                    "INSERT INTO habits (id, name, created_date, position) VALUES ('hx', 'H', ?1, 9)",
                    rusqlite::params![bad_date],
                )
                .unwrap_err();
            assert!(
                format!("{err}").contains("invalid created_date"),
                "date {bad_date:?} must be rejected: {err}"
            );
        }
        for bad_ts in [
            "abcd-ef-ghTab:cd:ef.000000000Z",
            "2026/01/01T00:00:00.000000000Z",
            "",
            "2026-02-30T00:00:00.000000000Z",
        ] {
            let err = conn
                .execute(
                    "INSERT INTO focus_sessions (id, source, seconds, ended_at, local_date) \
                     VALUES ('sx', 'manual', 60, ?1, '2026-01-01')",
                    rusqlite::params![bad_ts],
                )
                .unwrap_err();
            assert!(
                format!("{err}").contains("invalid ended_at"),
                "timestamp {bad_ts:?} must be rejected: {err}"
            );
        }
    }

    #[test]
    fn habit_rename_toggle_delete_and_log_queries() {
        let conn = migrated_memory();
        let h1 = HabitId::parse("h1").unwrap();
        let h2 = HabitId::parse("h2").unwrap();
        insert_habit(&conn, &habit("h1", 0)).unwrap();
        insert_habit(&conn, &habit("h2", 1)).unwrap();
        assert_eq!(count_habits(&conn).unwrap(), 2);
        assert_eq!(next_habit_position(&conn).unwrap(), 2);
        assert_eq!(get_habit(&conn, &h1).unwrap().unwrap().name, "Habit h1");

        rename_habit(&conn, &h1, "Renamed").unwrap();
        assert_eq!(get_habit(&conn, &h1).unwrap().unwrap().name, "Renamed");
        let err = rename_habit(&conn, &HabitId::parse("ghost").unwrap(), "X").unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
        let err = rename_habit(&conn, &h1, "  ").unwrap_err();
        assert!(matches!(err, StudyError::InvalidInput { .. }), "{err:?}");

        assert!(toggle_habit_log(&conn, &h1, day("2026-01-02")).unwrap());
        assert!(habit_log_exists(&conn, &h1, day("2026-01-02")).unwrap());
        assert!(!toggle_habit_log(&conn, &h1, day("2026-01-02")).unwrap());
        assert!(!habit_log_exists(&conn, &h1, day("2026-01-02")).unwrap());
        assert!(toggle_habit_log(&conn, &h1, day("2026-01-02")).unwrap());
        assert!(toggle_habit_log(&conn, &h1, day("2026-01-03")).unwrap());
        assert!(toggle_habit_log(&conn, &h2, day("2026-01-02")).unwrap());
        assert_eq!(
            list_habit_logs_on(&conn, day("2026-01-02")).unwrap(),
            vec![h1.clone(), h2.clone()]
        );
        assert_eq!(
            list_habit_logs_between(&conn, day("2026-01-01"), day("2026-01-03"))
                .unwrap()
                .len(),
            3
        );

        // Toggle off removes the mark; delete cascades remaining logs.
        assert!(!toggle_habit_log(&conn, &h1, day("2026-01-03")).unwrap());
        assert!(!habit_log_exists(&conn, &h1, day("2026-01-03")).unwrap());
        delete_habit(&conn, &h1).unwrap();
        assert!(get_habit(&conn, &h1).unwrap().is_none());
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM habit_logs WHERE habit_id = 'h1'"
            ),
            0
        );
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM habit_logs"), 1);
        let err = delete_habit(&conn, &h1).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn global_task_queries_and_mutations_ignore_owned_tasks() {
        let conn = migrated_memory();
        conn.execute(
            "INSERT INTO courses (id, title, position) VALUES ('c1', 'Course', 0)",
            [],
        )
        .unwrap();
        let mut t1 = task("t1", OwnerRef::Global);
        t1.tag = Some("home".to_owned());
        insert_task(&conn, &t1).unwrap();
        let mut t2 = task("t2", OwnerRef::Global);
        t2.tag = Some("work".to_owned());
        t2.done = true;
        t2.done_at = Some(InstantUtc::parse_rfc3339("2026-01-02T00:00:00Z").unwrap());
        t2.position = 1;
        insert_task(&conn, &t2).unwrap();
        let mut owned = task("t-owned", OwnerRef::Course(CourseId::parse("c1").unwrap()));
        owned.tag = Some("home".to_owned());
        owned.done = true;
        insert_task(&conn, &owned).unwrap();
        conn.execute(
            "INSERT INTO courses (id, title, position) VALUES ('c2', 'Other', 1)",
            [],
        )
        .unwrap();
        let mut other = task("t-owned2", OwnerRef::Course(CourseId::parse("c2").unwrap()));
        other.tag = Some("work".to_owned());
        insert_task(&conn, &other).unwrap();

        // Global rows carry NULL owner_id and stay separate from owned.
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM tasks \
                 WHERE owner_kind = 'global' AND owner_id IS NULL"
            ),
            2
        );
        assert_eq!(count_global_tasks(&conn).unwrap(), 2);
        let globals = list_global_tasks(&conn).unwrap();
        assert_eq!(globals.len(), 2);
        assert_eq!(globals[0].id.as_str(), "t1");
        assert_eq!(globals[1].id.as_str(), "t2");
        assert_eq!(list_global_tasks_by_tag(&conn, "home").unwrap().len(), 1);
        let t1_id = TaskId::parse("t1").unwrap();
        let t2_id = TaskId::parse("t2").unwrap();
        let owned_id = TaskId::parse("t-owned").unwrap();
        assert_eq!(
            get_global_task(&conn, &t1_id).unwrap().unwrap().text,
            "Task t1"
        );
        assert!(get_global_task(&conn, &owned_id).unwrap().is_none());
        assert_eq!(next_global_task_position(&conn).unwrap(), -1);

        update_global_task(&conn, &t1_id, "Updated", Some("study")).unwrap();
        let stored = get_global_task(&conn, &t1_id).unwrap().unwrap();
        assert_eq!(stored.text, "Updated");
        assert_eq!(stored.tag.as_deref(), Some("study"));
        let err = update_global_task(&conn, &owned_id, "Nope", None).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
        let err = update_global_task(&conn, &t1_id, "X", Some(" ")).unwrap_err();
        assert!(matches!(err, StudyError::InvalidInput { .. }), "{err:?}");

        let ts = InstantUtc::parse_rfc3339("2026-01-03T00:00:00Z").unwrap();
        set_global_task_done(&conn, &t1_id, true, Some(ts)).unwrap();
        assert!(get_global_task(&conn, &t1_id).unwrap().unwrap().done);
        assert_eq!(
            get_global_task(&conn, &t1_id).unwrap().unwrap().done_at,
            Some(ts)
        );
        set_global_task_done(&conn, &t1_id, false, None).unwrap();
        assert!(
            get_global_task(&conn, &t1_id)
                .unwrap()
                .unwrap()
                .done_at
                .is_none()
        );
        assert!(set_global_task_done(&conn, &t1_id, false, Some(ts)).is_err());
        let err = set_global_task_done(&conn, &owned_id, false, None).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");

        assert_eq!(rename_global_task_tag(&conn, "work", "job").unwrap(), 1);
        assert_eq!(
            get_global_task(&conn, &t2_id)
                .unwrap()
                .unwrap()
                .tag
                .as_deref(),
            Some("job")
        );
        // Owned tasks keep their tags.
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM tasks WHERE owner_kind = 'course' AND tag = 'work'"
            ),
            1
        );
        assert_eq!(remove_global_task_tag(&conn, "study").unwrap(), 1);
        assert_eq!(get_global_task(&conn, &t1_id).unwrap().unwrap().tag, None);
        assert_eq!(remove_global_task_tag(&conn, "missing").unwrap(), 0);

        set_global_task_done(&conn, &t2_id, true, None).unwrap();
        assert_eq!(clear_completed_global_tasks(&conn).unwrap(), 1);
        assert!(get_global_task(&conn, &t2_id).unwrap().is_none());
        // Owned completed tasks survive.
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM tasks WHERE owner_kind = 'course' AND done = 1"
            ),
            1
        );

        delete_global_task(&conn, &t1_id).unwrap();
        assert_eq!(list_global_tasks(&conn).unwrap().len(), 0);
        let err = delete_global_task(&conn, &owned_id).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    }
}
