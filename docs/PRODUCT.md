# Studia product brief

## Vision

Studia is a local-first learning workspace where a self-directed learner can plan a path, focus on the next step, watch and annotate courses, and understand how their time compounds. It begins as the standalone successor to `unyxed.study`, but its architecture and visual systems must support ideas beyond that plugin.

## Product qualities

- **Scalable:** new course sources, planning structures, tracking views, and integrations can be added without rewriting the application.
- **Changeable:** domain behavior is headless and tested; UI, persistence, and platform integrations have explicit boundaries.
- **Adaptable:** light/dark/system themes, multiple roadmap representations, embedded/external playback, and accessible interaction modes are first-class.
- **Quiet capability:** powerful creation and analysis tools without a cluttered dashboard.

## Full-release scope

### Daily learning

Habits and streaks; tagged tasks; focus, break, and stopwatch timer; custom areas; notifications; manual time entries; and durable recovery.

### Time insights

A polished summary with 14-week heatmap, current/best consistency, day/trailing-7/trailing-30 totals, per-label distribution, session history, and a chronological activity timeline. Automatic focus and video time share one trustworthy model without double-counting. The old separate course-watch streak remains supported.

### Courses and playback

Local/web courses, chapters/lessons, covers, links/files/tasks, scanning, move detection, progress, bookmarks, downloads, and Continue. Video should play **inside Studia** with proper transport controls, seeking, volume, playback speed, subtitles/audio tracks where supported, keyboard shortcuts, resume, watch-time reporting, and fullscreen. External mpv remains available as a fallback and user preference.

Embedded playback is subject to a Phase 01 rendering feasibility gate. A nested external window or fragile overlay is not acceptable as the final implementation. If GPU integration cannot meet the gate, the limitation and fallback must be presented explicitly rather than claiming embedded support.

### Visual roadmaps

A roadmap is an editable directed acyclic graph of learning nodes, inspired by the clarity and creative freedom of roadmap.sh without copying its branding or assets. Nodes can represent stages, courses, milestones, and (if justified) future learning resources. Directed edges express prerequisites/sequence.

The editor supports adding/editing/deleting nodes, connecting/disconnecting them, arranging a canvas, pan/zoom, ordered stages, progress rollups, and Continue. Course progress bars and aggregate roadmap progress are retained. A synchronized outline/list representation provides keyboard-accessible editing and a compact view. Legacy linear stages import as connected chains; repeated courses keep one progress identity.

### Appearance and ownership

Light, dark, and system themes use semantic tokens. System follows the Linux desktop preference and reacts to changes where GPUI/platform support allows. Data is local, import is nondestructive, and no Omarchy/Python runtime is required.

## Non-goals for 1.0

- Ongoing Omarchy sync or plugin compatibility
- Accounts, collaboration, cloud service, mobile, or web app
- Public third-party plugin API (internal extensibility comes first)
- General-purpose calendar or project-management suite
- Automatic legacy import without consent
- Notes editor, legacy note import, or Quiet MD integration while notes are on hold

## Release criteria

Every parity row is implemented, explicitly replaced, or accepted as excluded; visual roadmap and time-insight workflows pass native design review; embedded playback passes its capability gate or its limitation is explicitly accepted by the owner; import and interruption tests pass; light/dark/system themes and keyboard/reduced-motion paths are verified; no critical data-loss/security defects remain.

## Future ideas

New ideas are welcome. Evaluate them through `docs/EXTENDING.md` and add an ADR when they change core boundaries. A future idea is not automatically 1.0 scope.
