# Plugin parity inventory

Source: `/home/unyxed/.config/omarchy/plugins/unyxed.study`, commit `32034f567c0cacf05190259c42cca8889833c0b9`. This is a behavior inventory, not an instruction to reproduce QML structure or bugs. Status values: **planned**, **implemented**, **verified**, **replaced**, **deferred**, **excluded**. Everything begins planned unless noted below.

## Explicit platform replacements

| Source behavior | Standalone disposition |
| --- | --- |
| Omarchy bar widget and mouse shortcuts | Replaced by native window/app launcher; optional tray is post-1.0 |
| Long-lived QML service | Replaced by application-owned Rust services |
| Omarchy notification command | Replaced by standard Linux desktop notifications |
| Shell colors/type/reduced-motion | Replaced by Studia semantic tokens and settings |
| Python CLI process bridge | Replaced by typed Rust commands and background jobs |
| Live shared legacy files | Excluded; one-time read-only import only |

## Daily workspace

| Behavior | Source | Status |
| --- | --- | --- |
| Create/rename/delete/toggle habits; Today/Yesterday | `TodayView.qml`, `Service.qml` | planned |
| Habit streak and created-date rules | `model/StudyModel.js` | planned |
| Tasks with inline `#tag`, explicit tags, edit/done/clear | `TodayView.qml`, `TaskRow.qml` | planned |
| Tag filtering and global rename/removal | `TodayView.qml`, model helpers | planned |
| Source normalization limits and edge cases | model normalization/tests | replaced by validated import without silent caps |

## Timer

| Behavior | Source | Status |
| --- | --- | --- |
| Focus/Break/Stopwatch; idle/running/paused/done | `Service.qml`, `TimerView.qml` | planned |
| Pause/resume/reset, mode transition, log elapsed time | same | planned |
| Focus and break presets/custom durations | same | planned |
| Areas add/rename/delete; rename updates historical labels | same | planned |
| Natural focus logs target; break logs nothing; manual minimum 5 s | `Service.qml` | planned |
| Dot-matrix hourglass in timer/navigation; reduced motion | `HourglassVisual.qml`, `Sidebar.qml` | planned |
| Completion notification | Omarchy-specific call | replaced |
| Volatile active timer | `Service.qml` | replaced by tested recovery semantics |

## Summary

| Behavior | Source | Status |
| --- | --- | --- |
| 14-week heatmap and current/best consistency streak | `Heatmap.qml`, model | planned |
| Day/trailing-7/trailing-30 totals, session counts, per-label bars | `SummaryView.qml`, model | planned |
| Add/edit/delete manual entries, 1–1440 minutes | same | planned |
| Video watch sessions included without duplicate credit | model and `cli.py` mirror | planned |
| Separate configurable course-watch streak | `lib/study/progress.py` | planned |

## Local library and courses

| Behavior | Source | Status |
| --- | --- | --- |
| Multiple roots, offline banners, automatic/manual/full scans | `LibraryView.qml`, `Panel.qml`, `scan.py` | planned |
| Topic grouping/filter/search, cover and Continue cards | `LibraryView.qml`, `CourseCard.qml` | planned |
| Folder layouts, recursive chapters, loose videos, natural sort | `scan.py` | planned |
| Duration cache by file metadata; bounded parallel ffprobe | `scan.py`, `probe.py` | planned |
| Move detection preserving metadata/progress | `scan.py` | planned |
| Course edit: title/topic/cover/layout/Readily tag | `CourseEditDialog.qml`, `ops.py` | planned |
| Lessons rename/reorder/hide/watched/replay; suspect filtering | `LessonRow.qml`, `LessonsTab.qml` | planned |
| Course total/watched/remaining and article-page progress | `lib/study/view.py` | planned |
| Global/course Continue and resume edge cases | `lib/study/view.py`, `progress.py` | planned |

## Playback and owned content

| Behavior | Source | Status |
| --- | --- | --- |
| Shared mpv IPC, play/resume, detached lifecycle | `player.py` | planned |
| Packaged Lua periodic/EOF/shutdown reports and bookmark key | `mpv/study.lua` | planned |
| Sequence rejection, keep-last, clamping, finish margin | `progress.py`, `player.py` | planned |
| Bookmark add/edit/delete/play and mpv chapters | `ops.py`, Lua companion | planned |
| Course tasks, links/snippets, local documents | QML tabs and `ops.py` | planned |
| Course Markdown notes with external-change conflict handling | `ops.py`, `cli.py` | deferred; owner uses Quiet MD, discussion required |
| Ordered roadmaps/stages/courses, owned tasks/links | `RoadmapView.qml`, `StageCard.qml`, `ops.py` | planned |
| Deduplicated roadmap progress and ordered Continue | `view.py` | planned |
| Optional Readily integration | `readily.py`; UI currently disabled | planned; product decision due in phase 04 |

## Web and downloads

| Behavior | Source | Status |
| --- | --- | --- |
| YouTube/Vimeo video/playlist imports via yt-dlp | `web.py`, `WebAddDialog.qml` | planned |
| Public tutorial-site TOC import/grouping | `web.py`, `tests/test_web.py` | planned |
| Refresh with stale-tree retention and unavailable entries | `web.py`, `scan.py` | planned |
| Streaming quality/audio/subtitle options | `player.py`, settings | planned |
| Resumable course download, progress, stop, delete | `downloads.py` | planned |
| Safe deletion and web-course cascade cleanup | `downloads.py`, `ops.py` | planned |
| Password-protected sources without argv disclosure | `cli.py`, `player.py`, `web.py` | planned; secure persistence decision required |
| SSRF/redirect/size/image limits | `web.py`, `covers.py` | planned |

## Settings and operational behavior

| Behavior | Source | Status |
| --- | --- | --- |
| Roots/player/resume/threshold/report/streak settings | `SettingsView.qml`, `store.py` | planned |
| Web quality/download/subtitles/audio/refresh settings | same | planned |
| Resizable window and optional pin | `Panel.qml`, `ResizeGrip.qml` | planned where GPUI/platform supports it |
| File watching plus refresh without losing dialog drafts | `Panel.qml`, `StudyEngine.qml` | replaced by revisioned app updates |
| Concurrent safe persistence | legacy split JSON/flock | replaced by SQLite worker/transactions |
| Readily backend-only behavior | `ops.py`, `cli.py` | planned as explicit UI or documented exclusion |
| Notes backend-only behavior | `ops.py`, `cli.py` | deferred; no import/editor/integration without owner approval |

## Known source test gaps to close

Timer transitions, concurrent writes, operations, move detection, mpv ordering, download cancellation/deletion, secret handling, roadmaps, SSRF, and interaction flows need new tests. Existing JS/Python tests are useful characterization references but are not sufficient acceptance evidence for the rewrite.
