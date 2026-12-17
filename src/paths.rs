//! XDG directory resolution for Studia-owned paths.
//!
//! Every default path lives under a `studia` application directory inside
//! the appropriate XDG base directory. This module never resolves to the
//! legacy `study` or `omarchy/study` locations; the importer (a later
//! slice) is responsible for explicitly requested legacy roots.
//!
//! Environment overrides follow the XDG basedir specification: an override
//! is honored only when it is non-empty and absolute. Relative or empty
//! values are ignored and the fallback under `$HOME` is used. The runtime
//! directory has no `$HOME` fallback and stays unset when
//! `XDG_RUNTIME_DIR` is missing or invalid.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::error::StudyError;

/// Application directory name used inside every XDG base directory.
pub const APP_DIR_NAME: &str = "studia";

/// Database file name inside the data directory.
pub const DATABASE_FILE_NAME: &str = "studia.sqlite3";

/// Resolved Studia XDG directories.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XdgPaths {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
    state: PathBuf,
    runtime: Option<PathBuf>,
}

impl XdgPaths {
    /// Resolve from the process environment.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::MissingHomeDirectory`] when a needed XDG
    /// variable is unset/invalid and no usable `$HOME` fallback exists.
    pub fn resolve() -> Result<Self, StudyError> {
        Self::resolve_with(|key| std::env::var_os(key))
    }

    /// Resolve using a caller-supplied environment lookup.
    ///
    /// This is the testable seam for path resolution: unit tests pass a
    /// closure over a fixed map instead of mutating process environment.
    ///
    /// # Errors
    ///
    /// Same as [`XdgPaths::resolve`].
    pub fn resolve_with<F>(get: F) -> Result<Self, StudyError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let config = base_dir(&get, "XDG_CONFIG_HOME", &[".config"])?;
        let data = base_dir(&get, "XDG_DATA_HOME", &[".local", "share"])?;
        let cache = base_dir(&get, "XDG_CACHE_HOME", &[".cache"])?;
        let state = base_dir(&get, "XDG_STATE_HOME", &[".local", "state"])?;
        let runtime = absolute_env(&get, "XDG_RUNTIME_DIR").map(|base| base.join(APP_DIR_NAME));
        Ok(Self {
            config: config.join(APP_DIR_NAME),
            data: data.join(APP_DIR_NAME),
            cache: cache.join(APP_DIR_NAME),
            state: state.join(APP_DIR_NAME),
            runtime,
        })
    }

    /// User configuration directory (`$XDG_CONFIG_HOME/studia`).
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    /// Durable data directory (`$XDG_DATA_HOME/studia`).
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    /// Rebuildable cache directory (`$XDG_CACHE_HOME/studia`).
    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    /// Application state directory (`$XDG_STATE_HOME/studia`).
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    /// Ephemeral runtime directory, when `XDG_RUNTIME_DIR` is set.
    #[must_use]
    pub fn runtime_dir(&self) -> Option<&Path> {
        self.runtime.as_deref()
    }

    /// Canonical database path: `$XDG_DATA_HOME/studia/studia.sqlite3`.
    #[must_use]
    pub fn database_path(&self) -> PathBuf {
        self.data.join(DATABASE_FILE_NAME)
    }

    /// Create the persistent directories (config, data, cache, state, and
    /// the runtime directory when present). Idempotent.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::Io`] when a directory cannot be created.
    pub fn ensure_directories(&self) -> Result<(), StudyError> {
        for dir in [&self.config, &self.data, &self.cache, &self.state] {
            std::fs::create_dir_all(dir).map_err(|e| StudyError::io_at(dir, e))?;
        }
        if let Some(dir) = &self.runtime {
            std::fs::create_dir_all(dir).map_err(|e| StudyError::io_at(dir, e))?;
        }
        Ok(())
    }
}

/// Read an environment variable as an absolute path, honoring the XDG rule
/// that empty or relative values are invalid and must be ignored.
fn absolute_env<F>(get: &F, key: &str) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    let value = get(key)?;
    if value.is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

/// Resolve one XDG base directory: valid override, else `$HOME` fallback.
fn base_dir<F>(get: &F, var: &str, home_fallback: &[&str]) -> Result<PathBuf, StudyError>
where
    F: Fn(&str) -> Option<OsString>,
{
    if let Some(path) = absolute_env(get, var) {
        return Ok(path);
    }
    let home = absolute_env(get, "HOME").ok_or(StudyError::MissingHomeDirectory)?;
    let mut path = home;
    for segment in home_fallback {
        path.push(segment);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(*v)))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn absolute_overrides_win_and_get_studia_suffix() {
        let paths = XdgPaths::resolve_with(env(&[
            ("XDG_CONFIG_HOME", "/cfg"),
            ("XDG_DATA_HOME", "/data"),
            ("XDG_CACHE_HOME", "/cache"),
            ("XDG_STATE_HOME", "/state"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("HOME", "/home/tester"),
        ]))
        .unwrap();
        assert_eq!(paths.config_dir(), Path::new("/cfg/studia"));
        assert_eq!(paths.data_dir(), Path::new("/data/studia"));
        assert_eq!(paths.cache_dir(), Path::new("/cache/studia"));
        assert_eq!(paths.state_dir(), Path::new("/state/studia"));
        assert_eq!(
            paths.runtime_dir(),
            Some(Path::new("/run/user/1000/studia"))
        );
        assert_eq!(
            paths.database_path(),
            Path::new("/data/studia/studia.sqlite3")
        );
    }

    #[test]
    fn missing_overrides_fall_back_under_home() {
        let paths = XdgPaths::resolve_with(env(&[("HOME", "/home/tester")])).unwrap();
        assert_eq!(paths.config_dir(), Path::new("/home/tester/.config/studia"));
        assert_eq!(
            paths.data_dir(),
            Path::new("/home/tester/.local/share/studia")
        );
        assert_eq!(paths.cache_dir(), Path::new("/home/tester/.cache/studia"));
        assert_eq!(
            paths.state_dir(),
            Path::new("/home/tester/.local/state/studia")
        );
        assert_eq!(paths.runtime_dir(), None);
    }

    #[test]
    fn relative_and_empty_overrides_are_ignored() {
        let paths = XdgPaths::resolve_with(env(&[
            ("XDG_DATA_HOME", "relative/data"),
            ("XDG_CACHE_HOME", ""),
            ("XDG_RUNTIME_DIR", "relative/run"),
            ("HOME", "/home/tester"),
        ]))
        .unwrap();
        assert_eq!(
            paths.data_dir(),
            Path::new("/home/tester/.local/share/studia")
        );
        assert_eq!(paths.cache_dir(), Path::new("/home/tester/.cache/studia"));
        assert_eq!(paths.runtime_dir(), None);
    }

    #[test]
    fn missing_home_without_valid_overrides_is_an_error() {
        let err = XdgPaths::resolve_with(env(&[("XDG_DATA_HOME", "relative")])).unwrap_err();
        assert!(matches!(err, StudyError::MissingHomeDirectory));
    }

    #[test]
    fn relative_home_is_not_a_usable_fallback() {
        let err = XdgPaths::resolve_with(env(&[("HOME", "relative/home")])).unwrap_err();
        assert!(matches!(err, StudyError::MissingHomeDirectory));
    }

    #[test]
    fn paths_never_use_legacy_app_directories() {
        let paths = XdgPaths::resolve_with(env(&[
            ("XDG_CONFIG_HOME", "/cfg"),
            ("XDG_DATA_HOME", "/data"),
            ("XDG_CACHE_HOME", "/cache"),
            ("XDG_STATE_HOME", "/state"),
            ("HOME", "/home/tester"),
        ]))
        .unwrap();
        for dir in [
            paths.config_dir(),
            paths.data_dir(),
            paths.cache_dir(),
            paths.state_dir(),
        ] {
            assert_eq!(dir.file_name().unwrap(), APP_DIR_NAME);
            let text = dir.to_string_lossy();
            assert!(!text.contains("study"), "{text}");
            assert!(!text.contains("omarchy"), "{text}");
        }
    }
}
