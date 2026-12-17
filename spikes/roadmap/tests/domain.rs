use studia_roadmap_spike::{
    CourseCatalog, CourseId, CourseSummary, MutationError, NodeDraft, NodeId, NodeKind, NodeState,
    Progress, RoadmapDraft, RoadmapId, RoadmapWorkspace, SeedError, WorldPoint,
};

fn rid(value: &str) -> RoadmapId {
    RoadmapId::from(value)
}

fn nid(value: &str) -> NodeId {
    NodeId::from(value)
}

fn cid(value: &str) -> CourseId {
    CourseId::from(value)
}

fn pt(x: f32, y: f32) -> WorldPoint {
    WorldPoint::new(x, y)
}

fn course(id: &str, course_id: &str, title: &str, order: u32, x: f32, y: f32) -> NodeDraft {
    NodeDraft::new(
        nid(id),
        NodeKind::Course {
            course_id: cid(course_id),
        },
        title,
        order,
        pt(x, y),
    )
}

fn milestone(id: &str, done: bool, title: &str, order: u32, x: f32, y: f32) -> NodeDraft {
    NodeDraft::new(
        nid(id),
        NodeKind::Milestone { done },
        title,
        order,
        pt(x, y),
    )
}

fn stage(id: &str, title: &str, order: u32, x: f32, y: f32) -> NodeDraft {
    NodeDraft::new(nid(id), NodeKind::Stage, title, order, pt(x, y))
}

fn base_catalog() -> CourseCatalog {
    let mut catalog = CourseCatalog::new();
    catalog.insert(cid("html"), CourseSummary::new("HTML & Semantics", 6, 6));
    catalog.insert(cid("css"), CourseSummary::new("CSS Layout", 4, 8));
    catalog.insert(cid("js"), CourseSummary::new("JavaScript Core", 0, 10));
    catalog
}

fn chain_workspace() -> (RoadmapWorkspace, RoadmapId) {
    let draft = RoadmapDraft::new(
        "main",
        "Main",
        vec![
            milestone("a", false, "A", 0, 0.0, 0.0),
            milestone("b", false, "B", 1, 200.0, 0.0),
            milestone("c", false, "C", 2, 400.0, 0.0),
        ],
        vec![(nid("a"), nid("b")), (nid("b"), nid("c"))],
    );
    let workspace = RoadmapWorkspace::new(CourseCatalog::new(), [draft]).expect("valid seed");
    (workspace, rid("main"))
}

#[test]
fn seed_rejects_cyclic_drafts() {
    let draft = RoadmapDraft::new(
        "loop",
        "Loop",
        vec![
            milestone("a", false, "A", 0, 0.0, 0.0),
            milestone("b", false, "B", 1, 0.0, 0.0),
        ],
        vec![(nid("a"), nid("b")), (nid("b"), nid("a"))],
    );
    let error = RoadmapWorkspace::new(CourseCatalog::new(), [draft]).unwrap_err();
    assert_eq!(error, SeedError::Cycle(rid("loop")));
}

#[test]
fn rejects_self_loops_duplicates_and_cycles_without_mutating() {
    let (mut workspace, roadmap) = chain_workspace();
    let before = workspace.snapshot(&roadmap).expect("snapshot");
    assert_eq!(before.revision, 0);

    let error = workspace
        .connect(&roadmap, &nid("a"), &nid("a"), before.revision)
        .unwrap_err();
    assert_eq!(error, MutationError::SelfLoop(nid("a")));
    assert_eq!(error.to_string(), "A node can't depend on itself.");
    assert_eq!(workspace.snapshot(&roadmap), Some(before.clone()));

    let error = workspace
        .connect(&roadmap, &nid("a"), &nid("b"), before.revision)
        .unwrap_err();
    assert_eq!(
        error,
        MutationError::DuplicateEdge {
            from_node_id: nid("a"),
            to_node_id: nid("b"),
        }
    );
    assert_eq!(workspace.snapshot(&roadmap), Some(before.clone()));

    // a -> b -> c already exists, so c -> a and b -> a would close a cycle.
    let error = workspace
        .connect(&roadmap, &nid("c"), &nid("a"), before.revision)
        .unwrap_err();
    assert_eq!(
        error,
        MutationError::Cycle {
            from_node_id: nid("c"),
            to_node_id: nid("a"),
        }
    );
    assert_eq!(
        error.to_string(),
        "Can't add that dependency: it would create a cycle."
    );
    assert_eq!(workspace.snapshot(&roadmap), Some(before));

    let after_valid = workspace
        .connect(&roadmap, &nid("a"), &nid("c"), 0)
        .expect("shortcut edge is acyclic");
    assert_eq!(after_valid.revision, 1);
    assert_eq!(after_valid.edges.len(), 3);

    let error = workspace
        .connect(&roadmap, &nid("c"), &nid("a"), after_valid.revision)
        .unwrap_err();
    assert!(matches!(error, MutationError::Cycle { .. }));
    assert_eq!(workspace.snapshot(&roadmap), Some(after_valid));
}

#[test]
fn rejects_cross_roadmap_edges_atomically() {
    let draft_a = RoadmapDraft::new(
        "roadmap-a",
        "Roadmap A",
        vec![
            milestone("a1", false, "A1", 0, 0.0, 0.0),
            milestone("a2", false, "A2", 1, 200.0, 0.0),
        ],
        vec![],
    );
    let draft_b = RoadmapDraft::new(
        "roadmap-b",
        "Roadmap B",
        vec![milestone("b1", false, "B1", 0, 0.0, 0.0)],
        vec![],
    );
    let mut workspace =
        RoadmapWorkspace::new(CourseCatalog::new(), [draft_a, draft_b]).expect("valid seed");
    let roadmap_a = rid("roadmap-a");
    let roadmap_b = rid("roadmap-b");
    let before_a = workspace.snapshot(&roadmap_a).expect("snapshot a");
    let before_b = workspace.snapshot(&roadmap_b).expect("snapshot b");

    let error = workspace
        .connect(&roadmap_a, &nid("a1"), &nid("b1"), before_a.revision)
        .unwrap_err();
    assert_eq!(
        error,
        MutationError::CrossRoadmapEdge {
            from_roadmap: roadmap_a.clone(),
            to_roadmap: roadmap_b.clone(),
        }
    );
    assert_eq!(
        error.to_string(),
        "Dependencies can only connect nodes in the same roadmap."
    );
    assert_eq!(workspace.snapshot(&roadmap_a), Some(before_a.clone()));
    assert_eq!(workspace.snapshot(&roadmap_b), Some(before_b.clone()));

    let error = workspace
        .connect(&roadmap_a, &nid("b1"), &nid("a1"), before_a.revision)
        .unwrap_err();
    assert!(matches!(error, MutationError::CrossRoadmapEdge { .. }));
    assert_eq!(workspace.snapshot(&roadmap_a), Some(before_a.clone()));
    assert_eq!(workspace.snapshot(&roadmap_b), Some(before_b));

    let after = workspace
        .connect(&roadmap_a, &nid("a1"), &nid("a2"), before_a.revision)
        .expect("same-roadmap edge succeeds");
    assert_eq!(after.revision, 1);
    assert_eq!(after.edges.len(), 1);
}

#[test]
fn continue_requires_every_predecessor_to_be_complete() {
    let nodes = vec![
        milestone("a", true, "A", 0, 0.0, 0.0),
        milestone("b", false, "B", 3, 0.0, 200.0),
        milestone("c", false, "C", 1, 200.0, 100.0),
    ];
    let edges = vec![(nid("a"), nid("c")), (nid("b"), nid("c"))];
    let draft = RoadmapDraft::new("main", "All predecessors", nodes, edges);
    let mut workspace = RoadmapWorkspace::new(CourseCatalog::new(), [draft]).expect("valid seed");
    let roadmap = rid("main");

    let snapshot = workspace.snapshot(&roadmap).expect("snapshot");
    let a = snapshot.node(&nid("a")).expect("a");
    let b = snapshot.node(&nid("b")).expect("b");
    let c = snapshot.node(&nid("c")).expect("c");
    assert!(a.progress.complete);
    assert!(!b.progress.complete);
    assert_eq!(c.waiting_on, vec![nid("b")]);
    assert!(c.is_blocked());
    assert!(!c.available, "C needs every predecessor, not just A");
    assert_eq!(snapshot.continue_node, Some(nid("b")));
    assert_eq!(snapshot.continue_title(), Some("B"));

    // Removing the incomplete predecessor leaves only completed A, so C is
    // now the deterministic Continue target even though B is still unfinished.
    let after_disconnect = workspace
        .disconnect(&roadmap, &nid("b"), &nid("c"), snapshot.revision)
        .expect("disconnect");
    assert_eq!(after_disconnect.revision, 1);
    let c = after_disconnect.node(&nid("c")).expect("c");
    assert_eq!(c.waiting_on, Vec::<NodeId>::new());
    assert!(c.available);
    assert_eq!(after_disconnect.continue_node, Some(nid("c")));
    assert_eq!(
        after_disconnect
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect::<Vec<_>>(),
        vec![nid("a"), nid("c"), nid("b")]
    );

    // With both predecessors complete, C becomes available and Continue picks it.
    let complete_nodes = vec![
        milestone("a", true, "A", 0, 0.0, 0.0),
        milestone("b", true, "B", 3, 0.0, 200.0),
        milestone("c", false, "C", 1, 200.0, 100.0),
    ];
    let complete_draft = RoadmapDraft::new(
        "main",
        "Complete predecessors",
        complete_nodes,
        vec![(nid("a"), nid("c")), (nid("b"), nid("c"))],
    );
    let complete_workspace =
        RoadmapWorkspace::new(CourseCatalog::new(), [complete_draft]).expect("valid seed");
    let complete = complete_workspace.snapshot(&roadmap).expect("snapshot");
    let c = complete.node(&nid("c")).expect("c");
    assert_eq!(c.waiting_on, Vec::<NodeId>::new());
    assert!(c.available);
    assert_eq!(complete.continue_node, Some(nid("c")));
}

#[test]
fn topological_ties_and_continue_are_deterministic_and_layout_independent() {
    let nodes_a = vec![
        milestone("z-root", false, "Z root", 2, 500.0, 0.0),
        milestone("a-root", false, "A root", 2, 300.0, 0.0),
        milestone("m-root", true, "M root", 1, 100.0, 0.0),
        milestone("child", true, "Child", 0, 200.0, 200.0),
    ];
    let nodes_b = vec![
        milestone("child", true, "Child", 0, 900.0, 500.0),
        milestone("a-root", false, "A root", 2, 700.0, 500.0),
        milestone("z-root", false, "Z root", 2, 600.0, 500.0),
        milestone("m-root", true, "M root", 1, 400.0, 500.0),
    ];
    let edges = vec![(nid("m-root"), nid("child"))];
    let roadmap_a = rid("a");
    let roadmap_b = rid("b");
    let mut workspace = RoadmapWorkspace::new(
        CourseCatalog::new(),
        [
            RoadmapDraft::new("a", "A", nodes_a, edges.clone()),
            RoadmapDraft::new("b", "B", nodes_b, edges),
        ],
    )
    .expect("valid seed");

    let snapshot_a = workspace.snapshot(&roadmap_a).expect("snapshot a");
    let snapshot_b = workspace.snapshot(&roadmap_b).expect("snapshot b");
    let expected_order = vec![nid("m-root"), nid("child"), nid("a-root"), nid("z-root")];
    assert_eq!(
        snapshot_a
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect::<Vec<_>>(),
        expected_order
    );
    assert_eq!(
        snapshot_b
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect::<Vec<_>>(),
        expected_order
    );
    // a-root and z-root tie on order; the id breaks the tie for both outline
    // order and Continue.
    assert_eq!(snapshot_a.continue_node, Some(nid("a-root")));
    assert_eq!(snapshot_b.continue_node, Some(nid("a-root")));

    // Moving a node changes layout/revision only, never order or Continue.
    let moved = workspace
        .move_node(&roadmap_a, &nid("a-root"), pt(950.0, 420.0), 0)
        .expect("move");
    assert_eq!(moved.revision, 1);
    assert_eq!(
        moved.node(&nid("a-root")).expect("a-root").node.layout,
        pt(950.0, 420.0)
    );
    assert_eq!(
        moved
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect::<Vec<_>>(),
        expected_order
    );
    assert_eq!(moved.continue_node, Some(nid("a-root")));
}

#[test]
fn missing_content_is_unresolved_never_complete_and_never_continue() {
    let draft = RoadmapDraft::new(
        "main",
        "Missing content",
        vec![
            course("html", "html", "HTML & Semantics", 0, 0.0, 0.0),
            course("legacy", "legacy-php", "Legacy PHP", 1, 200.0, 0.0),
            milestone("successor", true, "Successor", 2, 400.0, 0.0),
            stage("gate", "Gate", 3, 200.0, 200.0),
        ],
        vec![
            (nid("html"), nid("legacy")),
            (nid("legacy"), nid("successor")),
            (nid("legacy"), nid("gate")),
        ],
    );
    let workspace = RoadmapWorkspace::new(base_catalog(), [draft]).expect("valid seed");
    let roadmap = rid("main");
    let snapshot = workspace.snapshot(&roadmap).expect("snapshot");

    let html = snapshot.node(&nid("html")).expect("html");
    assert_eq!(html.state, NodeState::Complete);
    assert!(html.progress.complete);

    let legacy = snapshot.node(&nid("legacy")).expect("legacy");
    assert_eq!(legacy.state, NodeState::Missing);
    assert_eq!(
        legacy.progress,
        Progress {
            completed_units: 0,
            total_units: 0,
            unresolved_refs: 1,
            resolved: false,
            complete: false,
        }
    );
    assert!(!legacy.available, "missing content must never be Continue");
    assert_eq!(legacy.waiting_on, Vec::<NodeId>::new());

    let successor = snapshot.node(&nid("successor")).expect("successor");
    assert_eq!(successor.waiting_on, vec![nid("legacy")]);
    assert!(!successor.available);
    assert!(successor.progress.complete, "its own milestone is done");

    let gate = snapshot.node(&nid("gate")).expect("gate");
    assert_eq!(gate.state, NodeState::Missing);
    assert!(!gate.progress.resolved);
    assert!(!gate.progress.complete);
    assert_eq!(gate.progress.unresolved_refs, 1);
    assert!(!gate.available);

    // Every known unit is complete, yet the unresolved reference prevents the
    // roadmap and stage gate from being counted complete.
    assert_eq!(
        snapshot.progress,
        Progress {
            completed_units: 7,
            total_units: 7,
            unresolved_refs: 1,
            resolved: false,
            complete: false,
        }
    );
    assert_eq!(
        gate.progress,
        Progress {
            completed_units: 6,
            total_units: 6,
            unresolved_refs: 1,
            resolved: false,
            complete: false,
        }
    );
    assert_eq!(snapshot.continue_node, None);
    assert_eq!(snapshot.continue_title(), None);
}

#[test]
fn expected_revisions_reject_stale_writes_and_failures_do_not_bump() {
    let draft = RoadmapDraft::new(
        "main",
        "Revisions",
        vec![
            milestone("a", false, "A", 0, 0.0, 0.0),
            milestone("b", false, "B", 1, 200.0, 0.0),
            milestone("c", false, "C", 2, 400.0, 0.0),
        ],
        vec![(nid("a"), nid("b"))],
    );
    let mut workspace = RoadmapWorkspace::new(CourseCatalog::new(), [draft]).expect("valid seed");
    let roadmap = rid("main");
    let snap0 = workspace.snapshot(&roadmap).expect("snapshot");
    assert_eq!(snap0.revision, 0);

    let stale = workspace
        .connect(&roadmap, &nid("a"), &nid("c"), 7)
        .unwrap_err();
    assert_eq!(
        stale,
        MutationError::StaleRevision {
            expected: 7,
            actual: 0,
        }
    );
    assert_eq!(workspace.snapshot(&roadmap), Some(snap0.clone()));

    let snap1 = workspace
        .connect(&roadmap, &nid("a"), &nid("c"), 0)
        .expect("fresh connect");
    assert_eq!(snap1.revision, 1);

    let stale_disconnect = workspace
        .disconnect(&roadmap, &nid("a"), &nid("b"), 0)
        .unwrap_err();
    assert_eq!(
        stale_disconnect,
        MutationError::StaleRevision {
            expected: 0,
            actual: 1,
        }
    );
    assert_eq!(workspace.snapshot(&roadmap), Some(snap1.clone()));

    let stale_move = workspace
        .move_node(&roadmap, &nid("a"), pt(50.0, 60.0), 0)
        .unwrap_err();
    assert_eq!(
        stale_move,
        MutationError::StaleRevision {
            expected: 0,
            actual: 1,
        }
    );
    assert_eq!(workspace.snapshot(&roadmap), Some(snap1));

    let snap2 = workspace
        .move_node(&roadmap, &nid("a"), pt(50.0, 60.0), 1)
        .expect("fresh move");
    assert_eq!(snap2.revision, 2);
    assert_eq!(
        snap2.node(&nid("a")).expect("a").node.layout,
        pt(50.0, 60.0)
    );

    let invalid = workspace
        .move_node(&roadmap, &nid("a"), pt(f32::NAN, 0.0), 2)
        .unwrap_err();
    assert_eq!(invalid, MutationError::InvalidPosition);
    assert_eq!(workspace.snapshot(&roadmap), Some(snap2.clone()));

    let cycle = workspace
        .connect(&roadmap, &nid("c"), &nid("a"), 2)
        .unwrap_err();
    assert!(matches!(cycle, MutationError::Cycle { .. }));
    assert_eq!(workspace.snapshot(&roadmap), Some(snap2.clone()));

    let missing = workspace
        .connect(&roadmap, &nid("a"), &nid("ghost"), 2)
        .unwrap_err();
    assert_eq!(missing, MutationError::NodeNotFound(nid("ghost")));
    assert_eq!(workspace.snapshot(&roadmap), Some(snap2.clone()));

    let snap3 = workspace
        .disconnect(&roadmap, &nid("a"), &nid("c"), 2)
        .expect("fresh disconnect");
    assert_eq!(snap3.revision, 3);
    assert_eq!(snap3.edges.len(), 1);

    let gone = workspace
        .disconnect(&roadmap, &nid("a"), &nid("c"), 3)
        .unwrap_err();
    assert_eq!(
        gone,
        MutationError::EdgeNotFound {
            from_node_id: nid("a"),
            to_node_id: nid("c"),
        }
    );
    assert_eq!(workspace.snapshot(&roadmap), Some(snap3));
}

#[test]
fn aggregate_and_stage_progress_deduplicate_course_references() {
    let draft = RoadmapDraft::new(
        "main",
        "Dedup",
        vec![
            course("html-1", "html", "HTML one", 0, 0.0, 0.0),
            course("html-2", "html", "HTML two", 1, 0.0, 200.0),
            course("css", "css", "CSS", 2, 200.0, 100.0),
            milestone("milestone", true, "Milestone", 3, 400.0, 100.0),
            stage("all-stage", "All stage", 4, 200.0, 300.0),
            stage("gate", "Gate", 5, 500.0, 300.0),
        ],
        vec![
            (nid("html-1"), nid("gate")),
            (nid("html-2"), nid("gate")),
            (nid("css"), nid("gate")),
        ],
    );
    let workspace = RoadmapWorkspace::new(base_catalog(), [draft]).expect("valid seed");
    let snapshot = workspace.snapshot(&rid("main")).expect("snapshot");

    // html appears twice as a node but contributes 6/6 units once.
    assert_eq!(snapshot.progress.completed_units, 11);
    assert_eq!(snapshot.progress.total_units, 15);
    assert_eq!(snapshot.progress.unresolved_refs, 0);
    assert!(snapshot.progress.resolved);
    assert!(!snapshot.progress.complete);
    assert!((snapshot.progress.fraction() - 11.0 / 15.0).abs() < 1e-6);

    // A stage with no upstream content falls back to all non-stage content.
    let all_stage = snapshot.node(&nid("all-stage")).expect("all-stage");
    assert_eq!(all_stage.progress, snapshot.progress);
    assert!(!all_stage.available, "Stage nodes are not Continue targets");

    // Gate aggregates only its upstream content, still deduplicating html.
    let gate = snapshot.node(&nid("gate")).expect("gate");
    assert_eq!(gate.progress.completed_units, 10);
    assert_eq!(gate.progress.total_units, 14);
    assert_eq!(gate.progress.unresolved_refs, 0);
    assert!(gate.progress.resolved);
    assert!(!gate.progress.complete);
    assert!(!gate.available);
}
