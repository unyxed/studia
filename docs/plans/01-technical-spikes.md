# Phase 01: Feasibility and interaction spikes

## Objective

Retire the highest implementation risks before locking schema and production UI. Spikes use synthetic data, live outside release code, and produce evidence—not feature claims.

## 1. Embedded playback spike (highest priority)

Read ADR 0004 and complete `docs/spikes/embedded-playback.md`. Record exact GPUI/interop/libmpv/wgpu commits and versions, GPU/driver/Wayland session, chosen render path, thread ownership, buffer fences, and shutdown ownership.

`gpui_interop` 0.2.1 is not compatible with pinned GPUI 0.3.0. Evaluate a narrow GPUI/fork + GL/EGL→DMA-buf/wgpu bridge against a measured software or other backend. Keep core `unsafe_code = "forbid"`; isolate any necessary unsafe FFI in a separate adapter with an ADR.

Required real-hardware matrix: local video in a GPUI view; play/pause/seek/volume; resize/fullscreen; subtitle/audio track enumeration; repeated open/close/reopen; replacement during playback; suspend/resume; clean process exit; frame pacing; UI stalls. External mpv must remain independently shippable.

Stop and ask the owner if the gate fails or requires replacing GPUI.

## 2. Roadmap interaction spike

Build a disposable native canvas using synthetic nodes/edges. Prove selection, node drag, dependency connect, pan/zoom, progress bars, and an outline that edits the same dependencies. Test cycle rejection, cross-roadmap rejection, all-predecessor Continue, deterministic topological ties, missing content, and stale aggregate revisions.

Do not port Quiet’s general whiteboard. Reuse interaction concepts only and record provenance.

## 3. Theme/component spike

Implement semantic Light/Dark/System resolution, including `canvas`, `surface`, `ink`, `secondary`, `accent`, `danger`, `on_accent`, `focus`, and `scrim`. Test system changes where supported. Create a small native component gallery for buttons, fields, menus, dialogs, progress, focus, disabled/error states, and graph/media surfaces. Measure contrast and inspect both themes.

## Exit evidence

- Completed spike documents with measurements and unsupported cases.
- ADR 0004 accepted/revised only after playback proof.
- Screenshots/captures for canvas and component gallery in both themes.
- No spike-only dependencies or synthetic content in the production window.
