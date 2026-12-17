//! Phase 02 importer-slice core hardening invariants (HANDOFF gaps):
//! course delete cascades, SET NULL reference rules, lesson uniqueness,
//! the seeded `timer_preferences` row, and `probe_cache` independence.
//! All databases are in-memory; no filesystem paths are touched.

use rusqlite::Connection;
use studia::domain::RoadmapNodeKind;
use studia::domain::SessionSource;
use studia::ids::{
    CourseId, FocusAreaId, FocusSessionId, LessonId, LinkId, RoadmapId, RoadmapNodeId, TaskId,
};
use studia::storage::repo::{
    NewFocusSession, NewRoadmap, NewRoadmapNode, NewTask, OwnerRef, add_roadmap_node,
    create_roadmap, delete_course, delete_roadmap, insert_focus_session, insert_task,
};
use studia::storage::{MIGRATIONS, configure_connection, run_migrations};
use studia::time::{InstantUtc, LocalDate};

const TS: &str = "2026-01-01T00:00:00.000000000Z";

fn db() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    configure_connection(&conn).unwrap();
    run_migrations(&mut conn, MIGRATIONS, None).unwrap();
    conn
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn day(text: &str) -> LocalDate {
    LocalDate::parse(text).unwrap()
}

fn insert_course(conn: &Connection, id: &str, root_id: Option<&str>) {
    conn.execute(
        "INSERT INTO courses (id, title, position, root_id) VALUES (?1, ?2, 0, ?3)",
        rusqlite::params![id, format!("Course {id}"), root_id],
    )
    .unwrap();
}

fn insert_lesson(conn: &Connection, id: &str, course_id: &str, source_identity: &str) {
    conn.execute(
        "INSERT INTO lessons (id, course_id, source_identity, title, ordinal, kind) \
         VALUES (?1, ?2, ?3, ?4, 0, 'video')",
        rusqlite::params![id, course_id, source_identity, format!("Lesson {id}")],
    )
    .unwrap();
}

fn insert_progress(conn: &Connection, lesson_id: &str) {
    conn.execute(
        "INSERT INTO lesson_progress \
         (lesson_id, position_seconds, duration_seconds, sequence, updated_at, seen, seen_at) \
         VALUES (?1, 10, 100, 1, ?2, 1, ?2)",
        rusqlite::params![lesson_id, TS],
    )
    .unwrap();
}

#[test]
fn v1_database_upgrades_to_v2_without_losing_rows() {
    let mut conn = Connection::open_in_memory().unwrap();
    configure_connection(&conn).unwrap();
    run_migrations(&mut conn, &MIGRATIONS[..1], None).unwrap();
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    conn.execute(
        "INSERT INTO habits (id, name, created_date, position) VALUES ('h1', 'Read', '2026-01-01', 0)",
        [],
    )
    .unwrap();

    run_migrations(&mut conn, MIGRATIONS, None).unwrap();
    assert_eq!(
        conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM habits"), 1);
    // v2 columns/triggers are live after the upgrade.
    let err = conn
        .execute(
            "INSERT INTO habits (id, name, created_date, position) VALUES ('h2', 'Bad', '2026-02-30', 1)",
            [],
        )
        .unwrap_err();
    assert!(format!("{err}").contains("invalid created_date"), "{err}");
}

#[test]
fn deleting_a_course_cascades_owned_children_but_not_roadmap_nodes() {
    let mut conn = db();
    insert_course(&conn, "c1", None);
    insert_lesson(&conn, "c1/l1", "c1", "l1");
    insert_progress(&conn, "c1/l1");
    conn.execute(
        "INSERT INTO bookmarks (id, lesson_id, at_seconds, created_at) VALUES ('b1', 'c1/l1', 5, ?1)",
        rusqlite::params![TS],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO downloads (lesson_id, canonical_path, size_bytes, registered_at) \
         VALUES ('c1/l1', '/tmp/x.mkv', 10, ?1)",
        rusqlite::params![TS],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO last_playback (lesson_id, selected_at) VALUES ('c1/l1', ?1)",
        rusqlite::params![TS],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO course_watch_days (local_date, course_id, watched_seconds) \
         VALUES ('2026-01-01', 'c1', 600)",
        [],
    )
    .unwrap();
    // Course-owned task/link and a roadmap course node referencing c1.
    insert_task(
        &conn,
        &NewTask {
            id: TaskId::parse("t-course").unwrap(),
            legacy_id: None,
            owner: OwnerRef::Course(CourseId::parse("c1").unwrap()),
            text: "course task".to_owned(),
            tag: None,
            done: false,
            created_at: InstantUtc::parse_rfc3339("2026-01-01T00:00:00Z").unwrap(),
            done_at: None,
            position: 0,
        },
    )
    .unwrap();
    create_roadmap(
        &conn,
        &NewRoadmap {
            id: RoadmapId::parse("r1").unwrap(),
            legacy_id: None,
            title: "Plan".to_owned(),
            readily_tag: None,
            position: 0,
            view_preferences: None,
        },
    )
    .unwrap();
    add_roadmap_node(
        &conn,
        &NewRoadmapNode {
            id: RoadmapNodeId::parse("n1").unwrap(),
            legacy_id: None,
            roadmap_id: RoadmapId::parse("r1").unwrap(),
            kind: RoadmapNodeKind::Course,
            referenced_course_id: Some(CourseId::parse("c1").unwrap()),
            title: "Course node".to_owned(),
            layout_x: None,
            layout_y: None,
            position: 0,
        },
    )
    .unwrap();

    delete_course(&mut conn, &CourseId::parse("c1").unwrap()).unwrap();

    // Owned children and the course-owned task cascade away.
    for table in [
        "courses",
        "lessons",
        "lesson_progress",
        "bookmarks",
        "downloads",
        "last_playback",
        "course_watch_days",
        "tasks",
    ] {
        assert_eq!(
            count(&conn, &format!("SELECT COUNT(*) FROM {table}")),
            0,
            "{table}"
        );
    }
    // The roadmap node survives as an unresolved reference (SET NULL).
    let referenced: Option<String> = conn
        .query_row(
            "SELECT referenced_course_id FROM roadmap_nodes WHERE id = 'n1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(referenced, None);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM roadmaps"), 1);
}

#[test]
fn set_null_rules_keep_referencing_rows_alive() {
    let conn = db();
    conn.execute(
        "INSERT INTO library_roots (id, path, position) VALUES ('main', '/courses', 0)",
        [],
    )
    .unwrap();
    insert_course(&conn, "c1", Some("main"));
    conn.execute(
        "INSERT INTO focus_areas (id, name, position) VALUES ('Coding', 'Coding', 0)",
        [],
    )
    .unwrap();
    insert_focus_session(
        &conn,
        &NewFocusSession {
            id: FocusSessionId::parse("s1").unwrap(),
            legacy_id: None,
            source: SessionSource::Focus,
            label: "Coding".to_owned(),
            focus_area_id: Some(FocusAreaId::parse("Coding").unwrap()),
            seconds: 600,
            ended_at: InstantUtc::parse_rfc3339("2026-01-01T00:00:00Z").unwrap(),
            local_date: day("2026-01-01"),
            external_key: None,
        },
    )
    .unwrap();

    // Deleting a library root leaves the course with a NULL root.
    conn.execute("DELETE FROM library_roots WHERE id = 'main'", [])
        .unwrap();
    let root_id: Option<String> = conn
        .query_row("SELECT root_id FROM courses WHERE id = 'c1'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(root_id, None);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM courses"), 1);

    // Deleting a focus area leaves the session with a NULL area.
    conn.execute("DELETE FROM focus_areas WHERE id = 'Coding'", [])
        .unwrap();
    let area_id: Option<String> = conn
        .query_row(
            "SELECT focus_area_id FROM focus_sessions WHERE id = 's1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(area_id, None);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM focus_sessions"), 1);
}

#[test]
fn lesson_uniqueness_is_per_course_source_identity() {
    let conn = db();
    insert_course(&conn, "c1", None);
    insert_course(&conn, "c2", None);
    insert_lesson(&conn, "l1", "c1", "same.mp4");

    // Same (course, source_identity) under a different lesson id conflicts.
    let err = conn
        .execute(
            "INSERT INTO lessons (id, course_id, source_identity, title, ordinal, kind) \
             VALUES ('l2', 'c1', 'same.mp4', 'Dup', 1, 'video')",
            [],
        )
        .unwrap_err();
    assert!(format!("{err}").contains("UNIQUE"), "{err}");

    // The same source identity in a different course is fine.
    insert_lesson(&conn, "l3", "c2", "same.mp4");

    // Duplicate primary key conflicts too.
    let err = conn
        .execute(
            "INSERT INTO lessons (id, course_id, source_identity, title, ordinal, kind) \
             VALUES ('l1', 'c2', 'other.mp4', 'Dup', 1, 'video')",
            [],
        )
        .unwrap_err();
    assert!(format!("{err}").contains("UNIQUE"), "{err}");
    let _ = LessonId::parse("l1").unwrap();
}

#[test]
fn timer_preferences_is_a_seeded_singleton() {
    let conn = db();
    let (id, focus, break_seconds): (i64, i64, i64) = conn
        .query_row(
            "SELECT id, focus_seconds, break_seconds FROM timer_preferences",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((id, focus, break_seconds), (1, 1500, 300));
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM timer_preferences"), 1);

    // A second row is refused by the id=1 CHECK.
    let err = conn
        .execute(
            "INSERT INTO timer_preferences (id, focus_seconds, break_seconds) VALUES (2, 60, 60)",
            [],
        )
        .unwrap_err();
    assert_ne!(format!("{err}"), "");

    // Updating the singleton works and stays a singleton.
    conn.execute(
        "UPDATE timer_preferences SET focus_seconds = 1800 WHERE id = 1",
        [],
    )
    .unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM timer_preferences"), 1);
    assert_eq!(
        count(
            &conn,
            "SELECT focus_seconds FROM timer_preferences WHERE id = 1"
        ),
        1800
    );
}

#[test]
fn probe_cache_is_independent_of_durable_progress() {
    let conn = db();
    insert_course(&conn, "c1", None);
    insert_lesson(&conn, "c1/l1", "c1", "l1");
    insert_progress(&conn, "c1/l1");
    conn.execute(
        "INSERT INTO probe_cache (path, size_bytes, modified_ns, duration_seconds, probed_at) \
         VALUES ('c1/l1', 100, 1000, 100.0, ?1)",
        rusqlite::params![TS],
    )
    .unwrap();

    // Deleting the whole cache loses no durable progress.
    conn.execute("DELETE FROM probe_cache", []).unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM lesson_progress"), 1);
    assert_eq!(
        count(
            &conn,
            "SELECT CAST(position_seconds AS INTEGER) FROM lesson_progress"
        ),
        10
    );

    // And deleting the lesson (cascading progress) leaves cache rows:
    // the cache is keyed by path, not by lesson FK.
    conn.execute(
        "INSERT INTO probe_cache (path, size_bytes, modified_ns, duration_seconds, probed_at) \
         VALUES ('c1/l1', 100, 1000, 100.0, ?1)",
        rusqlite::params![TS],
    )
    .unwrap();
    conn.execute("DELETE FROM courses WHERE id = 'c1'", [])
        .unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM lesson_progress"), 0);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM probe_cache"), 1);
}

#[test]
fn roadmap_deletion_cleans_stage_and_roadmap_owned_records() {
    let mut conn = db();
    create_roadmap(
        &conn,
        &NewRoadmap {
            id: RoadmapId::parse("r1").unwrap(),
            legacy_id: None,
            title: "Plan".to_owned(),
            readily_tag: None,
            position: 0,
            view_preferences: None,
        },
    )
    .unwrap();
    add_roadmap_node(
        &conn,
        &NewRoadmapNode {
            id: RoadmapNodeId::parse("stg1").unwrap(),
            legacy_id: None,
            roadmap_id: RoadmapId::parse("r1").unwrap(),
            kind: RoadmapNodeKind::Stage,
            referenced_course_id: None,
            title: "Stage".to_owned(),
            layout_x: None,
            layout_y: None,
            position: 0,
        },
    )
    .unwrap();
    let instant = InstantUtc::parse_rfc3339("2026-01-01T00:00:00Z").unwrap();
    for (id, owner) in [
        (
            "t-roadmap",
            OwnerRef::Roadmap(RoadmapId::parse("r1").unwrap()),
        ),
        (
            "t-stage",
            OwnerRef::Stage(RoadmapNodeId::parse("stg1").unwrap()),
        ),
        ("t-global", OwnerRef::Global),
    ] {
        insert_task(
            &conn,
            &NewTask {
                id: TaskId::parse(id).unwrap(),
                legacy_id: None,
                owner,
                text: id.to_owned(),
                tag: None,
                done: false,
                created_at: instant,
                done_at: None,
                position: 0,
            },
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO links (id, owner_kind, owner_id, kind, created_at, position) \
         VALUES ('l-stage', 'stage', 'stg1', 'link', ?1, 0)",
        rusqlite::params![TS],
    )
    .unwrap();
    let _ = LinkId::parse("l-stage").unwrap();

    delete_roadmap(&mut conn, &RoadmapId::parse("r1").unwrap()).unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM roadmaps"), 0);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM roadmap_nodes"), 0);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM links"), 0);
    // Only the global task survives.
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM tasks"), 1);
    assert_eq!(
        conn.query_row("SELECT id FROM tasks", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "t-global"
    );
}
