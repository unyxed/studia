# Phase 08: Visual roadmaps and course organization

## Objective

Deliver the polished learning-path editor and remaining owned content. Notes are explicitly on hold.

## 1. Owned content

Implement typed course/roadmap/stage-node tasks and links, CRUD/reordering, completion timestamps, and local document opening with canonical paths and argv arrays. Resolve Readily support with the owner or mark it excluded explicitly. Do not build a note editor, import notes, or integrate Quiet MD.

## 2. Graph domain and persistence

Separate semantic DAG structure from canvas layout. Node kinds define progress and Continue behavior. Atomically reject cycles and cross-roadmap edges. Mutations carry expected aggregate revisions. Legacy stages map to stage nodes; ordered course references map to connected course nodes; stage-owned content retains its owner.

Test all-predecessor availability, deterministic topological ties, disconnected nodes, duplicate course progress, missing content, deletion, and undo.

## 3. Canvas editor

Turn the Phase 01 prototype into production shared components: add/edit/delete nodes, connect/disconnect dependencies, arrange, pan/zoom, selection, progress bars, missing/blocked states, and undo. Background refreshes cannot erase drafts or redirect edits. Large graphs need measured virtualization/culling and readable edges.

## 4. Synchronized outline

Provide the same graph operations through an accessible ordered outline/list, including dependency editing—not only node editing. Define deterministic ordering and focus preservation after mutations. Canvas and outline consume one snapshot/revision.

## 5. Native design review

Verify light/dark/system, default/minimum sizes, zoom extremes, long titles, empty graphs, branching, missing content, keyboard-only creation, reduced motion, and destructive confirmations. Retain prominent course and aggregate progress bars.

## Acceptance

Creating a branching path is fully possible in both views, cycles never persist, imported linear roadmaps retain order/ownership, Continue is deterministic, underlying course history survives graph deletion, and native captures demonstrate the intended polish.
