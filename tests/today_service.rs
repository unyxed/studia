//! Headless integration tests for the Phase 03 Today service and
//! repository additions. All databases live in temporary directories or
//! memory; no legacy paths are written.

use std::path::{Path, PathBuf};

use studia::StudyError;
use studia::domain::RoadmapNodeKind;
use studia::features::today::{
    MAX_HABIT_NAME_CHARS, MAX_HABITS, MAX_TAG_CHARS, MAX_TASK_TEXT_CHARS, MAX_TASKS,
    TaskListSnapshot, TodayService, TodaySnapshot,
};
use studia::ids::{CourseId, HabitId, RoadmapId, RoadmapNodeId, TaskId};
use studia::importer::{ImportOptions, import_legacy};
use studia::storage::Storage;
use studia::storage::repo::{self, NewHabit, NewRoadmap, NewRoadmapNode, NewTask, OwnerRef};
use studia::time::{InstantUtc, LocalDate};

fn day(text: &str) -> LocalDate {
    LocalDate::parse(text).unwrap()
}

fn instant(text: &str) -> InstantUtc {
    InstantUtc::parse_rfc3339(text).unwrap()
}

fn memory_service() -> (Storage, TodayService) {
    let storage = Storage::open_in_memory().unwrap();
    let service = TodayService::new(storage.handle());
    (storage, service)
}

fn task_id_by_text(snapshot: &TodaySnapshot, text: &str) -> TaskId {
    snapshot
        .tasks
        .iter()
        .find(|task| task.text == text)
        .unwrap_or_else(|| panic!("task {text:?} not found"))
        .id
        .clone()
}

/// Insert one course-, roadmap-, and stage-owned task, all tagged `work`
/// (the roadmap and stage tasks are completed; the course task is open).
fn seed_owned_tasks(storage: &Storage) -> Vec<TaskId> {
    let created = instant("2026-01-01T00:00:00Z");
    storage
        .execute(move |conn| {
            let tx = conn.transaction().map_err(StudyError::from)?;
            tx.execute(
                "INSERT INTO courses (id, title, position) VALUES ('c-owned', 'Owned Course', 0)",
                [],
            )?;
            let roadmap_id = RoadmapId::parse("r-owned")?;
            repo::create_roadmap(
                &tx,
                &NewRoadmap {
                    id: roadmap_id.clone(),
                    legacy_id: None,
                    title: "Owned Roadmap".to_owned(),
                    readily_tag: None,
                    position: 0,
                    view_preferences: None,
                },
            )?;
            let stage_id = RoadmapNodeId::parse("s-owned")?;
            repo::add_roadmap_node(
                &tx,
                &NewRoadmapNode {
                    id: stage_id.clone(),
                    legacy_id: None,
                    roadmap_id: roadmap_id.clone(),
                    kind: RoadmapNodeKind::Stage,
                    referenced_course_id: None,
                    title: "Owned Stage".to_owned(),
                    layout_x: None,
                    layout_y: None,
                    position: 0,
                },
            )?;
            let owned = [
                (
                    "owned-course-task",
                    OwnerRef::Course(CourseId::parse("c-owned")?),
                    "Owned course task",
                    false,
                ),
                (
                    "owned-roadmap-task",
                    OwnerRef::Roadmap(roadmap_id),
                    "Owned roadmap task",
                    true,
                ),
                (
                    "owned-stage-task",
                    OwnerRef::Stage(stage_id),
                    "Owned stage task",
                    true,
                ),
            ];
            for (index, (id, owner, text, done)) in owned.into_iter().enumerate() {
                repo::insert_task(
                    &tx,
                    &NewTask {
                        id: TaskId::parse(id)?,
                        legacy_id: None,
                        owner,
                        text: text.to_owned(),
                        tag: Some("work".to_owned()),
                        done,
                        created_at: created,
                        done_at: done.then_some(created),
                        position: i64::try_from(index).unwrap(),
                    },
                )?;
            }
            tx.commit().map_err(StudyError::from)
        })
        .unwrap();
    vec![
        TaskId::parse("owned-course-task").unwrap(),
        TaskId::parse("owned-roadmap-task").unwrap(),
        TaskId::parse("owned-stage-task").unwrap(),
    ]
}

#[test]
fn habit_lifecycle_streaks_revision_and_validation() {
    let (storage, service) = memory_service();
    let today = day("2026-01-03");
    let yesterday = day("2026-01-02");

    let initial = service.snapshot(today, today).unwrap();
    assert_eq!(initial.revision, 0);
    assert_eq!(initial.habits.len(), 0);
    assert_eq!(initial.tasks.len(), 0);

    // Creating cleans whitespace, uses a fresh UUID, and gates the
    // creation date to the explicit day passed by the caller.
    let created = service.create_habit("  Read\n daily  ", today).unwrap();
    assert_eq!(created.revision, 1);
    assert_eq!(created.view_date, today);
    let habit = &created.habits[0];
    assert_eq!(habit.name, "Read daily");
    assert_eq!(habit.created_date, today);
    assert!(!habit.done);
    assert_eq!(habit.streak, 0);
    assert_eq!(habit.id.as_str().len(), 36);
    assert!(uuid::Uuid::parse_str(habit.id.as_str()).is_ok());
    let habit_id = habit.id.clone();

    // Validation failures do not bump the revision or write rows.
    let err = service.create_habit("   ", today).unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "name", .. }),
        "{err:?}"
    );
    let too_long = "n".repeat(MAX_HABIT_NAME_CHARS + 1);
    let err = service.create_habit(&too_long, today).unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "name", .. }),
        "{err:?}"
    );
    assert_eq!(service.revision(), 1);

    // Toggling yesterday shows yesterday's state in the returned snapshot,
    // while the streak is evaluated as of today (today not done yet, so
    // the streak ends yesterday and is alive).
    let toggled_yesterday = service.toggle_habit(&habit_id, yesterday, today).unwrap();
    assert_eq!(toggled_yesterday.revision, 2);
    assert_eq!(toggled_yesterday.view_date, yesterday);
    assert!(toggled_yesterday.habits[0].done);
    assert_eq!(toggled_yesterday.habits[0].streak, 1);

    // Toggling today extends the streak through today.
    let toggled_today = service.toggle_habit(&habit_id, today, today).unwrap();
    assert_eq!(toggled_today.revision, 3);
    assert!(toggled_today.habits[0].done);
    assert_eq!(toggled_today.habits[0].streak, 2);

    // Untoggling today leaves yesterday's completion alive as a streak.
    let untoggled_today = service.toggle_habit(&habit_id, today, today).unwrap();
    assert_eq!(untoggled_today.revision, 4);
    assert!(!untoggled_today.habits[0].done);
    assert_eq!(untoggled_today.habits[0].streak, 1);

    // Today is now stale by two days: streak drops to zero.
    let later = service
        .snapshot(day("2026-01-05"), day("2026-01-05"))
        .unwrap();
    assert_eq!(later.habits[0].streak, 0);
    assert!(!later.habits[0].done);

    // Rename validation and no-op behavior.
    assert!(matches!(
        service
            .rename_habit(&habit_id, "  ", today, today)
            .unwrap_err(),
        StudyError::InvalidInput { field: "name", .. }
    ));
    let renamed = service
        .rename_habit(&habit_id, "Read more", today, today)
        .unwrap();
    assert_eq!(renamed.revision, 5);
    assert_eq!(renamed.habits[0].name, "Read more");
    let noop = service
        .rename_habit(&habit_id, "Read more", today, today)
        .unwrap();
    assert_eq!(noop.revision, 5);

    let err = service
        .rename_habit(&HabitId::parse("ghost").unwrap(), "X", today, today)
        .unwrap_err();
    assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");

    // Delete cascades habit logs in the SQLite schema.
    let deleted = service.delete_habit(&habit_id, today, today).unwrap();
    assert_eq!(deleted.revision, 6);
    assert_eq!(deleted.habits.len(), 0);
    assert_eq!(storage.handle().row_count("habit_logs").unwrap(), 0);
    let err = service.delete_habit(&habit_id, today, today).unwrap_err();
    assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    let err = service
        .toggle_habit(&HabitId::parse("ghost").unwrap(), today, today)
        .unwrap_err();
    assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
}

#[test]
fn habit_creation_limit_only_blocks_new_records() {
    let (storage, service) = memory_service();
    let today = day("2026-01-03");

    // Pre-populate at the cap directly (simulating imported rows).
    storage
        .execute(|conn| {
            let tx = conn.transaction().map_err(StudyError::from)?;
            for index in 0..MAX_HABITS {
                let position = i64::try_from(index).unwrap();
                repo::insert_habit(
                    &tx,
                    &NewHabit {
                        id: HabitId::new_uuid(),
                        legacy_id: None,
                        name: format!("Habit {index}"),
                        created_date: day("2026-01-01"),
                        position,
                        archived: false,
                    },
                )?;
            }
            tx.commit().map_err(StudyError::from)
        })
        .unwrap();

    let err = service.create_habit("One too many", today).unwrap_err();
    assert!(
        matches!(
            err,
            StudyError::LimitReached {
                entity: "habit",
                limit
            } if limit == MAX_HABITS
        ),
        "{err:?}"
    );
    assert_eq!(service.revision(), 0);

    // Deleting an existing habit frees room for a new one.
    let snapshot = service.snapshot(today, today).unwrap();
    let victim = snapshot.habits[0].id.clone();
    service.delete_habit(&victim, today, today).unwrap();
    let created = service.create_habit("Fresh habit", today).unwrap();
    assert_eq!(created.revision, 2);
    assert_eq!(created.habits.len(), MAX_HABITS);
    assert!(
        created
            .habits
            .iter()
            .any(|habit| habit.name == "Fresh habit")
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn task_lifecycle_tags_ordering_and_validation() {
    let (storage, service) = memory_service();
    let today = day("2026-01-03");
    let now = instant("2026-01-03T10:00:00Z");

    let first = service
        .create_task("Review PR #work", None, now, today)
        .unwrap();
    assert_eq!(first.revision, 1);
    assert_eq!(first.tasks.len(), 1);
    let task = &first.tasks[0];
    assert_eq!(task.text, "Review PR");
    assert_eq!(task.tag.as_deref(), Some("work"));
    assert!(!task.done);
    assert_eq!(task.created_at, now);
    assert_eq!(task.done_at, None);
    assert_eq!(task.id.as_str().len(), 36);
    assert!(uuid::Uuid::parse_str(task.id.as_str()).is_ok());
    let first_id = task.id.clone();

    // Explicit tag wins and inline tag is stripped; new tasks prepend.
    let second = service
        .create_task("Plain task #inline", Some("Home"), now, today)
        .unwrap();
    assert_eq!(second.revision, 2);
    let second_id = task_id_by_text(&second, "Plain task");
    assert_eq!(second.tasks[0].id, second_id);
    assert_eq!(second.tasks[0].tag.as_deref(), Some("home"));
    assert_eq!(second.tasks[1].id, first_id);
    assert_eq!(second.tags, vec!["home".to_owned(), "work".to_owned()]);

    // Validation errors are typed, non-destructive, and leave revision.
    let too_long = "a".repeat(MAX_TASK_TEXT_CHARS + 1);
    let err = service
        .create_task(&too_long, None, now, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "text", .. }),
        "{err:?}"
    );
    let err = service
        .create_task("Task", Some("bad!"), now, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "tag", .. }),
        "{err:?}"
    );
    let too_long_tag = "t".repeat(MAX_TAG_CHARS + 1);
    let err = service
        .create_task("Task", Some(&too_long_tag), now, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "tag", .. }),
        "{err:?}"
    );
    assert_eq!(service.revision(), 2);

    // Toggle done sets done_at and reorders open tasks before done.
    let done_at = instant("2026-01-03T11:00:00Z");
    let toggled = service
        .toggle_task(&first_id, done_at, today, today)
        .unwrap();
    assert_eq!(toggled.revision, 3);
    let done_task = toggled
        .tasks
        .iter()
        .find(|task| task.id == first_id)
        .unwrap();
    assert!(done_task.done);
    assert_eq!(done_task.done_at, Some(done_at));
    assert_eq!(toggled.tasks.last().unwrap().id, first_id);
    assert_eq!(toggled.tasks[0].id, second_id);

    // Toggling back clears done_at.
    let reopened = service
        .toggle_task(&first_id, instant("2026-01-03T12:00:00Z"), today, today)
        .unwrap();
    assert_eq!(reopened.revision, 4);
    let open_task = reopened
        .tasks
        .iter()
        .find(|task| task.id == first_id)
        .unwrap();
    assert!(!open_task.done);
    assert_eq!(open_task.done_at, None);

    // Edit text/tag with inline parsing and explicit precedence.
    let edited = service
        .edit_task(&first_id, "Review PR #deep", Some("Study"), today, today)
        .unwrap();
    assert_eq!(edited.revision, 5);
    let edited_task = edited
        .tasks
        .iter()
        .find(|task| task.id == first_id)
        .unwrap();
    assert_eq!(edited_task.text, "Review PR");
    assert_eq!(edited_task.tag.as_deref(), Some("study"));
    // No-op edit does not bump revision.
    let noop = service
        .edit_task(&first_id, "Review PR", Some("study"), today, today)
        .unwrap();
    assert_eq!(noop.revision, 5);
    let err = service
        .edit_task(&first_id, "   ", None, today, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "text", .. }),
        "{err:?}"
    );
    let err = service
        .edit_task(&TaskId::parse("ghost").unwrap(), "X", None, today, today)
        .unwrap_err();
    assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");

    // Tag filter/list query.
    let filtered = service.list_tasks(Some("study")).unwrap();
    let TaskListSnapshot {
        revision,
        tasks,
        tags,
    } = filtered;
    assert_eq!(revision, 5);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, first_id);
    assert_eq!(tags, vec!["home".to_owned(), "study".to_owned()]);
    assert_eq!(service.list_tasks(None).unwrap().tasks.len(), 2);

    // Global rename_tag normalizes/validates new tags and is exact on old.
    let err = service
        .rename_tag("study", "bad!", today, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "tag", .. }),
        "{err:?}"
    );
    let renamed_tag = service
        .rename_tag("study", "#Deep Work", today, today)
        .unwrap();
    assert_eq!(renamed_tag.revision, 6);
    assert_eq!(
        renamed_tag.tags,
        vec!["deep-work".to_owned(), "home".to_owned()]
    );
    let same = service
        .rename_tag("deep-work", "DEEP-WORK", today, today)
        .unwrap();
    assert_eq!(same.revision, 6);
    let missing = service
        .rename_tag("missing", "other", today, today)
        .unwrap();
    assert_eq!(missing.revision, 6);

    // Global remove_tag clears the tag on matching tasks for good.
    let removed = service.remove_tag("deep-work", today, today).unwrap();
    assert_eq!(removed.revision, 7);
    assert_eq!(removed.tags, vec!["home".to_owned()]);
    let task = removed
        .tasks
        .iter()
        .find(|task| task.id == first_id)
        .unwrap();
    assert_eq!(task.tag, None);
    let missing_remove = service.remove_tag("deep-work", today, today).unwrap();
    assert_eq!(missing_remove.revision, 7);

    // Clear completed removes only done tasks.
    service
        .toggle_task(&second_id, done_at, today, today)
        .unwrap();
    let cleared = service.clear_completed_tasks(today, today).unwrap();
    assert_eq!(cleared.tasks.len(), 1);
    assert_eq!(cleared.tasks[0].id, first_id);
    let cleared_again = service.clear_completed_tasks(today, today).unwrap();
    assert_eq!(cleared_again.revision, cleared.revision);

    // Delete task and double-delete error.
    let deleted = service.delete_task(&first_id, today, today).unwrap();
    assert_eq!(deleted.tasks.len(), 0);
    let err = service.delete_task(&first_id, today, today).unwrap_err();
    assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    let err = service
        .toggle_task(&TaskId::parse("ghost").unwrap(), now, today, today)
        .unwrap_err();
    assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    assert_eq!(storage.handle().row_count("tasks").unwrap(), 0);
}

#[test]
fn task_creation_limit_blocks_only_new_global_tasks() {
    let (storage, service) = memory_service();
    let today = day("2026-01-03");
    let created = instant("2026-01-01T00:00:00Z");
    let owned_ids = seed_owned_tasks(&storage);

    storage
        .execute(move |conn| {
            let tx = conn.transaction().map_err(StudyError::from)?;
            for index in 0..MAX_TASKS {
                let position = i64::try_from(index).unwrap();
                repo::insert_task(
                    &tx,
                    &NewTask {
                        id: TaskId::new_uuid(),
                        legacy_id: None,
                        owner: OwnerRef::Global,
                        text: format!("Task {index}"),
                        tag: Some("batch".to_owned()),
                        done: false,
                        created_at: created,
                        done_at: None,
                        position,
                    },
                )?;
            }
            tx.commit().map_err(StudyError::from)
        })
        .unwrap();

    // Owned tasks are excluded from the global cap count.
    assert_eq!(
        storage
            .execute(|conn| repo::count_global_tasks(conn))
            .unwrap(),
        i64::try_from(MAX_TASKS).unwrap()
    );
    assert_eq!(
        storage.handle().row_count("tasks").unwrap(),
        i64::try_from(MAX_TASKS + 3).unwrap()
    );

    let err = service
        .create_task("One too many", None, created, today)
        .unwrap_err();
    assert!(
        matches!(
            err,
            StudyError::LimitReached {
                entity: "task",
                limit
            } if limit == MAX_TASKS
        ),
        "{err:?}"
    );

    // Existing tasks remain fully usable and deleting frees a slot even
    // though owned task rows push the table total above the cap.
    let snapshot = service.snapshot(today, today).unwrap();
    assert_eq!(snapshot.tasks.len(), MAX_TASKS);
    assert!(
        owned_ids
            .iter()
            .all(|owned_id| snapshot.tasks.iter().all(|task| task.id != *owned_id))
    );
    let victim = snapshot.tasks[0].id.clone();
    let toggled = service.toggle_task(&victim, created, today, today).unwrap();
    assert_eq!(toggled.revision, 1);
    service.delete_task(&victim, today, today).unwrap();
    let created_snapshot = service
        .create_task("Fresh task", None, created, today)
        .unwrap();
    assert_eq!(created_snapshot.tasks.len(), MAX_TASKS);
    assert_eq!(created_snapshot.tasks[0].text, "Fresh task");
    assert_eq!(
        storage.handle().row_count("tasks").unwrap(),
        i64::try_from(MAX_TASKS + 3).unwrap()
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn today_task_commands_ignore_owned_tasks() {
    let (storage, service) = memory_service();
    let today = day("2026-01-03");
    let now = instant("2026-01-03T10:00:00Z");
    let owned_ids = seed_owned_tasks(&storage);

    // Listings and tag filters expose only global tasks.
    let created = service
        .create_task("Global #work", None, now, today)
        .unwrap();
    assert_eq!(created.tasks.len(), 1);
    let global_id = created.tasks[0].id.clone();
    assert_eq!(service.list_tasks(None).unwrap().tasks.len(), 1);
    let filtered = service.list_tasks(Some("work")).unwrap();
    assert_eq!(filtered.tasks.len(), 1);
    assert_eq!(filtered.tasks[0].id, global_id);
    assert!(
        owned_ids
            .iter()
            .all(|owned_id| created.tasks.iter().all(|task| task.id != *owned_id))
    );

    // Toggle/edit/delete through TodayService reject owned task IDs and
    // leave their rows untouched.
    for owned_id in &owned_ids {
        let err = service
            .toggle_task(owned_id, now, today, today)
            .unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
        let err = service
            .edit_task(owned_id, "Hacked", None, today, today)
            .unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
        let err = service.delete_task(owned_id, today, today).unwrap_err();
        assert!(matches!(err, StudyError::NotFound { .. }), "{err:?}");
    }
    assert_eq!(service.revision(), 1);
    let owned_summary: (i64, i64, i64) = storage
        .execute(|conn| {
            let total: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE owner_kind <> 'global'",
                [],
                |row| row.get(0),
            )?;
            let tagged: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE owner_kind <> 'global' AND tag = 'work'",
                [],
                |row| row.get(0),
            )?;
            let done: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tasks \
                 WHERE owner_kind <> 'global' AND done = 1 AND done_at IS NOT NULL",
                [],
                |row| row.get(0),
            )?;
            Ok((total, tagged, done))
        })
        .unwrap();
    assert_eq!(owned_summary, (3, 3, 2));
    let hacked: i64 = storage
        .execute(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE text = 'Hacked'",
                [],
                |row| row.get(0),
            )
            .map_err(StudyError::from)
        })
        .unwrap();
    assert_eq!(hacked, 0);

    // clear_completed removes only the completed global task.
    service.toggle_task(&global_id, now, today, today).unwrap();
    let cleared = service.clear_completed_tasks(today, today).unwrap();
    assert_eq!(cleared.tasks.len(), 0);
    assert_eq!(storage.handle().row_count("tasks").unwrap(), 3);
    let owned_done: i64 = storage
        .execute(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE owner_kind <> 'global' AND done = 1",
                [],
                |row| row.get(0),
            )
            .map_err(StudyError::from)
        })
        .unwrap();
    assert_eq!(owned_done, 2);

    // rename_tag/remove_tag mutate only global rows; owned tags stay work.
    let second = service
        .create_task("Second #work", None, now, today)
        .unwrap();
    let second_id = second.tasks[0].id.clone();
    let renamed = service.rename_tag("work", "job", today, today).unwrap();
    let renamed_second = renamed
        .tasks
        .iter()
        .find(|task| task.id == second_id)
        .unwrap();
    assert_eq!(renamed_second.tag.as_deref(), Some("job"));
    let owned_tagged: i64 = storage
        .execute(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE owner_kind <> 'global' AND tag = 'work'",
                [],
                |row| row.get(0),
            )
            .map_err(StudyError::from)
        })
        .unwrap();
    assert_eq!(owned_tagged, 3);

    let removed = service.remove_tag("job", today, today).unwrap();
    assert_eq!(
        removed
            .tasks
            .iter()
            .find(|task| task.id == second_id)
            .unwrap()
            .tag,
        None
    );
    // Removing the owned tag name also touches only global rows (none).
    service.remove_tag("work", today, today).unwrap();
    let owned_tagged_after: i64 = storage
        .execute(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM tasks WHERE owner_kind <> 'global' AND tag = 'work'",
                [],
                |row| row.get(0),
            )
            .map_err(StudyError::from)
        })
        .unwrap();
    assert_eq!(owned_tagged_after, 3);
    assert_eq!(
        storage
            .execute(|conn| repo::list_tasks_by_owner(conn, &OwnerRef::Global))
            .unwrap()
            .len(),
        1
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn unchanged_messy_whitespace_overlong_imported_values_save_without_rewrite() {
    let (storage, service) = memory_service();
    let today = day("2026-03-01");
    let created = instant("2026-02-01T00:00:00Z");
    let stored_name = format!("{}  \n\t {}", "A".repeat(35), "B".repeat(35));
    let stored_text = format!("{}  \n\t {}", "C".repeat(70), "D".repeat(75));
    let stored_tag = "g".repeat(MAX_TAG_CHARS + 5);
    let habit_id = HabitId::parse("messy-imported-habit").unwrap();
    let task_id = TaskId::parse("messy-imported-task").unwrap();
    let habit_id_for_db = habit_id.clone();
    let task_id_for_db = task_id.clone();
    let name_for_db = stored_name.clone();
    let text_for_db = stored_text.clone();
    let tag_for_db = stored_tag.clone();

    storage
        .execute(move |conn| {
            let tx = conn.transaction().map_err(StudyError::from)?;
            repo::insert_habit(
                &tx,
                &NewHabit {
                    id: habit_id_for_db,
                    legacy_id: None,
                    name: name_for_db,
                    created_date: today,
                    position: 0,
                    archived: false,
                },
            )?;
            repo::insert_task(
                &tx,
                &NewTask {
                    id: task_id_for_db,
                    legacy_id: None,
                    owner: OwnerRef::Global,
                    text: text_for_db,
                    tag: Some(tag_for_db),
                    done: false,
                    created_at: created,
                    done_at: None,
                    position: 0,
                },
            )?;
            tx.commit().map_err(StudyError::from)
        })
        .unwrap();

    let initial = service.snapshot(today, today).unwrap();
    assert_eq!(initial.habits[0].name, stored_name);
    assert_eq!(initial.tasks[0].text, stored_text);
    assert_eq!(initial.tasks[0].tag.as_deref(), Some(stored_tag.as_str()));

    // Submitting the imported messy-whitespace over-long values unchanged
    // is accepted as a no-op and does not rewrite the stored text.
    let habit_noop = service
        .rename_habit(&habit_id, &stored_name, today, today)
        .unwrap();
    assert_eq!(habit_noop.revision, 0);
    assert_eq!(habit_noop.habits[0].name, stored_name);
    let task_noop = service
        .edit_task(&task_id, &stored_text, Some(&stored_tag), today, today)
        .unwrap();
    assert_eq!(task_noop.revision, 0);
    assert_eq!(task_noop.tasks[0].text, stored_text);
    assert_eq!(task_noop.tasks[0].tag.as_deref(), Some(stored_tag.as_str()));

    let name_check = stored_name.clone();
    let habit_id_check = habit_id.clone();
    let stored_in_db: String = storage
        .execute(move |conn| {
            conn.query_row(
                "SELECT name FROM habits WHERE id = ?1",
                rusqlite::params![habit_id_check],
                |row| row.get(0),
            )
            .map_err(StudyError::from)
        })
        .unwrap();
    assert_eq!(stored_in_db, name_check);
    let text_check = stored_text.clone();
    let task_id_check = task_id.clone();
    let (task_text_db, task_tag_db): (String, Option<String>) = storage
        .execute(move |conn| {
            conn.query_row(
                "SELECT text, tag FROM tasks WHERE id = ?1",
                rusqlite::params![task_id_check],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(StudyError::from)
        })
        .unwrap();
    assert_eq!(task_text_db, text_check);
    assert_eq!(task_tag_db.as_deref(), Some(stored_tag.as_str()));

    // A genuinely changed over-long value is still a typed error and
    // leaves the imported record untouched.
    let changed_name = format!("{} {}", "E".repeat(40), "F".repeat(21));
    let err = service
        .rename_habit(&habit_id, &changed_name, today, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "name", .. }),
        "{err:?}"
    );
    let changed_text = format!("{} {}", "G".repeat(70), "H".repeat(76));
    let err = service
        .edit_task(&task_id, &changed_text, Some(&stored_tag), today, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::InvalidInput { field: "text", .. }),
        "{err:?}"
    );
    assert_eq!(service.revision(), 0);

    // Normal edits still work and bump the revision.
    let renamed = service
        .rename_habit(&habit_id, "Short habit", today, today)
        .unwrap();
    assert_eq!(renamed.revision, 1);
    assert_eq!(renamed.habits[0].name, "Short habit");
    let edited = service
        .edit_task(&task_id, "Short task", Some("home"), today, today)
        .unwrap();
    assert_eq!(edited.revision, 2);
    assert_eq!(edited.tasks[0].text, "Short task");
    assert_eq!(edited.tasks[0].tag.as_deref(), Some("home"));
}

#[test]
#[allow(clippy::too_many_lines)]
fn imported_over_limit_and_over_length_values_are_preserved() {
    let (storage, service) = memory_service();
    let today = day("2026-02-01");
    let created = instant("2026-01-01T00:00:00Z");
    let long_habit = "H".repeat(MAX_HABIT_NAME_CHARS + 15);
    let long_text = "T".repeat(MAX_TASK_TEXT_CHARS + 20);
    let long_tag = "g".repeat(MAX_TAG_CHARS + 10);
    let long_habit_for_insert = long_habit.clone();
    let long_text_for_insert = long_text.clone();
    let long_tag_for_insert = long_tag.clone();

    storage
        .execute(move |conn| {
            let tx = conn.transaction().map_err(StudyError::from)?;
            for index in 0..MAX_HABITS + 2 {
                let position = i64::try_from(index).unwrap();
                let name = if index == 0 {
                    long_habit_for_insert.clone()
                } else {
                    format!("Habit {index}")
                };
                repo::insert_habit(
                    &tx,
                    &NewHabit {
                        id: HabitId::parse(&format!("imported-h{index}"))?,
                        legacy_id: None,
                        name,
                        created_date: day("2026-01-01"),
                        position,
                        archived: false,
                    },
                )?;
            }
            for index in 0..=MAX_TASKS {
                let position = i64::try_from(index).unwrap();
                let done = index % 2 == 0;
                let text = if index == 0 {
                    long_text_for_insert.clone()
                } else {
                    format!("Task {index}")
                };
                let tag = if index == 0 {
                    Some(long_tag_for_insert.clone())
                } else {
                    Some(format!("tag{index}"))
                };
                repo::insert_task(
                    &tx,
                    &NewTask {
                        id: TaskId::parse(&format!("imported-t{index}"))?,
                        legacy_id: None,
                        owner: OwnerRef::Global,
                        text,
                        tag,
                        done,
                        created_at: created,
                        done_at: done.then_some(created),
                        position,
                    },
                )?;
            }
            tx.commit().map_err(StudyError::from)
        })
        .unwrap();

    let snapshot = service.snapshot(today, today).unwrap();
    assert_eq!(snapshot.habits.len(), MAX_HABITS + 2);
    assert_eq!(snapshot.tasks.len(), MAX_TASKS + 1);
    let long_habit_view = snapshot
        .habits
        .iter()
        .find(|habit| habit.name == long_habit)
        .expect("over-length imported habit preserved");
    assert_eq!(
        long_habit_view.name.chars().count(),
        long_habit.chars().count()
    );
    let long_task_view = snapshot
        .tasks
        .iter()
        .find(|task| task.text == long_text)
        .expect("over-length imported task preserved");
    assert_eq!(long_task_view.tag.as_deref(), Some(long_tag.as_str()));

    // New creations are refused while over the caps.
    let err = service.create_habit("New", today).unwrap_err();
    assert!(
        matches!(
            err,
            StudyError::LimitReached {
                entity: "habit",
                ..
            }
        ),
        "{err:?}"
    );
    let err = service
        .create_task("New", None, created, today)
        .unwrap_err();
    assert!(
        matches!(err, StudyError::LimitReached { entity: "task", .. }),
        "{err:?}"
    );

    // Existing records still toggle, edit unchanged, and delete.
    let toggled = service
        .toggle_habit(&long_habit_view.id, today, today)
        .unwrap();
    assert!(
        toggled
            .habits
            .iter()
            .any(|habit| habit.id == long_habit_view.id && habit.done)
    );
    let task_id = long_task_view.id.clone();
    let unchanged = service
        .edit_task(&task_id, &long_text, Some(&long_tag), today, today)
        .unwrap();
    assert_eq!(unchanged.revision, 1);
    let edited = service
        .edit_task(&task_id, "Shortened", None, today, today)
        .unwrap();
    assert_eq!(edited.revision, 2);
    assert_eq!(
        edited
            .tasks
            .iter()
            .find(|task| task.id == task_id)
            .unwrap()
            .text,
        "Shortened"
    );
    let toggled_task = service
        .toggle_task(&task_id, created, today, today)
        .unwrap();
    assert_eq!(toggled_task.revision, 3);
    service.delete_task(&task_id, today, today).unwrap();
    service
        .delete_habit(&long_habit_view.id, today, today)
        .unwrap();
}

#[test]
#[allow(clippy::too_many_lines)]
fn service_reads_full_install_imported_fixture_data() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = manifest_dir
        .join("tests")
        .join("fixtures")
        .join("study-v1")
        .join("full-install");
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("studia.sqlite3");
    let options = ImportOptions {
        source_root: fixture,
        dest_db: Some(dest.clone()),
        dry_run: false,
        report_path: None,
    };
    let report = import_legacy(&options).unwrap_or_else(|error| {
        panic!(
            "fixture import failed: {} ({:?})",
            error.message, error.report
        )
    });
    assert_eq!(report.count("habits"), 2);
    assert_eq!(report.count("tasks"), 3);

    let storage = Storage::open(&dest).unwrap();
    let service = TodayService::new(storage.handle());
    let today = day("2026-01-03");
    let snapshot = service.snapshot(today, today).unwrap();
    assert_eq!(snapshot.revision, 0);
    assert_eq!(snapshot.habits.len(), 2);

    let read = snapshot
        .habits
        .iter()
        .find(|habit| habit.id.as_str() == "h_read")
        .unwrap();
    assert_eq!(read.name, "Read 20 minutes");
    assert_eq!(read.created_date, day("2026-01-01"));
    assert!(read.done);
    assert_eq!(read.streak, 3);

    let stretch = snapshot
        .habits
        .iter()
        .find(|habit| habit.id.as_str() == "h_stretch")
        .unwrap();
    assert_eq!(stretch.name, "Morning stretch");
    assert_eq!(stretch.created_date, day("2026-01-02"));
    assert!(!stretch.done);
    // Today not done, yesterday done: streak stays alive at 1.
    assert_eq!(stretch.streak, 1);

    // Created-date gating helper: stretch was created Jan 2.
    assert!(!studia::features::today::habit_expected_on(
        stretch.created_date,
        day("2026-01-01")
    ));

    // Viewing yesterday shows yesterday's completions while streaks are
    // still evaluated as of today.
    let yesterday = service.snapshot(day("2026-01-02"), today).unwrap();
    let stretch_yesterday = yesterday
        .habits
        .iter()
        .find(|habit| habit.id.as_str() == "h_stretch")
        .unwrap();
    assert!(stretch_yesterday.done);
    assert_eq!(stretch_yesterday.streak, 1);

    // Imported global tasks: epoch-ms createdAt preserved, open first then
    // done, tags sorted, and filter works.
    assert_eq!(snapshot.tasks.len(), 3);
    let ids: Vec<&str> = snapshot.tasks.iter().map(|task| task.id.as_str()).collect();
    assert_eq!(ids, vec!["t_0001", "t_0003", "t_0002"]);
    let t1 = &snapshot.tasks[0];
    assert_eq!(t1.text, "Read chapter #study");
    assert_eq!(t1.tag.as_deref(), Some("study"));
    assert_eq!(
        t1.created_at,
        InstantUtc::from_epoch_millis(1_767_268_800_000).unwrap()
    );
    assert!(!t1.done);
    assert_eq!(t1.done_at, None);
    let t2 = snapshot
        .tasks
        .iter()
        .find(|task| task.id.as_str() == "t_0002")
        .unwrap();
    assert_eq!(t2.text, "Stretch #health");
    assert_eq!(t2.tag.as_deref(), Some("health"));
    assert!(t2.done);
    assert_eq!(t2.done_at, None);
    assert_eq!(
        t2.created_at,
        InstantUtc::from_epoch_millis(1_767_355_200_000).unwrap()
    );
    let t3 = snapshot
        .tasks
        .iter()
        .find(|task| task.id.as_str() == "t_0003")
        .unwrap();
    assert_eq!(t3.tag, None);
    assert_eq!(snapshot.tags, vec!["health".to_owned(), "study".to_owned()]);
    let filtered = service.list_tasks(Some("study")).unwrap();
    assert_eq!(filtered.tasks.len(), 1);
    assert_eq!(filtered.tasks[0].id.as_str(), "t_0001");

    // Mutations work on imported rows and new tasks prepend as UUIDs.
    let created = service
        .create_task(
            "Fresh task #study",
            None,
            instant("2026-01-04T09:00:00Z"),
            today,
        )
        .unwrap();
    assert_eq!(created.revision, 1);
    assert_eq!(created.tasks.len(), 4);
    assert_eq!(created.tasks[0].text, "Fresh task");
    assert_eq!(created.tasks[0].tag.as_deref(), Some("study"));
    assert!(uuid::Uuid::parse_str(created.tasks[0].id.as_str()).is_ok());

    // Toggling imported done task clears done_at; toggling again sets it.
    let t2_id = TaskId::parse("t_0002").unwrap();
    let reopened = service
        .toggle_task(&t2_id, instant("2026-01-04T10:00:00Z"), today, today)
        .unwrap();
    let t2_reopened = reopened.tasks.iter().find(|task| task.id == t2_id).unwrap();
    assert!(!t2_reopened.done);
    assert_eq!(t2_reopened.done_at, None);
    let redone_at = instant("2026-01-04T11:00:00Z");
    let redone = service
        .toggle_task(&t2_id, redone_at, today, today)
        .unwrap();
    let t2_redone = redone.tasks.iter().find(|task| task.id == t2_id).unwrap();
    assert!(t2_redone.done);
    assert_eq!(t2_redone.done_at, Some(redone_at));

    // Habit rename/delete on imported rows; delete removes logs.
    let h_stretch = HabitId::parse("h_stretch").unwrap();
    let renamed = service
        .rename_habit(&h_stretch, "Stretch", day("2026-01-02"), today)
        .unwrap();
    assert!(
        renamed
            .habits
            .iter()
            .any(|habit| habit.id == h_stretch && habit.name == "Stretch")
    );
    let before_logs = storage.handle().row_count("habit_logs").unwrap();
    assert_eq!(before_logs, 4);
    service
        .delete_habit(&h_stretch, day("2026-01-02"), today)
        .unwrap();
    // h_stretch had one mark; foreign-key cascade removes only that mark.
    assert_eq!(storage.handle().row_count("habit_logs").unwrap(), 3);
}

#[test]
fn service_persists_across_restart_and_revision_is_session_local() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("studia.sqlite3");
    let today = day("2026-01-03");
    let now = instant("2026-01-03T10:00:00Z");
    {
        let storage = Storage::open(&path).unwrap();
        let service = TodayService::new(storage.handle());
        service.create_habit("Read", today).unwrap();
        service.create_task("Task #home", None, now, today).unwrap();
        assert_eq!(service.revision(), 2);
        storage.close();
    }
    let storage = Storage::open(&path).unwrap();
    let service = TodayService::new(storage.handle());
    let snapshot = service.snapshot(today, today).unwrap();
    assert_eq!(snapshot.revision, 0);
    assert_eq!(snapshot.habits.len(), 1);
    assert_eq!(snapshot.habits[0].name, "Read");
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(snapshot.tasks[0].tag.as_deref(), Some("home"));
}
