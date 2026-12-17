//! Integration tests for Phase 02 slices 1-3: XDG paths, the storage
//! worker, migrations/backups, schema invariants, and public time APIs.
//! All databases live in temporary directories.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;

use rusqlite::Connection;
use studia::domain::SessionSource;
use studia::ids::{FocusSessionId, HabitId, RoadmapEdgeId, RoadmapId, RoadmapNodeId};
use studia::paths::XdgPaths;
use studia::storage::Storage;
use studia::storage::repo::{
    NewFocusSession, NewHabit, NewRoadmap, NewRoadmapEdge, NewRoadmapNode, add_roadmap_edge,
    add_roadmap_node, create_roadmap, insert_focus_session, insert_habit, list_habits,
    list_roadmap_edges, log_habit_day,
};
use studia::time::{InstantUtc, LocalDate};
use studia::{SCHEMA_VERSION, StudyError};

fn day(text: &str) -> LocalDate {
    LocalDate::parse(text).unwrap()
}

fn habit(id: &str, position: i64) -> NewHabit {
    NewHabit {
        id: HabitId::parse(id).unwrap(),
        legacy_id: None,
        name: format!("Habit {id}"),
        created_date: day("2026-01-01"),
        position,
        archived: false,
    }
}

#[test]
fn fresh_database_migrates_to_v1_and_reopen_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("studia/studia.sqlite3");

    {
        let storage = Storage::open(&db_path).unwrap();
        let health = storage.health().unwrap();
        assert_eq!(health.schema_version, SCHEMA_VERSION);
        assert_eq!(health.journal_mode, "wal");
        assert!(health.foreign_keys_enabled);
        assert!(health.integrity_ok);

        storage
            .execute(|conn| {
                insert_habit(conn, &habit("h1", 0))?;
                log_habit_day(conn, &HabitId::parse("h1").unwrap(), day("2026-01-02"))
            })
            .unwrap();
    }

    // Re-open: migrations are a no-op, data persists, and no backup was
    // needed for a database that started empty.
    {
        let storage = Storage::open(&db_path).unwrap();
        assert_eq!(storage.health().unwrap().schema_version, SCHEMA_VERSION);
        let habits = storage.execute(|conn| list_habits(conn)).unwrap();
        assert_eq!(habits.len(), 1);
        assert_eq!(habits[0].id.as_str(), "h1");
    }

    let backups: Vec<_> = std::fs::read_dir(dir.path().join("studia"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains("pre-migration"))
        .collect();
    assert!(
        backups.is_empty(),
        "fresh database must not produce backups: {backups:?}"
    );
    // WAL sidecars are checkpointed away on clean close.
    assert!(db_path.exists());
}

#[test]
fn backup_is_created_before_v0_to_v1_upgrade_and_holds_old_state() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("studia.sqlite3");
    {
        // Simulate a pre-existing database at user_version 0 with data.
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE legacy_marker (value TEXT); INSERT INTO legacy_marker VALUES ('keep-me');",
        )
        .unwrap();
        assert_eq!(
            conn.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            0
        );
    }

    let storage = Storage::open(&db_path).unwrap();
    assert_eq!(storage.health().unwrap().schema_version, SCHEMA_VERSION);
    storage.close();

    let backups: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().contains("pre-migration"))
        .collect();
    assert_eq!(backups.len(), 1, "expected exactly one backup: {backups:?}");

    let backup = Connection::open(&backups[0]).unwrap();
    assert_eq!(
        backup
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        0,
        "backup must hold pre-migration state"
    );
    let value: String = backup
        .query_row("SELECT value FROM legacy_marker", [], |row| row.get(0))
        .unwrap();
    assert_eq!(value, "keep-me");

    // Live database migrated; the marker table was not dropped.
    let live = Connection::open(&db_path).unwrap();
    let tables: i64 = live
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='legacy_marker'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 1);
}

#[test]
fn foreign_keys_are_enforced_through_the_worker() {
    let storage = Storage::open_in_memory().unwrap();

    // Habit log for a missing habit.
    let err = storage
        .execute(|conn| log_habit_day(conn, &HabitId::parse("ghost").unwrap(), day("2026-01-02")))
        .unwrap_err();
    assert!(matches!(err, StudyError::ForeignKeyViolation(_)), "{err:?}");

    // Session pointing at a missing focus area.
    let session = NewFocusSession {
        id: FocusSessionId::parse("s1").unwrap(),
        legacy_id: None,
        source: SessionSource::Focus,
        label: "Deep work".to_owned(),
        focus_area_id: Some(studia::ids::FocusAreaId::parse("missing-area").unwrap()),
        seconds: 1500,
        ended_at: InstantUtc::now(),
        local_date: day("2026-01-02"),
        external_key: None,
    };
    let err = storage
        .execute(move |conn| insert_focus_session(conn, &session))
        .unwrap_err();
    assert!(matches!(err, StudyError::ForeignKeyViolation(_)), "{err:?}");

    // Raw SQL that bypasses repository validation still hits DB CHECKs:
    // unknown session source and non-positive seconds are rejected.
    let err = storage
        .execute(|conn| {
            conn.execute(
                "INSERT INTO focus_sessions (id, source, seconds, ended_at, local_date) \
                 VALUES ('raw1', 'bogus', 60, '2026-01-02T00:00:00.000000000Z', '2026-01-02')",
                [],
            )?;
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(err, StudyError::Database(_)), "{err:?}");

    let err = storage
        .execute(|conn| {
            conn.execute(
                "INSERT INTO focus_sessions (id, source, seconds, ended_at, local_date) \
                 VALUES ('raw2', 'manual', 0, '2026-01-02T00:00:00.000000000Z', '2026-01-02')",
                [],
            )?;
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(err, StudyError::Database(_)), "{err:?}");
}

#[test]
fn roadmap_dag_rules_hold_through_the_worker() {
    let storage = Storage::open_in_memory().unwrap();
    let handle = storage.handle();
    let r1 = RoadmapId::parse("r1").unwrap();

    let r1_for_setup = r1.clone();
    handle
        .execute(move |conn| {
            create_roadmap(
                conn,
                &NewRoadmap {
                    id: r1_for_setup.clone(),
                    legacy_id: None,
                    title: "Plan".to_owned(),
                    readily_tag: None,
                    position: 0,
                    view_preferences: None,
                },
            )?;
            for (i, id) in ["a", "b", "c"].iter().enumerate() {
                add_roadmap_node(
                    conn,
                    &NewRoadmapNode {
                        id: RoadmapNodeId::parse(id).unwrap(),
                        legacy_id: None,
                        roadmap_id: r1_for_setup.clone(),
                        kind: studia::domain::RoadmapNodeKind::Course,
                        referenced_course_id: None,
                        title: (*id).to_owned(),
                        layout_x: Some(10.0),
                        layout_y: Some(20.0),
                        position: i64::try_from(i).unwrap(),
                    },
                )?;
            }
            Ok(())
        })
        .unwrap();

    let edge = |id: &str, from: &str, to: &str| NewRoadmapEdge {
        id: RoadmapEdgeId::parse(id).unwrap(),
        legacy_id: None,
        roadmap_id: r1.clone(),
        from_node_id: RoadmapNodeId::parse(from).unwrap(),
        to_node_id: RoadmapNodeId::parse(to).unwrap(),
    };
    let e1 = edge("e1", "a", "b");
    handle
        .execute(move |conn| add_roadmap_edge(conn, &e1))
        .unwrap();
    let e2 = edge("e2", "b", "c");
    handle
        .execute(move |conn| add_roadmap_edge(conn, &e2))
        .unwrap();

    let e3 = edge("e3", "c", "a");
    let err = handle
        .execute(move |conn| add_roadmap_edge(conn, &e3))
        .unwrap_err();
    assert!(matches!(err, StudyError::Cycle(_)), "{err:?}");

    let edges = handle
        .execute(move |conn| list_roadmap_edges(conn, &r1))
        .unwrap();
    assert_eq!(edges.len(), 2, "rejected cyclic edge must not be persisted");
}

#[test]
fn typed_sessions_dedupe_by_source_and_external_key() {
    let storage = Storage::open_in_memory().unwrap();
    let video = NewFocusSession {
        id: FocusSessionId::parse("mpv:2026-01-02:course1").unwrap(),
        legacy_id: Some("mpv:2026-01-02:course1".to_owned()),
        source: SessionSource::Video,
        label: "Course".to_owned(),
        focus_area_id: None,
        seconds: 900,
        ended_at: InstantUtc::parse_rfc3339("2026-01-02T15:00:00Z").unwrap(),
        local_date: day("2026-01-02"),
        external_key: Some("mpv:2026-01-02:course1".to_owned()),
    };
    let mut dupe = video.clone();
    storage
        .execute(move |conn| insert_focus_session(conn, &video))
        .unwrap();

    dupe.id = FocusSessionId::parse("different-id").unwrap();
    dupe.legacy_id = None;
    let err = storage
        .execute(move |conn| insert_focus_session(conn, &dupe))
        .unwrap_err();
    assert!(matches!(err, StudyError::Conflict(_)), "{err:?}");
}

#[test]
fn concurrent_submissions_are_serialized_by_the_worker() {
    let storage = Storage::open_in_memory().unwrap();
    let handle = storage.handle();
    let mut joins = Vec::new();
    for thread_id in 0..8_u32 {
        let handle = handle.clone();
        joins.push(std::thread::spawn(move || {
            for i in 0..25_u32 {
                let id = format!("session-{thread_id}-{i}");
                handle
                    .execute(move |conn| {
                        insert_focus_session(
                            conn,
                            &NewFocusSession {
                                id: FocusSessionId::parse(&id).unwrap(),
                                legacy_id: None,
                                source: SessionSource::Manual,
                                label: "Manual".to_owned(),
                                focus_area_id: None,
                                seconds: 60,
                                ended_at: InstantUtc::now(),
                                local_date: day("2026-01-02"),
                                external_key: None,
                            },
                        )
                    })
                    .unwrap();
            }
        }));
    }
    for join in joins {
        join.join().unwrap();
    }
    assert_eq!(handle.row_count("focus_sessions").unwrap(), 200);
    assert!(handle.health().unwrap().integrity_ok);
}

#[test]
fn submissions_after_close_fail_with_worker_stopped() {
    let storage = Storage::open_in_memory().unwrap();
    let handle = storage.handle();
    storage.close();
    let err = handle
        .execute(|_conn| Ok::<(), StudyError>(()))
        .unwrap_err();
    assert!(matches!(err, StudyError::WorkerStopped), "{err:?}");
}

#[test]
fn xdg_overrides_point_at_temp_directories_and_create_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut env: HashMap<String, OsString> = HashMap::new();
    for (key, sub) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_RUNTIME_DIR", "runtime"),
    ] {
        env.insert(key.to_owned(), root.join(sub).into_os_string());
    }
    let base = root.join("home");
    std::fs::create_dir_all(&base).unwrap();
    env.insert("HOME".to_owned(), base.into_os_string());

    let paths = XdgPaths::resolve_with(|key| env.get(key).cloned()).unwrap();
    assert_eq!(
        paths.database_path(),
        root.join("data/studia/studia.sqlite3")
    );
    assert_eq!(paths.config_dir(), root.join("config/studia"));
    assert_eq!(
        paths.runtime_dir(),
        Some(root.join("runtime/studia").as_path())
    );

    paths.ensure_directories().unwrap();
    for created in [
        &paths.config_dir(),
        &paths.data_dir(),
        &paths.cache_dir(),
        &paths.state_dir(),
    ] {
        assert!(created.is_dir(), "{} must be created", created.display());
    }
    assert!(Path::new(&paths.database_path()).parent().unwrap().is_dir());
}

#[test]
fn dst_spring_forward_session_lands_on_the_right_local_date() {
    // End-to-end public API check: an instant just after the 2026 US
    // spring-forward (03:30 EDT) belongs to Mar 8 local, and start-of-day
    // for Mar 8 is the EST midnight instant.
    let tz = studia::time::time_zone("America/New_York").unwrap();
    let instant = InstantUtc::parse_rfc3339("2026-03-08T07:30:00Z").unwrap();
    let local = LocalDate::from_instant(&instant, &tz);
    assert_eq!(local, day("2026-03-08"));
    assert_eq!(
        local.start_of_day(&tz).unwrap(),
        InstantUtc::parse_rfc3339("2026-03-08T05:00:00Z").unwrap()
    );

    let storage = Storage::open_in_memory().unwrap();
    storage
        .execute(move |conn| {
            insert_focus_session(
                conn,
                &NewFocusSession {
                    id: FocusSessionId::parse("dst-session").unwrap(),
                    legacy_id: None,
                    source: SessionSource::Focus,
                    label: "DST".to_owned(),
                    focus_area_id: None,
                    seconds: 1500,
                    ended_at: instant,
                    local_date: local,
                    external_key: None,
                },
            )
        })
        .unwrap();
    let stored: String = storage
        .execute(|conn| {
            Ok(conn.query_row(
                "SELECT local_date || '|' || ended_at FROM focus_sessions WHERE id = 'dst-session'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(stored, "2026-03-08|2026-03-08T07:30:00.000000000Z");
}

#[test]
fn schema_contains_expected_tables() {
    let storage = Storage::open_in_memory().unwrap();
    let tables = storage
        .execute(|conn| studia::storage::table_names(conn))
        .unwrap();
    for expected in [
        "habits",
        "habit_logs",
        "tasks",
        "focus_sessions",
        "focus_areas",
        "timer_preferences",
        "app_preferences",
        "library_roots",
        "courses",
        "lessons",
        "lesson_progress",
        "bookmarks",
        "links",
        "roadmaps",
        "roadmap_nodes",
        "roadmap_edges",
        "downloads",
        "last_playback",
        "course_watch_days",
        "probe_cache",
    ] {
        assert!(
            tables.iter().any(|t| t == expected),
            "missing table {expected}"
        );
    }
}
