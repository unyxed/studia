# Embedded playback spike record

Status: **not started**. This template must be completed with evidence before ADR 0004 is accepted.

## Environment

- Date/operator:
- Studia base commit and spike diff:
- OS/compositor/session (`echo $XDG_SESSION_TYPE`):
- GPU/driver:
- GPUI and platform versions/commits:
- wgpu version/commit:
- libmpv version and available render APIs:
- Any interop/fork commit and patch:
- Rust toolchain:

## Candidate paths evaluated

Document GL/EGL→DMA-buf/wgpu, software/other backends, rejected approaches, and why. `gpui_interop` 0.2.1 + `bite-gpui` is not evidence of GPUI 0.3 compatibility.

## Ownership and safety

- Decode thread:
- Render owner/thread:
- Callback behavior (wake only):
- Buffer allocation and fences/reuse:
- Active playback session/generation fencing:
- Resize/fullscreen ownership:
- Shutdown/reopen sequence:
- Unsafe/FFI adapter boundary:

## Test matrix

| Test | Evidence/result |
| --- | --- |
| Video truly inside GPUI view | pending |
| Play/pause/seek/volume | pending |
| Subtitle/audio track enumeration and switch | pending |
| Resize and fullscreen | pending |
| Resume/progress/watch-time reconciliation | pending |
| Repeated open/close/reopen | pending |
| Replace media during playback | pending |
| Suspend/resume | pending |
| Clean app/process shutdown | pending |
| Frame pacing (measure, do not estimate) | pending |
| Main-thread stalls (measure) | pending |
| Memory/GPU resource stability | pending |
| Missing/corrupt media and driver failure | pending |
| External mpv fallback unaffected | pending |

## Unsupported cases and dependencies

List build/runtime requirements, driver limitations, codecs/tracks/fullscreen gaps, and maintenance cost.

## Decision

Accepted/rejected path, ADR update, owner escalation if required, and exact next production slice.
