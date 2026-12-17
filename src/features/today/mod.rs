//! Today feature: habits, habit streaks, and global tagged tasks.
//!
//! This module is headless (no GPUI). [`domain`] holds pure rules ported
//! from the legacy Study model; [`service`] applies them over the
//! existing SQLite storage worker and returns revisioned snapshots.
//!
//! # Decisions and limits
//!
//! - **New-input limits are enforced, never applied destructively.**
//!   Imported data is not capped or truncated. New creation commands
//!   refuse to exceed the legacy UI safety caps — 30 habits
//!   ([`domain::MAX_HABITS`]) and 200 global tasks
//!   ([`domain::MAX_TASKS`]) — with [`crate::StudyError::LimitReached`].
//!   Existing imported records above a cap remain readable, toggleable,
//!   editable, and deletable; deleting records frees room for new ones.
//! - **Validation replaces silent truncation for new input.** Habit
//!   names must be non-blank and at most 60 characters; task text must be
//!   non-blank and at most 140 characters after inline-tag removal; tags
//!   must normalize to 1–20 characters from `[a-z0-9_-]`. Violations are
//!   typed [`crate::StudyError::InvalidInput`] errors. Imported values
//!   longer than these limits are preserved and may be submitted
//!   unchanged on edit.
//! - **Dates and instants are explicit parameters.** Domain and service
//!   code never call the system clock; callers pass the local study day
//!   (`LocalDate`) and, for timestamped task commands, the UTC
//!   `InstantUtc`.
//! - **Streak semantics** match the source model exactly: consecutive
//!   completed local days ending today when today is complete, otherwise
//!   ending yesterday (cap 400 days). Created-date gating is available as
//!   [`domain::habit_expected_on`]; the service lists all habits and
//!   permits backfilling yesterday (matching the plugin, whose day stats
//!   count a completion before `created_date` via `max(total, done)`).
//! - **Task parsing** ports `parseTaskInput`: clean whitespace, remove
//!   the first inline `#tag` token (`(?:^|\s)#([A-Za-z0-9_-]{1,20})\b`),
//!   and let an explicit tag take precedence while still stripping the
//!   inline token. Tag filters and global rename/remove match stored tag
//!   text exactly so imported tags are never rewritten by normalization;
//!   only new tag input is strictly normalized/validated.
//! - **Ordering:** habits are appended (position max + 1); new tasks are
//!   prepended (legacy `unshift`, position min - 1). Task snapshots list
//!   open tasks before done tasks, preserving position order within each
//!   group.
//! - **Revision counter:** snapshots carry a monotonic revision that
//!   increments once per committed state-changing Today command. It is
//!   shared by clone handles of the service and starts at zero for a new
//!   service session; database contents persist independently.
//! - **Unicode note:** length checks and legacy normalization count
//!   Unicode scalar values (`chars()`), whereas JavaScript `.length` /
//!   `.substring` count UTF-16 code units; whitespace normalization uses
//!   Rust `char::is_whitespace()` rather than JavaScript `\s`. Behavior
//!   is identical for ASCII input and for matching whitespace classes;
//!   differences could only appear for unusual non-BMP characters or
//!   whitespace code points outside Unicode `White_Space`.

pub mod domain;
pub mod service;

pub use domain::{
    MAX_HABIT_NAME_CHARS, MAX_HABIT_STREAK_DAYS, MAX_HABITS, MAX_TAG_CHARS, MAX_TAG_INPUT_CHARS,
    MAX_TASK_RAW_CHARS, MAX_TASK_TEXT_CHARS, MAX_TASKS, ParsedTask, TaskInput, clean_tag,
    clean_text, habit_expected_on, habit_streak, normalize_new_tag, parse_new_task_input,
    parse_task_edit_input, parse_task_input, validate_habit_rename, validate_new_habit_name,
};
pub use service::{HabitView, TaskListSnapshot, TaskView, TodayService, TodaySnapshot};
