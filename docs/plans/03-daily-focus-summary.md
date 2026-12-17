# Phases 03–05: Today, timer, and time insights

## Objective

Deliver the daily study loop as three vertical slices with trustworthy time and date behavior.

## Shared reading

Legacy `Service.qml`, `TodayView.qml`, `TimerView.qml`, `SummaryView.qml`, `HourglassVisual.qml`, `StudyModel.js`, and model tests; Studia `DESIGN.md`, data model, and architecture.

## Phase 03 slices: Today

1. Build native window navigation and shared controls/tokens, using imported data if present and honest empty states otherwise. Complete the Light/Dark/System semantic resolver and component gallery here, not as release polish.
2. Implement habit commands/queries and tests, then rows/forms for add, rename, delete, toggle, Today/Yesterday.
3. Implement task parsing/validation and golden tests for inline tags; add CRUD, done/clear, tag filters, and global tag rename/removal.
4. Add keyboard navigation, focus management, confirmations, error/loading states, and native visual review.

Do not reproduce source caps during import. New-input limits, if retained for UI safety, must be documented and must not destroy existing longer values.

## Phase 04 slices: Timer

1. Specify and test state transitions: mode × phase × action, including invalid actions.
2. Implement monotonic elapsed accounting with injectable clocks and persisted wall-clock checkpoints. Test suspend, restart before/after deadline, pause/resume, and system-clock changes.
3. Make completion logging transactional and idempotent. Natural focus logs target time; breaks log none; manual focus/stopwatch logging enforces the minimum; reset discards.
4. Add focus areas and historical-label rename semantics.
5. Build GPUI controls, standard desktop notifications, and the signature hourglass. Reduced motion is functional, not just slower animation.

Record restart presentation and timezone/DST decisions in an ADR before coding recovery.

## Phase 05 slices: Time insights

1. Implement manual session CRUD with 1–1440 minute validation and local-date selection.
2. Port model aggregation golden tests for Day, trailing 7, and trailing 30 dates, per-label totals, counts, and consistency.
3. Implement both streak algorithms separately; video watch uses typed source identity and dedupe keys, not string-prefix logic in new code.
4. Build summary controls and accessible 14-week heatmap with text alternatives to color-only information.
5. Build a chronological activity timeline and editable session history with source-aware presentation.
6. Test local midnight, DST transitions, leap dates, empty data, mixed sources, edits, and deletion.

## Acceptance

- Daily changes survive restart and match source golden behavior except documented replacements.
- No UI tick determines elapsed duration and no path can duplicate a focus session.
- Timer remains accurate when its view is closed and recovers predictably from process/system interruption.
- Summary totals reconcile with underlying sessions and distinguish the two streak models.
- All primary flows are keyboard-usable, reduced-motion aware, and inspected in the native window.
