# Phase 09: Embedded player

## Objective

Turn the accepted Phase 01 media path into a production backend without changing progress semantics or weakening external mpv.

## Prerequisites

ADR 0004 is accepted with measured evidence. External playback and the backend-independent accounting pipeline already work. Unsafe/FFI isolation and exact dependency pins are documented.

## Slices

1. Implement media lifecycle ownership, render wakeups, buffer fences, cancellation, repeated teardown/reopen, and generation fencing against stale callbacks.
2. Build the in-view GPUI video surface and controls: play/pause, seek/elapsed/remaining, volume/mute, speed, subtitles/audio, fullscreen, and Open externally.
3. Feed embedded events into the same `PlaybackSession`, watch intervals, sequence, resume, seen, and summary pipeline as external mpv. Render FPS never determines watch time.
4. Add keyboard shortcut help, focus behavior, buffering/unavailable/error states, and backend preference/fallback.
5. Test long sessions, seeking across chapter boundaries, replacement, suspend/resume, fullscreen transitions, repeated open/close, app exit, driver failures, and low-performance fallback.

## Acceptance

The full ADR capability matrix passes on real Wayland hardware with acceptable frame pacing and no UI stalls/leaks. Both backends reconcile identical progress/watch-time expectations. No overlaid external window is presented as embedded playback.
