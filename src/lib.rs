//! UI-independent Studia domain, storage, and application services.
//!
//! GPUI code belongs in the binary and future `ui` modules, not in this
//! core library: nothing here depends on GPUI, and the domain/storage
//! tests run headlessly.

pub mod domain;
pub mod error;
pub mod features;
pub mod ids;
pub mod importer;
pub mod paths;
pub mod redact;
pub mod storage;
pub mod time;

pub use error::StudyError;
pub use paths::XdgPaths;
pub use storage::{HealthReport, Migration, Storage, StorageHandle};

/// Application display name.
pub const APP_NAME: &str = "Studia";

/// Current durable schema version. Must match the highest migration in
/// [`storage::MIGRATIONS`]; a database reporting a higher `user_version`
/// is refused rather than silently downgraded.
pub const SCHEMA_VERSION: u32 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_identity_is_stable() {
        assert_eq!(APP_NAME, "Studia");
        assert_eq!(SCHEMA_VERSION, 2);
    }

    #[test]
    fn schema_version_matches_highest_migration() {
        let highest = storage::MIGRATIONS.last().expect("at least one migration");
        assert_eq!(SCHEMA_VERSION, highest.version);
    }
}
