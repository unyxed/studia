//! Shared domain enumerations and pure graph rules.
//!
//! Enum text values are the exact strings stored in SQLite (enforced by
//! CHECK constraints in the schema). The roadmap acyclicity rule lives
//! here as a pure function so both the repository (which validates inside
//! the insertion transaction) and future UI/domain code share one
//! definition.

use std::collections::HashSet;
use std::fmt;
use std::hash::Hash;
use std::str::FromStr;

use crate::error::StudyError;
use crate::ids::RoadmapNodeId;

macro_rules! define_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $text:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        pub enum $name {
            $(
                $(#[$vmeta])*
                #[doc = concat!("Stored as `", $text, "`.")]
                $variant,
            )+
        }

        impl $name {
            /// Exact text stored in SQLite.
            #[must_use]
            pub const fn as_str(&self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }

            /// All variants, in declaration order.
            #[must_use]
            pub const fn all() -> &'static [$name] {
                &[ $(Self::$variant),+ ]
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = StudyError;

            fn from_str(s: &str) -> Result<Self, StudyError> {
                match s {
                    $( $text => Ok(Self::$variant), )+
                    _ => Err(StudyError::invalid(
                        "value",
                        format!("unknown {} value {s:?}", stringify!($name)),
                    )),
                }
            }
        }
    };
}

define_enum!(
    /// Where a focus-session record came from. Video watch time is stored in
    /// the same table as manual and focus records, distinguished by this enum
    /// (never by parsing ID prefixes).
    SessionSource {
        Manual = "manual",
        Focus = "focus",
        Video = "video",
    }
);

define_enum!(
    /// Owner of a task or link. `Global` records have no owner ID; the other
    /// kinds reference a course, a roadmap, or a roadmap stage node.
    OwnerKind {
        Global = "global",
        Course = "course",
        Roadmap = "roadmap",
        Stage = "stage",
    }
);

define_enum!(
    /// Kind of a roadmap node.
    RoadmapNodeKind {
        Stage = "stage",
        Course = "course",
        Milestone = "milestone",
    }
);

define_enum!(
    /// Kind of a lesson.
    LessonKind {
        Video = "video",
        Article = "article",
        File = "file",
    }
);

define_enum!(
    /// Whether lesson content is currently reachable.
    LessonAvailability {
        Available = "available",
        Unavailable = "unavailable",
    }
);

define_enum!(
    /// Registration state of a downloaded lesson file.
    DownloadState {
        Registered = "registered",
        Downloading = "downloading",
        Complete = "complete",
        Failed = "failed",
        Missing = "missing",
    }
);

/// Whether adding the directed edge `from -> to` to `edges` would create
/// a cycle. An edge means "`from` is a prerequisite of `to`", so a cycle
/// forms exactly when `to` can already reach `from` following edge
/// direction (and trivially when `from == to`).
pub fn would_create_cycle<'a>(
    edges: impl IntoIterator<Item = (&'a RoadmapNodeId, &'a RoadmapNodeId)>,
    from: &RoadmapNodeId,
    to: &RoadmapNodeId,
) -> bool {
    if from == to {
        return true;
    }
    let adjacency: Vec<(&RoadmapNodeId, &RoadmapNodeId)> = edges.into_iter().collect();
    reaches(&adjacency, to, from)
}

fn reaches(
    edges: &[(&RoadmapNodeId, &RoadmapNodeId)],
    start: &RoadmapNodeId,
    target: &RoadmapNodeId,
) -> bool {
    let mut visited: HashSet<&RoadmapNodeId> = HashSet::new();
    let mut stack = vec![start];
    while let Some(current) = stack.pop() {
        if current == target {
            return true;
        }
        if !visited.insert(current) {
            continue;
        }
        for (edge_from, edge_to) in edges {
            if *edge_from == current {
                stack.push(edge_to);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(s: &str) -> RoadmapNodeId {
        RoadmapNodeId::parse(s).unwrap()
    }

    #[test]
    fn enum_text_round_trips_and_rejects_unknown_values() {
        for source in SessionSource::all() {
            assert_eq!(SessionSource::from_str(source.as_str()).unwrap(), *source);
            assert_eq!(source.to_string(), source.as_str());
        }
        assert!(SessionSource::from_str("mpv").is_err());
        assert!(SessionSource::from_str("VIDEO").is_err());
        assert_eq!(OwnerKind::Global.as_str(), "global");
        assert_eq!(
            RoadmapNodeKind::from_str("milestone").unwrap(),
            RoadmapNodeKind::Milestone
        );
        assert!(DownloadState::from_str("done").is_err());
    }

    #[test]
    fn self_edge_is_always_a_cycle() {
        let a = node("a");
        assert!(would_create_cycle([], &a, &a));
    }

    #[test]
    fn direct_and_indirect_back_edges_are_cycles() {
        let (a, b, c) = (node("a"), node("b"), node("c"));
        let edges = [(&a, &b), (&b, &c)];
        assert!(
            would_create_cycle(edges, &c, &a),
            "c -> a closes a->b->c->a"
        );
        assert!(would_create_cycle(edges, &b, &a), "b -> a closes a->b->a");
    }

    #[test]
    fn forward_and_branching_edges_are_not_cycles() {
        let (a, b, c, d) = (node("a"), node("b"), node("c"), node("d"));
        let edges = [(&a, &b), (&a, &c), (&b, &d), (&c, &d)];
        assert!(
            !would_create_cycle(edges, &a, &d),
            "a -> d is a shortcut, not a cycle"
        );
        assert!(
            !would_create_cycle(edges, &d, &node("e")),
            "new sink is fine"
        );
    }

    #[test]
    fn disconnected_components_do_not_create_cycles() {
        let (a, b, x, y) = (node("a"), node("b"), node("x"), node("y"));
        let edges = [(&a, &b), (&x, &y)];
        assert!(!would_create_cycle(edges, &b, &x));
        assert!(would_create_cycle(edges, &y, &x));
    }
}
