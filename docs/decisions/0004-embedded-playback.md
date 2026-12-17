# ADR 0004: Embedded playback architecture

- Status: Proposed pending Phase 01 feasibility gate
- Date: 2026-12-17

## Context

The user requires proper in-app video playback. GPUI 0.3 uses GPU rendering; libmpv playback and its render API must integrate without blocking or fighting GPUI’s renderer. `gpui_interop` offers external GPU texture primitives but targets `bite-gpui`, not pinned `gpui` 0.3.0; it is not drop-in. Pinned GPUI lacks its Linux DMA-buf composition path and installed libmpv exposes OpenGL/software rather than wgpu. Compatibility must be proven rather than assumed.

## Decision

Keep playback state/progress independent of renderer. Retain external mpv as a fully supported backend. Timebox a native embedded-player spike before building the media UI. Prefer a zero-copy libmpv render-to-texture approach integrated through a supported GPUI external-texture path on Linux/Wayland. A separate mpv window positioned over the app is not embedded playback.

## Feasibility gate

The spike must show video inside a GPUI view with resizing/fullscreen, seek/pause/volume/tracks, progress callbacks, repeated reopen/teardown, clean shutdown, no main-thread stalls, and acceptable frame pacing on the owner’s real Wayland hardware. Callbacks only wake the render owner; fences govern buffer reuse. A GPUI/fork plus GL/EGL→DMA-buf/wgpu bridge and a measured software/other backend are candidate paths, not assumed solutions. Core `unsafe_code = "forbid"` remains; any required FFI/unsafe code needs a narrow separately isolated adapter and explicit ADR exception. Document build/runtime dependencies and fallback behavior. If this cannot be achieved safely, record the limitation and ask the owner before changing the 1.0 requirement or UI framework.

## Consequences

Media code may require exact dependency pins and isolation from core. Rendering, decode, audio, subtitles, fullscreen, and lifecycle tests are necessary. The application must never regress external playback while experimenting.
