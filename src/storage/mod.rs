//! SQLite storage: one connection-owning worker thread, ordered
//! migrations with pre-migration backups, and a health check.
//!
//! The `Connection` is created on the calling thread, migrated, and then
//! moved into a dedicated worker thread that owns it exclusively. Other
//! threads (including GPUI) never touch the connection; they submit
//! closures through [`StorageHandle::execute`] and receive typed results.
//! Closures run sequentially on the worker, so multi-statement commands
//! that open a transaction are atomic with respect to all other commands.
//!
//! Connection invariants, applied on every open:
//! - WAL journal mode (durable file databases),
//! - foreign keys enforced,
//! - 5 second busy timeout,
//! - `NORMAL` synchronous mode (safe under WAL).
//!
//! Migrations live in `migrations/NNNN_name.sql`, embedded with
//! `include_str!`, applied in ascending `user_version` order, each in its
//! own transaction. Before upgrading a non-empty database, a consistent
//! backup is written next to the database file via the SQLite backup API.

pub mod repo;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;

use rusqlite::Connection;

use crate::error::StudyError;

/// Busy timeout applied to every connection, in milliseconds.
pub const BUSY_TIMEOUT_MS: i32 = 5_000;

/// One immutable, ordered schema migration.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    /// Schema version this migration upgrades the database to.
    pub version: u32,
    /// Short name, used in diagnostics.
    pub name: &'static str,
    /// SQL applied inside a transaction. Must not contain its own
    /// `BEGIN`/`COMMIT` or pragma-only statements such as `journal_mode`.
    pub sql: &'static str,
}

/// All shipped migrations, in ascending version order. Never edit a
/// migration after release; add a new `NNNN_name.sql` instead.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_schema",
        sql: include_str!("../../migrations/0001_initial_schema.sql"),
    },
    Migration {
        version: 2,
        name: "import_support_and_timestamp_guards",
        sql: include_str!("../../migrations/0002_import_support_and_timestamp_guards.sql"),
    },
];

/// Result of a [`run_migrations`] call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MigrationOutcome {
    /// `user_version` before migration.
    pub from_version: u32,
    /// `user_version` after migration.
    pub to_version: u32,
    /// Backup written before upgrading, when one was needed.
    pub backup_path: Option<PathBuf>,
}

/// Snapshot of database health invariants, from [`health_check`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HealthReport {
    /// Current schema `user_version`.
    pub schema_version: u32,
    /// Journal mode (`"wal"` for file databases).
    pub journal_mode: String,
    /// Whether foreign-key enforcement is on.
    pub foreign_keys_enabled: bool,
    /// Busy timeout in milliseconds.
    pub busy_timeout_ms: i32,
    /// Whether `PRAGMA integrity_check` returned `ok`.
    pub integrity_ok: bool,
}

/// Apply the connection invariants every Studia database needs.
///
/// # Errors
///
/// Returns [`StudyError::Database`] on pragma failure.
pub fn configure_connection(conn: &Connection) -> Result<(), StudyError> {
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.busy_timeout(std::time::Duration::from_millis(
        u64::try_from(BUSY_TIMEOUT_MS).unwrap_or(0),
    ))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(())
}

/// Read the current schema version (`PRAGMA user_version`).
///
/// # Errors
///
/// Returns [`StudyError::Database`] on pragma failure, or
/// [`StudyError::Migration`] if the stored version is negative.
pub fn schema_version(conn: &Connection) -> Result<u32, StudyError> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    u32::try_from(version).map_err(|_| StudyError::Migration {
        version: 0,
        message: format!("negative user_version {version}"),
    })
}

/// Run pending migrations up to the highest version in `migrations`.
///
/// Before upgrading a non-empty database (any existing table), a backup
/// is created in `backup_dir` when `Some`. Fresh databases need no backup:
/// there is no user data to lose, and the marker-table case (a version-0
/// file that already holds tables) is backed up like any other upgrade.
///
/// # Errors
///
/// Returns [`StudyError::Migration`] when a migration fails (its
/// transaction is rolled back, leaving the prior version usable), when
/// the migration list is not strictly ascending, or when the database is
/// newer than this build knows how to migrate.
pub fn run_migrations(
    conn: &mut Connection,
    migrations: &[Migration],
    backup_dir: Option<&Path>,
) -> Result<MigrationOutcome, StudyError> {
    validate_migration_list(migrations)?;
    let target = migrations.last().map_or(0, |m| m.version);
    let current = schema_version(conn)?;
    if current > target {
        return Err(StudyError::Migration {
            version: current,
            message: format!(
                "database schema version {current} is newer than this build supports ({target})"
            ),
        });
    }

    let mut backup_path = None;
    if current < target
        && let Some(dir) = backup_dir
        && database_has_tables(conn)?
    {
        backup_path = Some(write_pre_migration_backup(conn, dir, current, target)?);
    }

    for migration in migrations.iter().filter(|m| m.version > current) {
        apply_migration(conn, migration)?;
    }

    Ok(MigrationOutcome {
        from_version: current,
        to_version: schema_version(conn)?,
        backup_path,
    })
}

fn validate_migration_list(migrations: &[Migration]) -> Result<(), StudyError> {
    let mut previous = 0;
    for migration in migrations {
        if migration.version <= previous {
            return Err(StudyError::Migration {
                version: migration.version,
                message: format!(
                    "migration versions must be positive and strictly ascending ({} after {previous})",
                    migration.name
                ),
            });
        }
        previous = migration.version;
    }
    Ok(())
}

fn apply_migration(conn: &mut Connection, migration: &Migration) -> Result<(), StudyError> {
    let fail = |message: String| StudyError::Migration {
        version: migration.version,
        message,
    };
    let tx = conn
        .transaction()
        .map_err(|e| fail(format!("{}: {e}", migration.name)))?;
    tx.execute_batch(migration.sql)
        .map_err(|e| fail(format!("{}: {e}", migration.name)))?;
    let version = i64::from(migration.version);
    tx.pragma_update(None, "user_version", version)
        .map_err(|e| fail(format!("{}: {e}", migration.name)))?;
    tx.commit()
        .map_err(|e| fail(format!("{}: {e}", migration.name)))
}

fn database_has_tables(conn: &Connection) -> Result<bool, StudyError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        [],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

fn write_pre_migration_backup(
    conn: &Connection,
    dir: &Path,
    from_version: u32,
    to_version: u32,
) -> Result<PathBuf, StudyError> {
    std::fs::create_dir_all(dir).map_err(|e| StudyError::io_at(dir, e))?;
    let stamp = crate::time::InstantUtc::now().to_epoch_seconds();
    let mut candidate = dir.join(format!(
        "studia.sqlite3.pre-migration-v{from_version}-to-v{to_version}-{stamp}.sqlite3"
    ));
    let mut suffix = 1;
    while candidate.exists() {
        suffix += 1;
        candidate = dir.join(format!(
            "studia.sqlite3.pre-migration-v{from_version}-to-v{to_version}-{stamp}-{suffix}.sqlite3"
        ));
    }
    // SQLite backup API (feature "backup"): consistent page-level copy,
    // safe even when the source database is in WAL mode.
    conn.backup(
        rusqlite::MAIN_DB,
        &candidate,
        None::<fn(rusqlite::backup::Progress)>,
    )?;
    Ok(candidate)
}

/// Check connection invariants and database integrity.
///
/// # Errors
///
/// Returns [`StudyError::Database`] when a pragma or integrity query fails.
pub fn health_check(conn: &Connection) -> Result<HealthReport, StudyError> {
    let journal_mode: String = conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    let foreign_keys: i64 = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    let busy_timeout: i64 = conn.pragma_query_value(None, "busy_timeout", |row| row.get(0))?;
    let integrity: String =
        conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?;
    Ok(HealthReport {
        schema_version: schema_version(conn)?,
        journal_mode,
        foreign_keys_enabled: foreign_keys != 0,
        busy_timeout_ms: i32::try_from(busy_timeout).unwrap_or(i32::MAX),
        integrity_ok: integrity == "ok",
    })
}

enum Message {
    Run(Box<dyn FnOnce(&mut Connection) + Send + 'static>),
    Shutdown,
}

/// Cloneable handle used by any thread to submit work to the storage
/// worker. Clones are cheap; the worker exits when the owning [`Storage`]
/// is dropped or closed, after which submissions fail with
/// [`StudyError::WorkerStopped`].
#[derive(Clone)]
pub struct StorageHandle {
    tx: mpsc::Sender<Message>,
}

impl StorageHandle {
    /// Run `f` on the worker-owned connection and return its result.
    ///
    /// Commands execute one at a time, in submission order per sender.
    /// Repository functions that need a transaction take `&mut Connection`
    /// for exactly this reason.
    ///
    /// # Errors
    ///
    /// Propagates the closure's [`StudyError`], or
    /// [`StudyError::WorkerStopped`] when the worker is gone.
    pub fn execute<R, F>(&self, f: F) -> Result<R, StudyError>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<R, StudyError> + Send + 'static,
    {
        let (done, rx) = mpsc::channel();
        self.tx
            .send(Message::Run(Box::new(move |conn| {
                let _ = done.send(f(conn));
            })))
            .map_err(|_| StudyError::WorkerStopped)?;
        rx.recv().map_err(|_| StudyError::WorkerStopped)?
    }

    /// Health snapshot from the worker.
    ///
    /// # Errors
    ///
    /// See [`StorageHandle::execute`] and [`health_check`].
    pub fn health(&self) -> Result<HealthReport, StudyError> {
        self.execute(|conn| health_check(conn))
    }

    /// Number of rows in `table` (internal table names only; used by tests
    /// and diagnostics, never with user input).
    ///
    /// # Errors
    ///
    /// See [`StorageHandle::execute`].
    pub fn row_count(&self, table: &'static str) -> Result<i64, StudyError> {
        self.execute(move |conn| {
            let sql = format!("SELECT COUNT(*) FROM {table}");
            let count: i64 = conn.query_row(&sql, [], |row| row.get(0))?;
            Ok(count)
        })
    }
}

/// Owning facade for the storage worker. Dropping it (or calling
/// [`Storage::close`]) stops the worker after queued work completes.
pub struct Storage {
    handle: StorageHandle,
    worker: Option<JoinHandle<()>>,
}

impl Storage {
    /// Open (creating if needed) the database at `path`, configure it,
    /// run migrations with a pre-migration backup beside the file, and
    /// move the connection into the worker thread.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Io`] when the parent directory cannot be
    /// created, [`StudyError::Migration`] on migration failure, and
    /// [`StudyError::Database`] on connection failure.
    pub fn open(path: &Path) -> Result<Self, StudyError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| StudyError::io_at(parent, e))?;
        }
        let conn = Connection::open(path)?;
        configure_connection(&conn)?;
        // WAL is a persistent per-database setting; set it before migrations.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::from_connection(conn, path.parent())
    }

    /// Open an in-memory database (tests only; no backup, no WAL file).
    ///
    /// # Errors
    ///
    /// See [`Storage::open`].
    pub fn open_in_memory() -> Result<Self, StudyError> {
        let conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        Self::from_connection(conn, None)
    }

    fn from_connection(conn: Connection, backup_dir: Option<&Path>) -> Result<Self, StudyError> {
        let mut conn = conn;
        run_migrations(&mut conn, MIGRATIONS, backup_dir)?;
        let (tx, rx) = mpsc::channel::<Message>();
        let worker = std::thread::Builder::new()
            .name("studia-storage".to_owned())
            .spawn(move || {
                let mut conn = conn;
                while let Ok(message) = rx.recv() {
                    match message {
                        Message::Run(job) => job(&mut conn),
                        Message::Shutdown => break,
                    }
                }
            })
            .map_err(StudyError::from)?;
        Ok(Self {
            handle: StorageHandle { tx },
            worker: Some(worker),
        })
    }

    /// Cloneable submission handle for other threads.
    #[must_use]
    pub fn handle(&self) -> StorageHandle {
        self.handle.clone()
    }

    /// Run work on the worker; see [`StorageHandle::execute`].
    ///
    /// # Errors
    ///
    /// See [`StorageHandle::execute`].
    pub fn execute<R, F>(&self, f: F) -> Result<R, StudyError>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<R, StudyError> + Send + 'static,
    {
        self.handle.execute(f)
    }

    /// Health snapshot; see [`StorageHandle::health`].
    ///
    /// # Errors
    ///
    /// See [`StorageHandle::health`].
    pub fn health(&self) -> Result<HealthReport, StudyError> {
        self.handle.health()
    }

    /// Stop the worker, waiting for queued commands to finish. Further
    /// submissions through this or cloned handles return
    /// [`StudyError::WorkerStopped`].
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.handle.tx.send(Message::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Number of tables in the public schema (diagnostics/tests).
///
/// # Errors
///
/// Returns [`StudyError::Database`] on query failure.
pub fn table_names(conn: &Connection) -> Result<Vec<String>, StudyError> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' \
         AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn).unwrap();
        conn
    }

    const BAD_V2: Migration = Migration {
        version: 2,
        name: "broken",
        sql: "CREATE TABLE broken (id INTEGER PRIMARY KEY); INSERT INTO no_such_table VALUES (1);",
    };

    #[test]
    fn migrations_apply_from_empty_and_are_idempotent() {
        let mut conn = memory_conn();
        let outcome = run_migrations(&mut conn, MIGRATIONS, None).unwrap();
        assert_eq!(outcome.from_version, 0);
        assert_eq!(outcome.to_version, 2);
        assert_eq!(outcome.backup_path, None);
        assert_eq!(schema_version(&conn).unwrap(), 2);

        // Re-running on an up-to-date database is a no-op (no duplicate
        // table errors, version unchanged).
        let again = run_migrations(&mut conn, MIGRATIONS, None).unwrap();
        assert_eq!(again.from_version, 2);
        assert_eq!(again.to_version, 2);
        assert_eq!(again.backup_path, None);

        let tables = table_names(&conn).unwrap();
        for expected in [
            "habits",
            "habit_logs",
            "focus_sessions",
            "roadmaps",
            "roadmap_nodes",
            "roadmap_edges",
            "courses",
            "lessons",
            "lesson_progress",
            "course_watch_days",
            "probe_cache",
        ] {
            assert!(tables.iter().any(|t| t == expected), "missing {expected}");
        }
    }

    #[test]
    fn failed_migration_rolls_back_and_leaves_prior_version_usable() {
        let mut conn = memory_conn();
        let with_bad = [MIGRATIONS[0], BAD_V2];
        let err = run_migrations(&mut conn, &with_bad, None).unwrap_err();
        match err {
            StudyError::Migration { version: 2, .. } => {}
            other => panic!("expected migration failure at v2, got {other:?}"),
        }
        // v1 committed; the broken v2 transaction left nothing behind.
        assert_eq!(schema_version(&conn).unwrap(), 1);
        let tables = table_names(&conn).unwrap();
        assert!(tables.iter().any(|t| t == "habits"));
        assert!(!tables.iter().any(|t| t == "broken"));
        assert!(health_check(&conn).unwrap().integrity_ok);
    }

    #[test]
    fn migration_list_must_be_strictly_ascending() {
        let mut conn = memory_conn();
        let dup = [MIGRATIONS[0], MIGRATIONS[0]];
        assert!(matches!(
            run_migrations(&mut conn, &dup, None),
            Err(StudyError::Migration { .. })
        ));
        let zero = [Migration {
            version: 0,
            name: "zero",
            sql: "",
        }];
        assert!(matches!(
            run_migrations(&mut conn, &zero, None),
            Err(StudyError::Migration { .. })
        ));
    }

    #[test]
    fn newer_database_than_supported_is_refused() {
        let mut conn = memory_conn();
        conn.pragma_update(None, "user_version", 99_i64).unwrap();
        assert!(matches!(
            run_migrations(&mut conn, MIGRATIONS, None),
            Err(StudyError::Migration { version: 99, .. })
        ));
    }

    #[test]
    fn backup_is_written_before_upgrading_a_nonempty_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("studia.sqlite3");
        // Simulate a pre-v1 database that already holds a table.
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE legacy_marker (value TEXT); INSERT INTO legacy_marker VALUES ('keep-me');",
            )
            .unwrap();
        }
        let mut conn = Connection::open(&path).unwrap();
        configure_connection(&conn).unwrap();
        let outcome = run_migrations(&mut conn, MIGRATIONS, Some(dir.path())).unwrap();
        assert_eq!(outcome.from_version, 0);
        assert_eq!(outcome.to_version, 2);
        let backup = outcome.backup_path.expect("backup before upgrade");
        assert!(backup.exists());

        // The backup holds the pre-migration state; the live database was
        // migrated and the marker table survived.
        let backup_conn = Connection::open(&backup).unwrap();
        assert_eq!(schema_version(&backup_conn).unwrap(), 0);
        let value: String = backup_conn
            .query_row("SELECT value FROM legacy_marker", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "keep-me");
        assert_eq!(schema_version(&conn).unwrap(), 2);
        let tables = table_names(&conn).unwrap();
        assert!(tables.iter().any(|t| t == "legacy_marker"));
        assert!(tables.iter().any(|t| t == "habits"));
    }

    #[test]
    fn no_backup_for_fresh_empty_database() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        configure_connection(&conn).unwrap();
        let outcome = run_migrations(&mut conn, MIGRATIONS, Some(dir.path())).unwrap();
        assert_eq!(outcome.backup_path, None);
    }

    #[test]
    fn in_memory_worker_health_and_commands() {
        let storage = Storage::open_in_memory().unwrap();
        let health = storage.health().unwrap();
        assert_eq!(health.schema_version, 2);
        assert!(health.foreign_keys_enabled);
        assert_eq!(health.busy_timeout_ms, BUSY_TIMEOUT_MS);
        assert!(health.integrity_ok);
        // In-memory databases report journal_mode "memory", never "wal".
        assert_eq!(health.journal_mode, "memory");

        let count = storage
            .execute(|conn| {
                conn.execute("INSERT INTO habits (id, name, created_date, position) VALUES ('h1', 'Read', '2026-01-01', 0)", [])
                    .map_err(StudyError::from)?;
                Ok(1_i64)
            })
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(storage.handle().row_count("habits").unwrap(), 1);
        storage.close();
    }
}
