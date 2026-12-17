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

use rusqlite::{Connection, OptionalExtension, params};

use crate::domain::{RoadmapNodeKind, SessionSource, would_create_cycle};
use crate::error::StudyError;
use crate::ids::{
    CourseId, FocusAreaId, FocusSessionId, HabitId, RoadmapEdgeId, RoadmapId, RoadmapNodeId,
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
        .query_map([], |row| {
            Ok(HabitRecord {
                id: row.get(0)?,
                legacy_id: row.get(1)?,
                name: row.get(2)?,
                created_date: row.get(3)?,
                position: row.get(4)?,
                archived: row.get::<_, i64>(5)? != 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(map_db_error)?;
    Ok(habits)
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
    conn: &Connection,
    roadmap_id: &RoadmapId,
    node_id: &RoadmapNodeId,
) -> Result<(), StudyError> {
    match node_roadmap(conn, node_id)? {
        Some(owner) if owner == *roadmap_id => {}
        _ => return Err(StudyError::not_found("roadmap node", node_id.as_str())),
    }
    conn.execute(
        "DELETE FROM roadmap_nodes WHERE id = ?1 AND roadmap_id = ?2",
        params![node_id, roadmap_id],
    )
    .map_err(map_db_error)?;
    Ok(())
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
        delete_roadmap_node(&conn, &r1, &RoadmapNodeId::parse("b").unwrap()).unwrap();
        add_roadmap_node(&conn, &course_node).unwrap();
        add_roadmap_edge(&mut conn, &edge("e1", "r1", "a", "b")).unwrap();
        add_roadmap_edge(&mut conn, &edge("e2", "r1", "b", "c")).unwrap();

        delete_roadmap_node(&conn, &r1, &RoadmapNodeId::parse("b").unwrap()).unwrap();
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
        let err = delete_roadmap_node(&conn, &r1, &RoadmapNodeId::parse("b").unwrap()).unwrap_err();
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
}
