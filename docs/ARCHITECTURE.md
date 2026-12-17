# Architecture

## Shape

One Cargo package, one UI-independent library, and one GPUI executable. Do not create a workspace until a concrete need exists.

```text
src/
  lib.rs                 core exports; no GPUI dependency
  features/<name>/       domain, commands/queries, repositories per feature
  storage/               connection owner, centrally ordered migrations
  import/                read-only legacy readers, mapping, reports
  platform/              media/ffprobe/yt-dlp, filesystem, notifications, themes
  main.rs                process startup and GPUI window creation
  ui/                    views, components, theme; depends on core
migrations/              ordered, immutable SQL migrations
tests/                   integration and golden fixtures
assets/                  application icons and packaged mpv companion script
```

Only `lib.rs` and `main.rs` exist in the scaffold. Add modules with the milestone that needs them; this tree is a boundary guide, not a request to create empty files.

## Dependency direction

`ui -> services -> domain`, with `services -> storage/platform/import`. Domain code depends on neither GPUI nor storage implementations. Storage and platform code may depend on domain types. UI never executes SQL or spawns tools directly.

Avoid trait-per-module design. Introduce traits at actual test/platform seams such as clocks and process execution; concrete repositories and services are appropriate initially.

Within those boundaries, organize by feature (`today`, `roadmap`, `playback`, `library`) rather than letting unrelated behavior collect in global modules. Prefer `features/<name>/{domain,commands,repo}` plus `ui/<name>`; keep migrations centrally ordered. A feature starts small and splits only when useful. Follow `docs/EXTENDING.md`; extensibility comes from stable domain contracts and migrations, not a speculative plugin engine or serialized command bus. Editor mutations carry expected aggregate revisions to reject stale writes.

Themes resolve Light/Dark/System into one semantic token contract in the UI layer. Domain and persistence store the preference, never resolved colors. Components consume roles only and are verified in both pairs.

## Application runtime

- GPUI owns rendering and user interaction on the main thread.
- A dedicated storage worker owns the single `rusqlite::Connection`. Other threads never share it.
- SQLite uses foreign keys, WAL mode, and a busy timeout. All migrations and multi-entity writes are transactional.
- Commands return typed results or snapshots. Snapshots carry a monotonically increasing revision.
- Scans, web refreshes, downloads, and probes have generation IDs. A completion is discarded if its generation is stale or its owning entity changed.
- Never hold a database transaction during network I/O, directory traversal, probing, subprocess execution, or user confirmation.
- Closing the window must not strand uncontrolled jobs. Define which jobs are detached by design and make their state recoverable after restart.

## Timer model

The timer is application-owned, not view-owned. Running elapsed time uses a monotonic clock: saved accumulated duration plus the current monotonic delta. Wall-clock checkpoints support restart and suspend recovery. Rendering ticks never determine elapsed time.

Countdown completion is an atomic domain transition with a unique session outcome. Focus completion logs the target duration exactly once, including if the app was suspended or restarted past the deadline. Breaks never create focus sessions. Manual elapsed-time logging has one explicit transaction. Product decisions for restart display and cross-timezone behavior must be tested and documented in the timer phase.

## Data classes

1. **Durable user data:** habits, logs, tasks, sessions, preferences, course metadata, progress, bookmarks, roadmaps, links, and download registrations. SQLite is canonical.
2. **User-owned files:** course media, documents, and downloads. Never silently move or delete source media. Notes are on hold and have no storage integration.
3. **Rebuildable caches:** scans, durations, source responses, and covers. Store under XDG cache paths or clearly marked cache tables; durable progress must survive cache deletion.
4. **Ephemeral runtime:** lock files, mpv IPC sockets, job cancellation, and active process IDs. Store under XDG runtime paths.

Use XDG directories with `studia` as the application folder. Never default to the legacy `study` or `omarchy/study` locations except when reading an explicitly requested import.

## External integrations

Launch processes with executable and argument arrays, never shell interpolation. Enforce timeouts and output ceilings. Keep passwords out of argv, logs, error messages, and SQLite; secure storage is a separate product decision.

- **Playback core:** backend-independent play/pause/seek/volume/speed/track state, `PlaybackSession` identity, deduplicated watch intervals, session-scoped sequence numbers, active-session fencing, bookmarks, and errors. Both embedded and external backends feed one accounting pipeline. UI never calls libmpv directly.
- **External mpv:** shared JSON IPC socket and packaged Lua companion; out-of-order report rejection and safe lesson identity are core invariants.
- **Embedded media:** isolate native/libmpv/GPU interop behind the playback backend. Phase 01 must prove compatibility among exact GPUI, interop, render API, Wayland, and driver versions before production integration. No overlaid foreign window or main-thread decode/render calls.
- **ffprobe:** cached duration probing keyed by stable file identity and modification metadata.
- **yt-dlp:** bounded metadata extraction, streaming options, resumable downloads, cancellable process groups.
- **Direct web fetch:** preserve source defenses: HTTPS/public-IP policy, DNS/redirect validation, response caps, and image dimension caps. Do not replace this with an unrestricted HTTP client.
- **Notifications/open/clipboard:** Linux desktop adapters with graceful fallback; no Omarchy-specific commands.

## Testing strategy

- Pure domain tests for dates, tags, summaries, both streaks, timer transitions, roadmap cycles/progress/Continue, playback state, course progress, and natural ordering.
- Golden legacy fixtures for normalization and import; fixture data must be synthetic, not private user data.
- SQLite migration and transaction tests on temporary directories.
- Fake process/runner tests for IPC, probing, extraction, cancellation, bounded output, and errors.
- Security tests for hostile URLs, path traversal, symlink deletion, and secret redaction.
- GPUI smoke tests where supported plus actual native visual inspection in light/dark/system themes for UI milestones.
- Embedded-media feasibility and lifecycle tests on real hardware before accepting the embedded implementation.
- Characterization tests may be run against the read-only plugin to clarify behavior, but shipped tests cannot depend on that absolute path.

## Dependency policy

GPUI and `gpui_platform` are exactly pinned at `0.3.0`; commit `Cargo.lock`. `gpui_platform` must keep `wayland` and `x11` features: its defaults otherwise select a silent headless fallback even though the core `gpui` features have similar names. The scaffold explicitly uses Liberation Sans because upstream `.SystemUIFont` does not resolve on the owner’s Linux host; replace this with a tested platform font resolver during theme/component work rather than vendoring GPUI. The tested toolchain is Rust/Cargo `1.100.1`, edition 2024. Add native dependencies by milestone, preferring small well-maintained crates. Record significant runtime or storage changes in an ADR.
