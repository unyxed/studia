# Implementation plans

Use the current unchecked phase in `../ROADMAP.md`. Read the matching brief fully, then implement one vertical slice at a time. These briefs are constraints and acceptance criteria, not permission to build an entire phase in one unreviewed change.

For each slice:

1. Write or port characterization tests where source behavior is subtle.
2. Implement domain/storage behavior before connecting UI.
3. Test errors and interruption, not just happy paths.
4. Render and inspect native GPUI interfaces.
5. Update parity/status documentation and provide a handoff.

If a brief conflicts with observed source behavior or safety requirements, stop and record an ADR/product question rather than silently choosing.
