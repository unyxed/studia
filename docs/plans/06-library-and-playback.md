# Phases 06–07: Local library and external playback

## Objective

Make local courses reliable to browse and resume while treating filesystem changes and asynchronous reports as normal conditions.

## Shared reading

Legacy `scan.py`, `probe.py`, `covers.py`, `progress.py`, `player.py`, `view.py`, `ops.py`, `mpv/study.lua`, and library/course QML views.

## Phase 06 slices: Local library

1. Implement library roots, folder layouts, accepted video types, dotfile/symlink-directory policy, natural ordering, chapters, loose videos, and `.study-web` exclusion.
2. Run scans and bounded ffprobe work off the UI thread. Use generation IDs so stale scans do not replace newer state. Never hold SQLite transactions during traversal/probing.
3. Cache durations by file size/mtime identity; retain durable course/progress data when caches vanish or roots go offline.
4. Port and extend move detection: unique name+size first, then unique size only. Test ambiguous moves and ensure bookmarks/order/progress survive only safe matches.
5. Build library/course views, topic/accent-insensitive search, filters, covers, offline states, manual/full scan feedback, course editing, and lesson operations.
6. Implement visible/available video-duration and article-page progress formulas and Continue selection as pure tested domain logic.

## Phase 07 slices: External playback

1. Implement executable discovery and concrete process adapter with argv arrays, timeouts, bounded output, and useful errors.
2. Package and adapt the Lua companion. Own the mpv IPC runtime socket, single shared player behavior, replacement options, and detached lifecycle without Omarchy paths.
3. Implement report validation: finite values, duration clamping, EOF, monotonically increasing sequence, seen threshold, resume rewind, finish margin, and keep-last.
4. Account actual unpaused/non-buffering watch time. Deduplicate reports and daily video credit; test report bursts, duplicates, shutdown, replacement, restart, and >6-hour anomalies.
5. Add bookmark CRUD/play, mpv chapter integration and `b` binding, global/course Continue, and desktop error notifications.
6. Verify no password appears in process argv, logs, reports, or SQLite when protected playback is introduced later.

## Acceptance

- UI stays responsive during large scans and missing tools degrade only related actions.
- Offline and cache-deletion tests retain durable metadata/progress.
- Ambiguous file moves never reassign progress.
- Out-of-order reports cannot rewind position or replace last playback; seen/unseen and resume match golden cases.
- Watch time and summaries neither double-count nor lose bounded valid intervals.
- Native library/course/playback flows receive visual and keyboard review.
