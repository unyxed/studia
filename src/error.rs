//! Typed application errors for the UI-independent core.
//!
//! UI code should map these to actionable, non-sensitive messages. Internal
//! details (SQL text, absolute legacy paths, secrets) must never be added to
//! messages that cross into reports or user-facing errors.

use std::path::PathBuf;

use thiserror::Error;

/// Every failure the core can return, as one typed enum.
#[derive(Debug, Error)]
pub enum StudyError {
    /// Caller supplied a value that violates a domain rule.
    #[error("invalid {field}: {reason}")]
    InvalidInput {
        /// Name of the offending field.
        field: &'static str,
        /// Human-readable explanation, without internal details.
        reason: String,
    },
    /// A referenced record does not exist.
    #[error("{entity} not found: {id}")]
    NotFound {
        /// Kind of record that was not found (e.g. `"roadmap node"`).
        entity: &'static str,
        /// Identifier that was looked up.
        id: String,
    },
    /// A uniqueness or state rule was violated.
    #[error("conflict: {0}")]
    Conflict(String),
    /// Creating a new record would exceed a documented safety cap.
    ///
    /// Existing records are never truncated or deleted to satisfy a cap;
    /// the limit applies only to new creations.
    #[error("cannot create {entity}: limit of {limit} reached")]
    LimitReached {
        /// Kind of record being created (for example `"habit"`).
        entity: &'static str,
        /// Maximum number of records allowed for new creations.
        limit: usize,
    },
    /// A foreign key referenced a record that does not exist.
    #[error("referenced record does not exist: {0}")]
    ForeignKeyViolation(String),
    /// A roadmap edge would introduce a cycle.
    #[error("roadmap cycle: {0}")]
    Cycle(String),
    /// An instant string could not be parsed.
    #[error("invalid timestamp: {0:?}")]
    InvalidTimestamp(String),
    /// A local-date string could not be parsed.
    #[error("invalid local date: {0:?}")]
    InvalidDate(String),
    /// No home directory is available for XDG fallback paths.
    #[error("no home directory could be determined for XDG fallback paths")]
    MissingHomeDirectory,
    /// A schema migration failed; the database was left at its prior version.
    #[error("migration to version {version} failed: {message}")]
    Migration {
        /// Schema version that failed to apply.
        version: u32,
        /// Failure detail.
        message: String,
    },
    /// The single storage worker thread is no longer running.
    #[error("storage worker is no longer running")]
    WorkerStopped,
    /// Filesystem failure, optionally tied to a Studia-owned path.
    #[error("io error: {source}")]
    Io {
        /// Studia-owned path involved, if any.
        path: Option<PathBuf>,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// SQLite failure that is not mapped to a more specific variant.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
}

impl StudyError {
    /// Build an [`StudyError::InvalidInput`] error.
    pub fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidInput {
            field,
            reason: reason.into(),
        }
    }

    /// Build a [`StudyError::NotFound`] error.
    pub fn not_found(entity: &'static str, id: impl Into<String>) -> Self {
        Self::NotFound {
            entity,
            id: id.into(),
        }
    }

    /// Build an [`StudyError::Io`] error tied to a path.
    pub fn io_at(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: Some(path.into()),
            source,
        }
    }
}

impl From<std::io::Error> for StudyError {
    fn from(source: std::io::Error) -> Self {
        Self::Io { path: None, source }
    }
}
