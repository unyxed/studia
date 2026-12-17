# ADR 0003: Visual roadmaps and time insights

- Status: Accepted
- Date: 2026-12-17

## Decision

Treat visual planning and time understanding as product capabilities, not copies of the plugin’s raw views. Model roadmaps as directed acyclic graphs with stable node/edge IDs and retained course progress identity. Provide both canvas and accessible outline/list representations. Import legacy stages as a linear chain.

Expand summaries with a chronological activity timeline, polished distributions/history, and existing heatmap/progress bars. Preserve trailing-period and two-streak semantics.

## Consequences

The schema must represent graph structure and layout separately from learning content. Cycle prevention, deletion, deduplicated progress, Continue ordering, keyboard editing, and deterministic import need tests. Visual inspiration from roadmap.sh does not permit copying proprietary assets or branding.
