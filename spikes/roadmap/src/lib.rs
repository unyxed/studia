//! Headless domain model for the disposable Phase 01 roadmap interaction spike.
//!
//! This crate exists to retire interaction and invariant risks before the
//! production roadmap feature is designed. It uses synthetic data only and is
//! deliberately not a production schema or repository. The native UI lives in
//! the binary; this library depends on neither GPUI nor storage.
//!
//! Spike semantics (not settled product rules):
//! - Course nodes resolve progress from a synthetic catalog. A missing course
//!   reference is unresolved, blocked from Continue, and never counted complete.
//! - Milestone nodes use a local boolean and count as one unit.
//! - Stage nodes are aggregate gates. Their progress is the deduplicated content
//!   of their upstream ancestors, falling back to all non-stage content in the
//!   roadmap when they have no upstream content. Stage nodes are not Continue
//!   targets themselves.
//! - Roadmap aggregate progress deduplicates courses referenced by multiple
//!   nodes and includes each milestone once.
//! - Outline order and Continue tie-breaking use the deterministic topological
//!   order keyed by `(node.order, node.id)`. Canvas coordinates never affect it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::fmt;

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }
    };
}

id_type!(RoadmapId);
id_type!(NodeId);
id_type!(EdgeId);
id_type!(CourseId);

/// Canvas coordinates in world space. Presentation data only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldPoint {
    pub x: f32,
    pub y: f32,
}

impl WorldPoint {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Stage,
    Course { course_id: CourseId },
    Milestone { done: bool },
}

impl NodeKind {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Stage => "Stage",
            Self::Course { .. } => "Course",
            Self::Milestone { .. } => "Milestone",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub roadmap_id: RoadmapId,
    pub kind: NodeKind,
    pub title: String,
    pub order: u32,
    pub layout: WorldPoint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub id: EdgeId,
    pub roadmap_id: RoadmapId,
    pub from_node_id: NodeId,
    pub to_node_id: NodeId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseSummary {
    pub title: String,
    pub completed_units: u32,
    pub total_units: u32,
}

impl CourseSummary {
    pub fn new(title: impl Into<String>, completed_units: u32, total_units: u32) -> Self {
        Self {
            title: title.into(),
            completed_units,
            total_units,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CourseCatalog {
    courses: BTreeMap<CourseId, CourseSummary>,
}

impl CourseCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, id: CourseId, summary: CourseSummary) {
        self.courses.insert(id, summary);
    }

    pub fn get(&self, id: &CourseId) -> Option<&CourseSummary> {
        self.courses.get(id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub completed_units: u32,
    pub total_units: u32,
    pub unresolved_refs: u32,
    pub resolved: bool,
    pub complete: bool,
}

impl Progress {
    fn from_counts(completed_units: u32, total_units: u32, unresolved_refs: u32) -> Self {
        let resolved = unresolved_refs == 0;
        let complete = resolved && total_units > 0 && completed_units >= total_units;
        Self {
            completed_units,
            total_units,
            unresolved_refs,
            resolved,
            complete,
        }
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn fraction(&self) -> f32 {
        if self.total_units == 0 {
            0.0
        } else {
            (self.completed_units.min(self.total_units) as f32 / self.total_units as f32)
                .clamp(0.0, 1.0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeState {
    Complete,
    InProgress,
    NotStarted,
    Missing,
}

impl NodeState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Complete => "Complete",
            Self::InProgress => "In progress",
            Self::NotStarted => "Not started",
            Self::Missing => "Missing content",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotNode {
    pub node: Node,
    pub progress: Progress,
    pub state: NodeState,
    pub predecessors: Vec<NodeId>,
    pub successors: Vec<NodeId>,
    pub waiting_on: Vec<NodeId>,
    pub available: bool,
}

impl SnapshotNode {
    pub fn is_blocked(&self) -> bool {
        !self.waiting_on.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoadmapSnapshot {
    pub roadmap_id: RoadmapId,
    pub title: String,
    pub revision: u64,
    /// Deterministic topological outline order, ties broken by `(order, id)`.
    pub nodes: Vec<SnapshotNode>,
    pub edges: Vec<Edge>,
    pub progress: Progress,
    pub continue_node: Option<NodeId>,
}

impl RoadmapSnapshot {
    pub fn node(&self, id: &NodeId) -> Option<&SnapshotNode> {
        self.nodes.iter().find(|entry| entry.node.id == *id)
    }

    pub fn continue_title(&self) -> Option<&str> {
        self.continue_node
            .as_ref()
            .and_then(|id| self.node(id))
            .map(|entry| entry.node.title.as_str())
    }
}

#[derive(Clone, Debug)]
pub struct NodeDraft {
    pub id: NodeId,
    pub kind: NodeKind,
    pub title: String,
    pub order: u32,
    pub layout: WorldPoint,
}

impl NodeDraft {
    pub fn new(
        id: impl Into<NodeId>,
        kind: NodeKind,
        title: impl Into<String>,
        order: u32,
        layout: WorldPoint,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            title: title.into(),
            order,
            layout,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RoadmapDraft {
    pub id: RoadmapId,
    pub title: String,
    pub nodes: Vec<NodeDraft>,
    pub edges: Vec<(NodeId, NodeId)>,
}

impl RoadmapDraft {
    pub fn new(
        id: impl Into<RoadmapId>,
        title: impl Into<String>,
        nodes: Vec<NodeDraft>,
        edges: Vec<(NodeId, NodeId)>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            nodes,
            edges,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeedError {
    DuplicateRoadmap(RoadmapId),
    DuplicateNode(NodeId),
    UnknownNode {
        roadmap_id: RoadmapId,
        node_id: NodeId,
    },
    SelfLoop(NodeId),
    DuplicateEdge {
        from_node_id: NodeId,
        to_node_id: NodeId,
    },
    InvalidPosition(NodeId),
    Cycle(RoadmapId),
}

impl fmt::Display for SeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateRoadmap(id) => write!(f, "Duplicate roadmap id: {id}"),
            Self::DuplicateNode(id) => write!(f, "Duplicate node id: {id}"),
            Self::UnknownNode {
                roadmap_id,
                node_id,
            } => write!(f, "Node {node_id} is not in roadmap {roadmap_id}"),
            Self::SelfLoop(node) => write!(f, "Node {node} depends on itself"),
            Self::DuplicateEdge {
                from_node_id,
                to_node_id,
            } => write!(f, "Duplicate edge {from_node_id} -> {to_node_id}"),
            Self::InvalidPosition(node) => write!(f, "Node {node} has a non-finite position"),
            Self::Cycle(roadmap_id) => write!(f, "Roadmap {roadmap_id} contains a cycle"),
        }
    }
}

impl std::error::Error for SeedError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MutationError {
    RoadmapNotFound(RoadmapId),
    NodeNotFound(NodeId),
    NodeNotInRoadmap {
        node_id: NodeId,
        roadmap_id: RoadmapId,
    },
    EdgeNotFound {
        from_node_id: NodeId,
        to_node_id: NodeId,
    },
    StaleRevision {
        expected: u64,
        actual: u64,
    },
    CrossRoadmapEdge {
        from_roadmap: RoadmapId,
        to_roadmap: RoadmapId,
    },
    SelfLoop(NodeId),
    DuplicateEdge {
        from_node_id: NodeId,
        to_node_id: NodeId,
    },
    Cycle {
        from_node_id: NodeId,
        to_node_id: NodeId,
    },
    InvalidPosition,
}

impl fmt::Display for MutationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RoadmapNotFound(_) => f.write_str("That roadmap no longer exists."),
            Self::NodeNotFound(_) => f.write_str("That node no longer exists."),
            Self::NodeNotInRoadmap { .. } => f.write_str("That node belongs to another roadmap."),
            Self::EdgeNotFound { .. } => f.write_str("That dependency no longer exists."),
            Self::StaleRevision { expected, actual } => write!(
                f,
                "This roadmap changed (revision {actual}, expected {expected}). Reload and try again."
            ),
            Self::CrossRoadmapEdge { .. } => {
                f.write_str("Dependencies can only connect nodes in the same roadmap.")
            }
            Self::SelfLoop(_) => f.write_str("A node can't depend on itself."),
            Self::DuplicateEdge { .. } => f.write_str("That dependency already exists."),
            Self::Cycle { .. } => {
                f.write_str("Can't add that dependency: it would create a cycle.")
            }
            Self::InvalidPosition => f.write_str("Node position must be finite."),
        }
    }
}

impl std::error::Error for MutationError {}

#[derive(Clone, Debug)]
struct Roadmap {
    id: RoadmapId,
    title: String,
    revision: u64,
    nodes: BTreeMap<NodeId, Node>,
    edges: BTreeMap<EdgeId, Edge>,
}

/// In-memory synthetic workspace for the spike. Not a production repository.
#[derive(Clone, Debug)]
pub struct RoadmapWorkspace {
    roadmaps: BTreeMap<RoadmapId, Roadmap>,
    catalog: CourseCatalog,
}

impl RoadmapWorkspace {
    /// Seed a workspace from drafts. Seed edges are validated so invalid initial
    /// graphs cannot silently exist.
    pub fn new(
        catalog: CourseCatalog,
        drafts: impl IntoIterator<Item = RoadmapDraft>,
    ) -> Result<Self, SeedError> {
        let mut roadmaps = BTreeMap::new();
        for draft in drafts {
            if roadmaps.contains_key(&draft.id) {
                return Err(SeedError::DuplicateRoadmap(draft.id));
            }
            let mut nodes = BTreeMap::new();
            for node in draft.nodes {
                if nodes.contains_key(&node.id) {
                    return Err(SeedError::DuplicateNode(node.id));
                }
                if !node.layout.is_finite() {
                    return Err(SeedError::InvalidPosition(node.id));
                }
                let id = node.id.clone();
                nodes.insert(
                    node.id.clone(),
                    Node {
                        id,
                        roadmap_id: draft.id.clone(),
                        kind: node.kind,
                        title: node.title,
                        order: node.order,
                        layout: node.layout,
                    },
                );
            }
            let mut edges = BTreeMap::new();
            for (from_node_id, to_node_id) in draft.edges {
                if !nodes.contains_key(&from_node_id) {
                    return Err(SeedError::UnknownNode {
                        roadmap_id: draft.id,
                        node_id: from_node_id,
                    });
                }
                if !nodes.contains_key(&to_node_id) {
                    return Err(SeedError::UnknownNode {
                        roadmap_id: draft.id,
                        node_id: to_node_id,
                    });
                }
                if from_node_id == to_node_id {
                    return Err(SeedError::SelfLoop(from_node_id));
                }
                let id = edge_id(&from_node_id, &to_node_id);
                if edges.contains_key(&id) {
                    return Err(SeedError::DuplicateEdge {
                        from_node_id,
                        to_node_id,
                    });
                }
                edges.insert(
                    id.clone(),
                    Edge {
                        id,
                        roadmap_id: draft.id.clone(),
                        from_node_id,
                        to_node_id,
                    },
                );
            }
            let roadmap = Roadmap {
                id: draft.id.clone(),
                title: draft.title,
                revision: 0,
                nodes,
                edges,
            };
            if !kahn_order(&roadmap).1 {
                return Err(SeedError::Cycle(draft.id));
            }
            roadmaps.insert(draft.id, roadmap);
        }
        Ok(Self { roadmaps, catalog })
    }

    pub fn snapshot(&self, roadmap_id: &RoadmapId) -> Option<RoadmapSnapshot> {
        let roadmap = self.roadmaps.get(roadmap_id)?;
        Some(self.build_snapshot(roadmap))
    }

    /// Atomically add a prerequisite edge `from -> to`.
    pub fn connect(
        &mut self,
        roadmap_id: &RoadmapId,
        from_node_id: &NodeId,
        to_node_id: &NodeId,
        expected_revision: u64,
    ) -> Result<RoadmapSnapshot, MutationError> {
        let roadmap = self
            .roadmaps
            .get(roadmap_id)
            .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))?;
        check_revision(roadmap, expected_revision)?;

        let from_owner = self.node_roadmap(from_node_id);
        let to_owner = self.node_roadmap(to_node_id);
        let (Some(from_roadmap), Some(to_roadmap)) = (from_owner, to_owner) else {
            let missing = if self.node_roadmap(from_node_id).is_none() {
                from_node_id.clone()
            } else {
                to_node_id.clone()
            };
            return Err(MutationError::NodeNotFound(missing));
        };
        if from_roadmap != *roadmap_id || to_roadmap != *roadmap_id {
            return Err(MutationError::CrossRoadmapEdge {
                from_roadmap,
                to_roadmap,
            });
        }
        if from_node_id == to_node_id {
            return Err(MutationError::SelfLoop(from_node_id.clone()));
        }
        if roadmap
            .edges
            .values()
            .any(|edge| edge.from_node_id == *from_node_id && edge.to_node_id == *to_node_id)
        {
            return Err(MutationError::DuplicateEdge {
                from_node_id: from_node_id.clone(),
                to_node_id: to_node_id.clone(),
            });
        }
        // Adding `from -> to` closes a cycle exactly when `to` already reaches `from`.
        if path_exists(roadmap, to_node_id, from_node_id) {
            return Err(MutationError::Cycle {
                from_node_id: from_node_id.clone(),
                to_node_id: to_node_id.clone(),
            });
        }

        let id = edge_id(from_node_id, to_node_id);
        {
            let roadmap = self
                .roadmaps
                .get_mut(roadmap_id)
                .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))?;
            roadmap.edges.insert(
                id.clone(),
                Edge {
                    id,
                    roadmap_id: roadmap_id.clone(),
                    from_node_id: from_node_id.clone(),
                    to_node_id: to_node_id.clone(),
                },
            );
            roadmap.revision += 1;
        }
        self.snapshot(roadmap_id)
            .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))
    }

    /// Atomically remove the dependency `from -> to`.
    pub fn disconnect(
        &mut self,
        roadmap_id: &RoadmapId,
        from_node_id: &NodeId,
        to_node_id: &NodeId,
        expected_revision: u64,
    ) -> Result<RoadmapSnapshot, MutationError> {
        let roadmap = self
            .roadmaps
            .get(roadmap_id)
            .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))?;
        check_revision(roadmap, expected_revision)?;
        let edge_id = edge_id(from_node_id, to_node_id);
        if !roadmap.edges.contains_key(&edge_id) {
            return Err(MutationError::EdgeNotFound {
                from_node_id: from_node_id.clone(),
                to_node_id: to_node_id.clone(),
            });
        }
        {
            let roadmap = self
                .roadmaps
                .get_mut(roadmap_id)
                .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))?;
            roadmap.edges.remove(&edge_id);
            roadmap.revision += 1;
        }
        self.snapshot(roadmap_id)
            .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))
    }

    /// Move a node's canvas layout. Rejected positions must be finite.
    pub fn move_node(
        &mut self,
        roadmap_id: &RoadmapId,
        node_id: &NodeId,
        position: WorldPoint,
        expected_revision: u64,
    ) -> Result<RoadmapSnapshot, MutationError> {
        if !position.is_finite() {
            return Err(MutationError::InvalidPosition);
        }
        let roadmap = self
            .roadmaps
            .get(roadmap_id)
            .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))?;
        check_revision(roadmap, expected_revision)?;
        let Some(node) = roadmap.nodes.get(node_id) else {
            return Err(if self.node_roadmap(node_id).is_some() {
                MutationError::NodeNotInRoadmap {
                    node_id: node_id.clone(),
                    roadmap_id: roadmap_id.clone(),
                }
            } else {
                MutationError::NodeNotFound(node_id.clone())
            });
        };
        if node.roadmap_id != *roadmap_id {
            return Err(MutationError::NodeNotInRoadmap {
                node_id: node_id.clone(),
                roadmap_id: roadmap_id.clone(),
            });
        }
        {
            let roadmap = self
                .roadmaps
                .get_mut(roadmap_id)
                .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))?;
            let node = roadmap
                .nodes
                .get_mut(node_id)
                .ok_or_else(|| MutationError::NodeNotFound(node_id.clone()))?;
            node.layout = position;
            roadmap.revision += 1;
        }
        self.snapshot(roadmap_id)
            .ok_or_else(|| MutationError::RoadmapNotFound(roadmap_id.clone()))
    }

    fn node_roadmap(&self, node_id: &NodeId) -> Option<RoadmapId> {
        self.roadmaps
            .values()
            .find(|roadmap| roadmap.nodes.contains_key(node_id))
            .map(|roadmap| roadmap.id.clone())
    }

    fn build_snapshot(&self, roadmap: &Roadmap) -> RoadmapSnapshot {
        let topo = topo_order(roadmap);
        let mut predecessors: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        let mut successors: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for edge in roadmap.edges.values() {
            successors
                .entry(edge.from_node_id.clone())
                .or_default()
                .push(edge.to_node_id.clone());
            predecessors
                .entry(edge.to_node_id.clone())
                .or_default()
                .push(edge.from_node_id.clone());
        }
        let sort_key = |id: &NodeId| -> (u32, NodeId) {
            let order = roadmap.nodes.get(id).map_or(u32::MAX, |node| node.order);
            (order, id.clone())
        };
        for list in predecessors.values_mut() {
            list.sort_by_key(&sort_key);
        }
        for list in successors.values_mut() {
            list.sort_by_key(&sort_key);
        }

        let mut progress_by_node: BTreeMap<NodeId, Progress> = BTreeMap::new();
        for (id, node) in &roadmap.nodes {
            let progress = match &node.kind {
                NodeKind::Course { course_id } => self.course_progress(course_id),
                NodeKind::Milestone { done } => Progress::from_counts(u32::from(*done), 1, 0),
                NodeKind::Stage => Progress::from_counts(0, 0, 0),
            };
            progress_by_node.insert(id.clone(), progress);
        }
        for (id, node) in &roadmap.nodes {
            if matches!(node.kind, NodeKind::Stage) {
                let ancestors = ancestor_nodes(id, &predecessors);
                let mut content_ids: Vec<&NodeId> = ancestors
                    .iter()
                    .filter(|ancestor| {
                        roadmap.nodes.get(*ancestor).is_some_and(|entry| {
                            matches!(
                                entry.kind,
                                NodeKind::Course { .. } | NodeKind::Milestone { .. }
                            )
                        })
                    })
                    .collect();
                if content_ids.is_empty() {
                    content_ids = roadmap
                        .nodes
                        .values()
                        .filter(|entry| !matches!(entry.kind, NodeKind::Stage))
                        .map(|entry| &entry.id)
                        .collect();
                }
                let progress = self.aggregate_progress(roadmap, &content_ids);
                progress_by_node.insert(id.clone(), progress);
            }
        }

        let all_content: Vec<&NodeId> = roadmap
            .nodes
            .values()
            .filter(|entry| !matches!(entry.kind, NodeKind::Stage))
            .map(|entry| &entry.id)
            .collect();
        let roadmap_progress = self.aggregate_progress(roadmap, &all_content);

        let complete_by_node: BTreeMap<NodeId, bool> = progress_by_node
            .iter()
            .map(|(id, progress)| (id.clone(), progress.complete))
            .collect();

        let mut nodes = Vec::with_capacity(topo.len());
        for id in &topo {
            let Some(node) = roadmap.nodes.get(id) else {
                continue;
            };
            let progress = progress_by_node
                .get(id)
                .cloned()
                .unwrap_or_else(|| Progress::from_counts(0, 0, 0));
            let state = if !progress.resolved {
                NodeState::Missing
            } else if progress.complete {
                NodeState::Complete
            } else if progress.completed_units > 0 {
                NodeState::InProgress
            } else {
                NodeState::NotStarted
            };
            let node_predecessors = predecessors.get(id).cloned().unwrap_or_default();
            let node_successors = successors.get(id).cloned().unwrap_or_default();
            let waiting_on: Vec<NodeId> = node_predecessors
                .iter()
                .filter(|predecessor| !complete_by_node.get(*predecessor).copied().unwrap_or(false))
                .cloned()
                .collect();
            let available = !matches!(node.kind, NodeKind::Stage)
                && progress.resolved
                && !progress.complete
                && waiting_on.is_empty()
                && !matches!(state, NodeState::Missing);
            nodes.push(SnapshotNode {
                node: node.clone(),
                progress,
                state,
                predecessors: node_predecessors,
                successors: node_successors,
                waiting_on,
                available,
            });
        }

        // Outline order is already deterministic. Continue picks the first
        // unfinished, available node in that same order.
        let continue_node = nodes
            .iter()
            .find(|entry| entry.available)
            .map(|entry| entry.node.id.clone());

        RoadmapSnapshot {
            roadmap_id: roadmap.id.clone(),
            title: roadmap.title.clone(),
            revision: roadmap.revision,
            nodes,
            edges: roadmap.edges.values().cloned().collect(),
            progress: roadmap_progress,
            continue_node,
        }
    }

    fn course_progress(&self, course_id: &CourseId) -> Progress {
        match self.catalog.get(course_id) {
            Some(course) => {
                let done = course.completed_units.min(course.total_units);
                Progress::from_counts(done, course.total_units, 0)
            }
            None => Progress::from_counts(0, 0, 1),
        }
    }

    fn aggregate_progress(&self, roadmap: &Roadmap, node_ids: &[&NodeId]) -> Progress {
        let mut seen_courses = BTreeSet::new();
        let mut completed_units = 0u32;
        let mut total_units = 0u32;
        let mut unresolved_refs = 0u32;
        for id in node_ids {
            let Some(node) = roadmap.nodes.get(*id) else {
                continue;
            };
            match &node.kind {
                NodeKind::Course { course_id } => {
                    if !seen_courses.insert(course_id.clone()) {
                        continue;
                    }
                    match self.catalog.get(course_id) {
                        Some(course) => {
                            total_units = total_units.saturating_add(course.total_units);
                            completed_units = completed_units
                                .saturating_add(course.completed_units.min(course.total_units));
                        }
                        None => unresolved_refs = unresolved_refs.saturating_add(1),
                    }
                }
                NodeKind::Milestone { done } => {
                    total_units = total_units.saturating_add(1);
                    if *done {
                        completed_units = completed_units.saturating_add(1);
                    }
                }
                NodeKind::Stage => {}
            }
        }
        Progress::from_counts(completed_units, total_units, unresolved_refs)
    }
}

fn check_revision(roadmap: &Roadmap, expected: u64) -> Result<(), MutationError> {
    if roadmap.revision == expected {
        Ok(())
    } else {
        Err(MutationError::StaleRevision {
            expected,
            actual: roadmap.revision,
        })
    }
}

fn edge_id(from_node_id: &NodeId, to_node_id: &NodeId) -> EdgeId {
    EdgeId::new(format!("{from_node_id}->{to_node_id}"))
}

fn path_exists(roadmap: &Roadmap, start: &NodeId, target: &NodeId) -> bool {
    let mut stack = vec![start.clone()];
    let mut seen = BTreeSet::new();
    while let Some(current) = stack.pop() {
        if current == *target {
            return true;
        }
        if !seen.insert(current.clone()) {
            continue;
        }
        for edge in roadmap.edges.values() {
            if edge.from_node_id == current {
                stack.push(edge.to_node_id.clone());
            }
        }
    }
    false
}

fn ancestor_nodes(start: &NodeId, predecessors: &BTreeMap<NodeId, Vec<NodeId>>) -> Vec<NodeId> {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<NodeId> = predecessors.get(start).cloned().unwrap_or_default();
    while let Some(current) = stack.pop() {
        if current == *start || !seen.insert(current.clone()) {
            continue;
        }
        if let Some(previous) = predecessors.get(&current) {
            stack.extend(previous.iter().cloned());
        }
    }
    seen.into_iter().collect()
}

fn topo_order(roadmap: &Roadmap) -> Vec<NodeId> {
    kahn_order(roadmap).0
}

/// Returns the deterministic topological order and whether the graph is acyclic.
/// A defensive sorted tail is appended when the graph is invalid.
fn kahn_order(roadmap: &Roadmap) -> (Vec<NodeId>, bool) {
    let mut indegree: BTreeMap<NodeId, usize> = roadmap
        .nodes
        .keys()
        .map(|id| (id.clone(), 0usize))
        .collect();
    let mut successors: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for edge in roadmap.edges.values() {
        if indegree.contains_key(&edge.to_node_id) && indegree.contains_key(&edge.from_node_id) {
            if let Some(degree) = indegree.get_mut(&edge.to_node_id) {
                *degree += 1;
            }
            successors
                .entry(edge.from_node_id.clone())
                .or_default()
                .push(edge.to_node_id.clone());
        }
    }
    let key = |id: &NodeId| -> (u32, NodeId) {
        let order = roadmap.nodes.get(id).map_or(u32::MAX, |node| node.order);
        (order, id.clone())
    };
    let mut ready: BinaryHeap<Reverse<(u32, NodeId)>> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| {
            let order = roadmap.nodes.get(id).map_or(u32::MAX, |node| node.order);
            Reverse((order, id.clone()))
        })
        .collect();
    let mut ordered = Vec::with_capacity(roadmap.nodes.len());
    while let Some(Reverse((_, id))) = ready.pop() {
        ordered.push(id.clone());
        if let Some(next_nodes) = successors.get(&id) {
            for next in next_nodes {
                if let Some(degree) = indegree.get_mut(next) {
                    *degree -= 1;
                    if *degree == 0 {
                        let order = roadmap.nodes.get(next).map_or(u32::MAX, |node| node.order);
                        ready.push(Reverse((order, next.clone())));
                    }
                }
            }
        }
    }
    let complete = ordered.len() == roadmap.nodes.len();
    if !complete {
        // Defensive fallback for an invalid graph; mutations and seeding reject cycles.
        let seen: BTreeSet<NodeId> = ordered.iter().cloned().collect();
        let mut remaining: Vec<NodeId> = roadmap
            .nodes
            .keys()
            .filter(|id| !seen.contains(*id))
            .cloned()
            .collect();
        remaining.sort_by_key(key);
        ordered.extend(remaining);
    }
    (ordered, complete)
}
