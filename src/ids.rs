//! Strongly typed string identifiers for every durable entity.
//!
//! Studia preserves legacy string IDs exactly as imported (short hex
//! tokens, `root:relative/path` course IDs, `web:...` IDs, `mpv:...`
//! session IDs) and generates UUIDs for newly created records. IDs are
//! stored as text; the wrappers prevent accidentally mixing a course ID
//! with a lesson or task ID at compile time.
//!
//! Validation is deliberately permissive about legacy formats (spaces and
//! separators inside paths are legal) while rejecting empty values,
//! whitespace-only values, and control characters, which can never be a
//! meaningful identifier and would corrupt logs and reports.

use std::fmt;
use std::str::FromStr;

use rusqlite::types::{FromSql, FromSqlError, ToSql, ToSqlOutput, Value, ValueRef};
use uuid::Uuid;

use crate::error::StudyError;

macro_rules! define_id {
    ($name:ident, $entity:literal) => {
        #[doc = concat!("Strongly typed identifier for a ", $entity, " record.")]
        #[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(String);

        impl $name {
            /// Parse an identifier, preserving legacy formats verbatim.
            ///
            /// # Errors
            ///
            /// Returns [`StudyError::InvalidInput`] for empty,
            /// whitespace-only, or control-character-containing values.
            pub fn parse(value: &str) -> Result<Self, StudyError> {
                validate_id(value).map(|()| Self(value.to_owned()))
            }

            /// Generate a fresh UUID identifier for a newly created record.
            #[must_use]
            pub fn new_uuid() -> Self {
                Self(Uuid::new_v4().to_string())
            }

            /// The identifier as text, exactly as stored.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Consume the wrapper, returning the underlying text.
            #[must_use]
            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = StudyError;

            fn from_str(s: &str) -> Result<Self, StudyError> {
                Self::parse(s)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl ToSql for $name {
            fn to_sql(&self) -> Result<ToSqlOutput<'_>, rusqlite::Error> {
                Ok(ToSqlOutput::Owned(Value::Text(self.0.clone())))
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> Result<Self, FromSqlError> {
                let text = value.as_str()?;
                Self::parse(text).map_err(FromSqlError::other)
            }
        }
    };
}

fn validate_id(value: &str) -> Result<(), StudyError> {
    if value.trim().is_empty() {
        return Err(StudyError::invalid("id", "identifier must not be empty"));
    }
    if value.chars().any(char::is_control) {
        return Err(StudyError::invalid(
            "id",
            "identifier must not contain control characters",
        ));
    }
    Ok(())
}

define_id!(HabitId, "habit");
define_id!(TaskId, "task");
define_id!(FocusSessionId, "focus session");
define_id!(FocusAreaId, "focus area");
define_id!(LibraryRootId, "library root");
define_id!(CourseId, "course");
define_id!(LessonId, "lesson");
define_id!(BookmarkId, "bookmark");
define_id!(LinkId, "link");
define_id!(RoadmapId, "roadmap");
define_id!(RoadmapNodeId, "roadmap node");
define_id!(RoadmapEdgeId, "roadmap edge");

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn legacy_id_formats_are_preserved_verbatim() {
        // Legacy formats observed in the source plugin: 8-hex-char tokens,
        // root:relative/path course IDs, web: IDs, and mpv: session IDs.
        for legacy in [
            "a1b2c3d4",
            "root1:Course One/intro video.mp4",
            "web:9f2c41",
            "mpv:2026-01-15:root1:Course One/intro video.mp4",
            "550e8400-e29b-41d4-a716-446655440000",
        ] {
            let id = HabitId::parse(legacy).unwrap();
            assert_eq!(id.as_str(), legacy);
            assert_eq!(id.to_string(), legacy);
            assert_eq!(HabitId::from_str(legacy).unwrap(), id);
        }
    }

    #[test]
    fn empty_and_control_character_ids_are_rejected() {
        for bad in ["", "   ", "a\nb", "a\0b", "\ta1"] {
            assert!(
                matches!(
                    HabitId::parse(bad),
                    Err(StudyError::InvalidInput { field: "id", .. })
                ),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn new_uuid_ids_are_unique_well_formed_and_parseable() {
        let first = RoadmapEdgeId::new_uuid();
        let second = RoadmapEdgeId::new_uuid();
        assert_ne!(first, second);
        assert_eq!(first.as_str().len(), 36);
        assert_eq!(
            Uuid::parse_str(first.as_str()).unwrap().to_string(),
            first.as_str()
        );
        assert_eq!(RoadmapEdgeId::parse(first.as_str()).unwrap(), first);
    }

    #[test]
    fn ids_round_trip_through_string() {
        let id = CourseId::parse("root1:Course/intro.mp4").unwrap();
        assert_eq!(String::from(id.clone()), "root1:Course/intro.mp4");
        assert_eq!(id.into_string(), "root1:Course/intro.mp4");
    }
}
