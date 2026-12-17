//! Storage-backed Today service.
//!
//! Every command runs inside one SQLite transaction on the storage
//! worker and returns a typed [`TodaySnapshot`] carrying the aggregate
//! revision. Dates and instants are always explicit parameters; the
//! service never reads the system clock.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::Connection;

use crate::error::StudyError;
use crate::features::today::domain::{
    MAX_HABIT_STREAK_DAYS, MAX_HABITS, MAX_TASKS, clean_text, habit_streak, normalize_new_tag,
    parse_new_task_input, parse_task_edit_input, validate_habit_rename, validate_new_habit_name,
};
use crate::ids::{HabitId, TaskId};
use crate::storage::StorageHandle;
use crate::storage::repo::{self, NewHabit, NewTask, OwnerRef, TaskRecord};
use crate::time::{InstantUtc, LocalDate};

/// A habit row projected for the Today view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HabitView {
    /// Habit identifier (legacy text or fresh UUID).
    pub id: HabitId,
    /// Display name.
    pub name: String,
    /// Local date the habit was created.
    pub created_date: LocalDate,
    /// Whether the habit is completed on the snapshot's `view_date`.
    pub done: bool,
    /// Consecutive completion streak as of the snapshot's `today`.
    pub streak: u32,
}

/// A global task projected for the Today view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskView {
    /// Task identifier.
    pub id: TaskId,
    /// Task text.
    pub text: String,
    /// Optional normalized/imported tag without `#`.
    pub tag: Option<String>,
    /// Completion flag.
    pub done: bool,
    /// Creation instant.
    pub created_at: InstantUtc,
    /// Completion instant, when recorded.
    pub done_at: Option<InstantUtc>,
}

/// Complete Today aggregate snapshot. Tasks are ordered open first then
/// done, each group preserving stored position order (newest first for
/// newly created tasks).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TodaySnapshot {
    /// Monotonically increasing revision for successful state changes.
    pub revision: u64,
    /// Local date whose habit completion state is shown.
    pub view_date: LocalDate,
    /// Local date used to evaluate streaks.
    pub today: LocalDate,
    /// All habits in position order.
    pub habits: Vec<HabitView>,
    /// Global tasks (open first, then done).
    pub tasks: Vec<TaskView>,
    /// Unique non-empty tags across all global tasks, sorted ascending.
    pub tags: Vec<String>,
}

/// Snapshot returned by [`TodayService::list_tasks`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskListSnapshot {
    /// Revision of the Today aggregate at read time.
    pub revision: u64,
    /// Global tasks matching the optional exact tag filter, open first
    /// then done.
    pub tasks: Vec<TaskView>,
    /// Unique non-empty tags across all global tasks (not just filtered).
    pub tags: Vec<String>,
}

/// Headless Today commands/queries over a [`StorageHandle`].
///
/// Clones share the same revision counter. The counter starts at zero
/// for a new service instance and increments once per committed
/// state-changing command; snapshots persist data across restart but
/// revision is in-memory for the feature service session.
#[derive(Clone)]
pub struct TodayService {
    storage: StorageHandle,
    revision: Arc<AtomicU64>,
}

impl TodayService {
    /// Create a service using the given storage worker handle.
    #[must_use]
    pub fn new(storage: StorageHandle) -> Self {
        Self {
            storage,
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Current aggregate revision.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    /// Load a typed Today snapshot for `view_date`, evaluating streaks
    /// as of `today`.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError`] from storage/query failures or date range
    /// arithmetic.
    pub fn snapshot(
        &self,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let revision = Arc::clone(&self.revision);
        self.storage.execute(move |conn| {
            let rev = revision.load(Ordering::SeqCst);
            load_snapshot(conn, view_date, today, rev)
        })
    }

    /// List global tasks, optionally filtered by exact stored tag.
    /// `None` returns all tasks; tags are always the full available set.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError`] from storage/query failures.
    pub fn list_tasks(&self, tag_filter: Option<&str>) -> Result<TaskListSnapshot, StudyError> {
        let filter = tag_filter.map(ToOwned::to_owned);
        let revision = Arc::clone(&self.revision);
        self.storage.execute(move |conn| {
            let rev = revision.load(Ordering::SeqCst);
            let records = repo::list_global_tasks(conn)?;
            let all = build_task_views(records);
            let tags = collect_tags(&all);
            let tasks = match filter.as_deref() {
                Some(tag) => all
                    .into_iter()
                    .filter(|task| task.tag.as_deref() == Some(tag))
                    .collect(),
                None => all,
            };
            Ok(TaskListSnapshot {
                revision: rev,
                tasks,
                tags,
            })
        })
    }

    /// Create a habit with a fresh UUID id and `created_date = today`.
    /// Refuses new creations once 30 habits exist.
    ///
    /// # Errors
    ///
    /// [`StudyError::InvalidInput`] for blank or over-long names;
    /// [`StudyError::LimitReached`] when 30 habits already exist;
    /// storage failures.
    pub fn create_habit(&self, name: &str, today: LocalDate) -> Result<TodaySnapshot, StudyError> {
        let name = validate_new_habit_name(name)?;
        self.mutate(today, today, move |conn| {
            if count_at_limit(repo::count_habits(conn)?, MAX_HABITS) {
                return Err(StudyError::LimitReached {
                    entity: "habit",
                    limit: MAX_HABITS,
                });
            }
            let position = repo::next_habit_position(conn)?;
            let habit = NewHabit {
                id: HabitId::new_uuid(),
                legacy_id: None,
                name,
                created_date: today,
                position,
                archived: false,
            };
            repo::insert_habit(conn, &habit)?;
            Ok(true)
        })
    }

    /// Rename a habit. A longer imported name is accepted only when
    /// submitted unchanged.
    ///
    /// # Errors
    ///
    /// [`StudyError::InvalidInput`] for blank/over-long names;
    /// [`StudyError::NotFound`] for an unknown habit; storage failures.
    pub fn rename_habit(
        &self,
        habit_id: &HabitId,
        name: &str,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let habit_id = habit_id.clone();
        let raw_name = name.to_owned();
        self.mutate(view_date, today, move |conn| {
            let existing = repo::get_habit(conn, &habit_id)?
                .ok_or_else(|| StudyError::not_found("habit", habit_id.as_str()))?;
            let name = validate_habit_rename(&raw_name, &existing.name)?;
            // A whitespace-only difference from an imported/stored name
            // is treated as unchanged, preserving the stored text.
            if name == existing.name || name == clean_text(&existing.name, None) {
                return Ok(false);
            }
            repo::rename_habit(conn, &habit_id, &name)?;
            Ok(true)
        })
    }

    /// Delete a habit; its completion logs cascade in the database.
    ///
    /// # Errors
    ///
    /// [`StudyError::NotFound`] for an unknown habit; storage failures.
    pub fn delete_habit(
        &self,
        habit_id: &HabitId,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let habit_id = habit_id.clone();
        self.mutate(view_date, today, move |conn| {
            repo::delete_habit(conn, &habit_id)?;
            Ok(true)
        })
    }

    /// Toggle a habit completion on `date` (Today or Yesterday). The
    /// returned snapshot uses `date` as `view_date` and `today` for streak
    /// evaluation.
    ///
    /// # Errors
    ///
    /// [`StudyError::NotFound`] for an unknown habit; storage failures.
    pub fn toggle_habit(
        &self,
        habit_id: &HabitId,
        date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let habit_id = habit_id.clone();
        self.mutate(date, today, move |conn| {
            if repo::get_habit(conn, &habit_id)?.is_none() {
                return Err(StudyError::not_found("habit", habit_id.as_str()));
            }
            repo::toggle_habit_log(conn, &habit_id, date)?;
            Ok(true)
        })
    }

    /// Create a global task from raw input. New tasks are placed at the
    /// front of the list (legacy `unshift` ordering). Refuses new
    /// creations once 200 global tasks exist.
    ///
    /// # Errors
    ///
    /// [`StudyError::InvalidInput`] for invalid text/tag input;
    /// [`StudyError::LimitReached`] when 200 global tasks exist; storage
    /// failures.
    pub fn create_task(
        &self,
        raw_text: &str,
        explicit_tag: Option<&str>,
        now: InstantUtc,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let input = parse_new_task_input(raw_text, explicit_tag)?;
        self.mutate(today, today, move |conn| {
            if count_at_limit(repo::count_global_tasks(conn)?, MAX_TASKS) {
                return Err(StudyError::LimitReached {
                    entity: "task",
                    limit: MAX_TASKS,
                });
            }
            let position = repo::next_global_task_position(conn)?;
            let task = NewTask {
                id: TaskId::new_uuid(),
                legacy_id: None,
                owner: OwnerRef::Global,
                text: input.text,
                tag: input.tag,
                done: false,
                created_at: now,
                done_at: None,
                position,
            };
            repo::insert_task(conn, &task)?;
            Ok(true)
        })
    }

    /// Edit a global task's text and/or tag using the same inline-tag
    /// parsing as creation. Unchanged imported values longer than the
    /// new-input caps are preserved.
    ///
    /// # Errors
    ///
    /// [`StudyError::InvalidInput`] for invalid text/tag input;
    /// [`StudyError::NotFound`] for an unknown global task; storage
    /// failures.
    pub fn edit_task(
        &self,
        task_id: &TaskId,
        raw_text: &str,
        explicit_tag: Option<&str>,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let task_id = task_id.clone();
        let raw_text = raw_text.to_owned();
        let explicit_tag = explicit_tag.map(ToOwned::to_owned);
        self.mutate(view_date, today, move |conn| {
            let existing = repo::get_global_task(conn, &task_id)?
                .ok_or_else(|| StudyError::not_found("task", task_id.as_str()))?;
            let input = parse_task_edit_input(
                &raw_text,
                explicit_tag.as_deref(),
                &existing.text,
                existing.tag.as_deref(),
            )?;
            let text_unchanged =
                input.text == existing.text || input.text == clean_text(&existing.text, None);
            if text_unchanged && input.tag == existing.tag {
                return Ok(false);
            }
            repo::update_global_task(conn, &task_id, &input.text, input.tag.as_deref())?;
            Ok(true)
        })
    }

    /// Toggle completion of a global task. Completing sets `done_at` to
    /// `now`; reopening clears `done_at`.
    ///
    /// # Errors
    ///
    /// [`StudyError::NotFound`] for an unknown global task; storage
    /// failures.
    pub fn toggle_task(
        &self,
        task_id: &TaskId,
        now: InstantUtc,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let task_id = task_id.clone();
        self.mutate(view_date, today, move |conn| {
            let existing = repo::get_global_task(conn, &task_id)?
                .ok_or_else(|| StudyError::not_found("task", task_id.as_str()))?;
            if existing.done {
                repo::set_global_task_done(conn, &task_id, false, None)?;
            } else {
                repo::set_global_task_done(conn, &task_id, true, Some(now))?;
            }
            Ok(true)
        })
    }

    /// Delete a global task.
    ///
    /// # Errors
    ///
    /// [`StudyError::NotFound`] for an unknown global task; storage
    /// failures.
    pub fn delete_task(
        &self,
        task_id: &TaskId,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        let task_id = task_id.clone();
        self.mutate(view_date, today, move |conn| {
            repo::delete_global_task(conn, &task_id)?;
            Ok(true)
        })
    }

    /// Delete all completed global tasks (no-op when none are done).
    ///
    /// # Errors
    ///
    /// Returns [`StudyError`] from storage failures.
    pub fn clear_completed_tasks(
        &self,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        self.mutate(view_date, today, move |conn| {
            let removed = repo::clear_completed_global_tasks(conn)?;
            Ok(removed > 0)
        })
    }

    /// Rename a tag across all global tasks (`old_tag` is matched exactly
    /// against stored tag text; the new tag is strictly validated and
    /// normalized).
    ///
    /// # Errors
    ///
    /// [`StudyError::InvalidInput`] for blank old/new tags or an invalid
    /// new tag; storage failures.
    pub fn rename_tag(
        &self,
        old_tag: &str,
        new_raw_tag: &str,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        if old_tag.trim().is_empty() {
            return Err(StudyError::invalid("tag", "must not be blank"));
        }
        let new_tag = normalize_new_tag(new_raw_tag)?
            .ok_or_else(|| StudyError::invalid("tag", "must not be blank"))?;
        if old_tag == new_tag {
            return self.snapshot(view_date, today);
        }
        let old_tag = old_tag.to_owned();
        self.mutate(view_date, today, move |conn| {
            let updated = repo::rename_global_task_tag(conn, &old_tag, &new_tag)?;
            Ok(updated > 0)
        })
    }

    /// Remove a tag from all global tasks (sets it to NULL). `tag` is
    /// matched exactly against stored tag text.
    ///
    /// # Errors
    ///
    /// [`StudyError::InvalidInput`] for a blank tag; storage failures.
    pub fn remove_tag(
        &self,
        tag: &str,
        view_date: LocalDate,
        today: LocalDate,
    ) -> Result<TodaySnapshot, StudyError> {
        if tag.trim().is_empty() {
            return Err(StudyError::invalid("tag", "must not be blank"));
        }
        let tag = tag.to_owned();
        self.mutate(view_date, today, move |conn| {
            let updated = repo::remove_global_task_tag(conn, &tag)?;
            Ok(updated > 0)
        })
    }

    fn mutate<F>(
        &self,
        view_date: LocalDate,
        today: LocalDate,
        apply: F,
    ) -> Result<TodaySnapshot, StudyError>
    where
        F: FnOnce(&Connection) -> Result<bool, StudyError> + Send + 'static,
    {
        let revision = Arc::clone(&self.revision);
        self.storage.execute(move |conn| {
            let tx = conn.transaction().map_err(StudyError::from)?;
            let changed = apply(&tx)?;
            tx.commit().map_err(StudyError::from)?;
            let rev = if changed {
                revision.fetch_add(1, Ordering::SeqCst).saturating_add(1)
            } else {
                revision.load(Ordering::SeqCst)
            };
            load_snapshot(conn, view_date, today, rev)
        })
    }
}

fn count_at_limit(count: i64, limit: usize) -> bool {
    i64::try_from(limit).is_ok_and(|limit| count >= limit)
}

fn task_view(record: TaskRecord) -> TaskView {
    TaskView {
        id: record.id,
        text: record.text,
        tag: record.tag,
        done: record.done,
        created_at: record.created_at,
        done_at: record.done_at,
    }
}

fn build_task_views(records: Vec<TaskRecord>) -> Vec<TaskView> {
    let mut open = Vec::new();
    let mut done = Vec::new();
    for record in records {
        let view = task_view(record);
        if view.done {
            done.push(view);
        } else {
            open.push(view);
        }
    }
    open.extend(done);
    open
}

fn collect_tags(tasks: &[TaskView]) -> Vec<String> {
    let mut tags: Vec<String> = tasks
        .iter()
        .filter_map(|task| task.tag.clone())
        .filter(|tag| !tag.is_empty())
        .collect();
    tags.sort();
    tags.dedup();
    tags
}

fn load_snapshot(
    conn: &Connection,
    view_date: LocalDate,
    today: LocalDate,
    revision: u64,
) -> Result<TodaySnapshot, StudyError> {
    let habit_records = repo::list_habits(conn)?;
    let done_on_view: HashSet<HabitId> = repo::list_habit_logs_on(conn, view_date)?
        .into_iter()
        .collect();
    let start = today.add_days(-i64::from(MAX_HABIT_STREAK_DAYS))?;
    let mut logs_by_habit: HashMap<HabitId, BTreeSet<LocalDate>> = HashMap::new();
    for log in repo::list_habit_logs_between(conn, start, today)? {
        logs_by_habit
            .entry(log.habit_id)
            .or_default()
            .insert(log.local_date);
    }
    let empty = BTreeSet::new();
    let mut habits = Vec::with_capacity(habit_records.len());
    for record in habit_records {
        let dates = logs_by_habit.get(&record.id).unwrap_or(&empty);
        let streak = habit_streak(dates, today)?;
        habits.push(HabitView {
            done: done_on_view.contains(&record.id),
            id: record.id,
            name: record.name,
            created_date: record.created_date,
            streak,
        });
    }
    let tasks = build_task_views(repo::list_global_tasks(conn)?);
    let tags = collect_tags(&tasks);
    Ok(TodaySnapshot {
        revision,
        view_date,
        today,
        habits,
        tasks,
        tags,
    })
}
