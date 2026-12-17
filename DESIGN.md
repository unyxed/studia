# Studia design system

## Provenance

Interaction principles derive from `unyxed.study` at commit `32034f567c0cacf05190259c42cca8889833c0b9`. Quiet MD at commit `6e794fd4f023c626b790ea28db61a1bd612347f4` is the owner-approved visual reference: its semantic neutral palette, flat sunken navigation, shared components, and compact geometry inform Studia. See `docs/REFERENCES.md`. Standalone graph editor, activity timeline, and media controls are explicit Studia decisions. Visual inspiration from roadmap.sh concerns editable node-based clarity, not copied branding/assets.

## Character

A quiet, focused learning workspace with compact controls, warm-neutral surfaces, and expressive tools only where they aid thinking: the dot-matrix hourglass, roadmap canvas, and time visualizations. Avoid generic SaaS dashboards, gradients, glassmorphism, oversized heroes, nested cards, and decoration without information.

## Semantic color contract

Components consume roles, never raw hex values. Light and dark have complete pairs; System resolves to one pair and reacts to desktop preference changes where supported.

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `canvas` | `#FAFAFA` | `#1C1C1C` | Main window/sidebar/canvas background |
| `surface` | `#FFFFFF` | `#262626` | Content plane, inputs, menus, elevated content |
| `ink` | `#0A0A0A` | `#FAFAFA` | Primary text/icons |
| `secondary` | `#737373` | `#A1A1A1` | Supporting text |
| `accent` | `#171717` | `#E5E5E5` | Primary action, selection, active state |
| `danger` | `#E7000B` | `#FF6467` | Destructive actions/errors only |

Supporting functional roles are `on_accent` (text/icons on filled primary actions), `focus` (keyboard focus ring), and `scrim` (modal/video overlay). They also have explicit light/dark values in implementation and component-state contrast tests. Borders, hover, muted fills, graph edges, and heatmap steps derive from semantic roles using documented opacity. Information cannot rely on color alone. Any future categorical palette must add semantic roles with accessible pairs rather than raw component colors.

## Typography and geometry

- Platform sans-serif; tabular numerals for timers/durations.
- Page title 20 px medium; section 16 px medium; body/control 14 px; caption 12 px.
- Base spacing 4 px; common gaps 4, 8, 12, 16, 24 px.
- Controls 10 px radius; menu items 8 px; dialogs 16 px; status dots/grains round.
- Standard controls are 36 px high, compact controls 32 px, and toolbar controls 28 px where justified.
- Borders 1 px low-opacity `ink`; shadows only for overlays/dragging, using a small documented elevation ladder.
- Navigation sits directly on `canvas` without a containing card, outer border, or shadow. The main content plane is flat and flush, not a floating card.
- Density comes from restrained spacing, never illegibly small type or targets.

## Signature hourglass

Rounded glass bulbs pinch at the neck; round matrix grains; barely visible empty glass. One centered timer axis and one primary action. Reduced motion uses immediate state changes, not slowed animation.

## Roadmap canvas

- Nodes are compact learning objects, not giant cards: type icon, title, progress line/bar, state, and next action.
- Edges communicate prerequisites with clear direction and selection states; avoid ambiguous crossings and arbitrary decorative curves.
- Canvas supports pan, zoom, connect, add/edit/delete, selection, and orderly automatic layout as an optional action.
- A stable toolbar and zoom controls make capabilities discoverable. Empty state offers the first node, not a blank infinite canvas.
- Course and roadmap progress bars remain prominent and reconcile with underlying lessons.
- Outline/list is a real synchronized editor with all graph operations available by keyboard, not a read-only accessibility afterthought.
- Node types use shape/icon/text in addition to color. Focus, selected, prerequisite, complete, missing, and blocked states are documented when implemented.
- Destructive edge/node deletion preserves course history unless the user explicitly deletes the underlying course.

## Time insights

- Lead with today’s activity and Continue, then trend context.
- Heatmap remains a 14-week consistency view with text details and non-color intensity cues.
- Activity timeline places focus/manual/video sessions on a chronological local-day track with source, label, start/end where known, and edit action.
- Distribution bars and session history share precise durations; no fake smooth charts or unexplained percentages.
- Day/week/month remain Day/trailing 7/trailing 30. Show the actual date range.
- Empty/zero states stay calm and truthful; video and focus contributions are distinguishable.

## Embedded player

- Video owns the content region; controls are native GPUI controls and do not flash with every frame.
- Transport: play/pause, seek with elapsed/remaining, volume/mute, speed, subtitles/audio, fullscreen, and Open externally.
- Resume position, buffering, unavailable media, and errors are visible and honest.
- Keyboard shortcuts avoid stealing text input; Space/arrows/`m`/`f` are defined during implementation with discoverable help.
- Progress/watch reporting continues regardless of visual overlays and never depends on render FPS.
- Light/dark controls maintain contrast over variable video content using a documented scrim role if needed.

## Interaction rules

Every visible element answers “what can I do here?” User content is plain text. All pointer workflows have keyboard routes and visible focus. Dialog drafts survive background refreshes. Background work has explicit states. Destructive actions name their impact. Empty/demo content never invents counts or progress.

## Component registry

Navigation, buttons/inputs/menus/dialogs/toasts, progress, habit/task rows, hourglass, heatmap, activity timeline, course cards/rows, roadmap canvas and outline, node/edge editor, media player, tabs, and settings fields. Record dimensions, variants, states, and provenance here when implemented. Do not create a parallel theme/token system.

## Native verification

Inspect the running GPUI window in light and dark at default/minimum supported sizes; exercise System theme, keyboard paths, reduced motion, graph editing, and media controls at their milestones. Browser-only review cannot validate native output.
