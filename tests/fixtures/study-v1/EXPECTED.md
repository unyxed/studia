# Legacy Study v1 characterization fixtures

These trees are **synthetic** legacy Study (`version: 1`) installations for the
future read-only importer. They contain fake names, IDs, paths, URLs, and
secrets only. Never commit real user data or a real import report here.

## Fixture layout

Each fixture root mirrors the legacy locations that the importer will read:

| Fixture path | Legacy location |
| --- | --- |
| `config/study/config.json` | `$XDG_CONFIG_HOME/study/config.json` |
| `config/study/library.json` | `$XDG_CONFIG_HOME/study/library.json` |
| `config/study/notes/*.md` | `$XDG_CONFIG_HOME/study/notes/` (presence only; never read/imported) |
| `state/study/state.json` | `$XDG_STATE_HOME/study/state.json` |
| `cache/study/scan.json` | `$XDG_CACHE_HOME/study/scan.json` |
| `share/omarchy/study/data.json` | `~/.local/share/omarchy/study/data.json` |

`.gitkeep` in `empty-install` is a repository placeholder, not a legacy file.
No fixture ships media files or cover images. Root availability is **not**
encoded in the JSON metadata: importer tests may inject root availability, and
`offline-root` uses a path that is guaranteed absent on every machine
(`/mnt/study-fixture-offline/courses`). A missing legacy root is a warning, not
a reason to drop cached course/lesson metadata.

## Shared expectations and units

### IDs

Preserve every valid legacy ID exactly as a string, without trimming,
re-hashing, prefixing, or applying the old UI length limits:

- Local roots/courses/lessons: `root:relative/path`, including spaces,
  percent-free punctuation, and colon-separated root IDs (`main:Algorithms/1 - Arrays.mp4`).
- Web courses: `web:<6 hex>` (fixtures use synthetic `web:abc123`, `web:def456`,
  `web:prot999`, `web:mpv001`, `web:site01`).
- Web lessons: `<course_id>/<site>:<video_id>`.
- Roadmaps, stages, tasks, links, bookmarks, habits, logs, areas: their
  original string IDs. Newly created Studia records would use UUIDs, never
  rewritten legacy IDs.

### Timestamp units and local dates

| Where | Unit |
| --- | --- |
| `data.json` `habits[].createdAt`, `tasks[].createdAt`, `sessions[].endedAt` | integer Unix epoch **milliseconds**, UTC instant |
| ISO strings in `library.json`, `state.json`, `scan.json` (`createdAt`, `doneAt`, `readilySavedAt`, `addedAt`, `updatedAt`, `seenAt`, `last.at`, `downloads.*.at`, `scannedAt`, `fetchedAt`) | ISO-8601 with offset (fixtures use `+00:00`), parsed as UTC instants |
| Local study dates (`habits[].createdDate`, `habitLogs` keys, `sessions[].date`, `state.days` keys) | `YYYY-MM-DD` in the user's local day, preserved as calendar dates — never re-derived from UTC |
| Lesson `pos`, `duration`, session `seconds`, bookmark `at` | seconds (float or integer; bookmark `at` seconds with millisecond precision in legacy) |
| `size`, `downloads.*.size` | bytes |
| `mtimeNs` | nanoseconds |
| progress `seq` | integer, per-lesson monotonic sequence (not global) |
| `window.width`, `window.height` | pixels; legacy window state is not an app requirement and is not imported |

`DATA.md` also requires sub-second values to be rounded/normalized explicitly
when stored; fixtures intentionally include fractional positions (`300.5`,
`42.25`), bookmark `at` (`90.5`), and durations (`600.0`) to keep that visible.

### Strictness policy characterized by these fixtures

- Synthetic version is `1` everywhere.
- Unknown object fields are ignored with a warning/notice, never persisted as
  opaque blobs and never a crash.
- Duplicate IDs/entries: first valid occurrence wins; every later duplicate is
  dropped with an explicit warning. No silent deduplication or truncation.
- Invalid dates/timestamps/numbers: the offending record/field is skipped with
  an explicit warning and reason. The importer must **not** copy the source
  plugin's `Date.now()` fallback, negative/NaN coercions, or silent clamping.
- Oversized histories: **no old normalization caps**. The legacy model caps at
  30 habits, 200 tasks, 2,000 sessions, 400 habit-log days, and 24 areas;
  Studia import must preserve all valid records and report no cap warnings.
- Notes are deliberately skipped without reading their contents. Presence is
  reported (`notesPresent`, `notesSkipped`, imported = 0); files stay untouched.
- Plaintext web passwords are **never** imported, logged, or written to a
  report/database; protected sources are reported as requiring reauthentication.
  URLs containing credentials are redacted (userinfo removed/replaced) in
  reports and logs.
- Missing optional sources are warnings, never silent success.
- Legacy `window` values are ignored (reported as not imported), not treated as
  geometry requirements.
- Download registrations are copied only after their paths validate as regular
  permitted files; missing/invalid paths are warned about and never deleted.

### Machine-readable manifest

`tests/import_fixtures.rs` reads the block below and verifies that every JSON
file under this directory parses (or is deliberately malformed/non-object as
declared), that every JSON file is listed, and that every declared top-level
array count matches the file. `expect=object` compares the complete map of
top-level arrays, so newly added top-level arrays must be documented here.

```fixture-manifest
fixture=empty-install expect=no-json
fixture=duplicate-ids file=cache/study/scan.json expect=object
fixture=duplicate-ids file=config/study/config.json expect=object array.roots=1
fixture=duplicate-ids file=config/study/library.json expect=object array.roadmaps=2
fixture=duplicate-ids file=share/omarchy/study/data.json expect=object array.habits=3 array.tasks=3 array.sessions=3 array.areas=3
fixture=duplicate-ids file=state/study/state.json expect=object
fixture=full-install file=cache/study/scan.json expect=object
fixture=full-install file=config/study/config.json expect=object array.roots=2
fixture=full-install file=config/study/library.json expect=object array.roadmaps=2
fixture=full-install file=share/omarchy/study/data.json expect=object array.habits=2 array.tasks=3 array.sessions=4 array.areas=4
fixture=full-install file=state/study/state.json expect=object
fixture=invalid-timestamps file=cache/study/scan.json expect=object
fixture=invalid-timestamps file=config/study/config.json expect=object array.roots=1
fixture=invalid-timestamps file=config/study/library.json expect=object array.roadmaps=1
fixture=invalid-timestamps file=share/omarchy/study/data.json expect=object array.habits=3 array.tasks=3 array.sessions=4 array.areas=2
fixture=invalid-timestamps file=state/study/state.json expect=object
fixture=malformed-json/empty-scan file=cache/study/scan.json expect=parse-error
fixture=malformed-json/non-object-data file=share/omarchy/study/data.json expect=non-object
fixture=malformed-json/non-object-library file=config/study/library.json expect=non-object
fixture=malformed-json/syntax-state file=state/study/state.json expect=parse-error
fixture=malformed-json/truncated-config file=config/study/config.json expect=parse-error
fixture=minimal-install file=config/study/config.json expect=object array.roots=1
fixture=minimal-install file=config/study/library.json expect=object array.roadmaps=0
fixture=minimal-install file=share/omarchy/study/data.json expect=object array.habits=0 array.tasks=0 array.sessions=0 array.areas=4
fixture=minimal-install file=state/study/state.json expect=object
fixture=moved-lessons file=cache/study/scan.json expect=object
fixture=moved-lessons file=config/study/config.json expect=object array.roots=1
fixture=moved-lessons file=config/study/library.json expect=object array.roadmaps=0
fixture=moved-lessons file=share/omarchy/study/data.json expect=object array.habits=0 array.tasks=0 array.sessions=0 array.areas=4
fixture=moved-lessons file=state/study/state.json expect=object
fixture=mpv-out-of-order file=cache/study/scan.json expect=object
fixture=mpv-out-of-order file=config/study/config.json expect=object array.roots=1
fixture=mpv-out-of-order file=config/study/library.json expect=object array.roadmaps=0
fixture=mpv-out-of-order file=share/omarchy/study/data.json expect=object array.habits=0 array.tasks=0 array.sessions=4 array.areas=4
fixture=mpv-out-of-order file=state/study/state.json expect=object
fixture=offline-root file=cache/study/scan.json expect=object
fixture=offline-root file=config/study/config.json expect=object array.roots=1
fixture=offline-root file=config/study/library.json expect=object array.roadmaps=1
fixture=offline-root file=share/omarchy/study/data.json expect=object array.habits=0 array.tasks=0 array.sessions=0 array.areas=4
fixture=offline-root file=state/study/state.json expect=object
fixture=oversized-histories file=cache/study/scan.json expect=object
fixture=oversized-histories file=config/study/config.json expect=object array.roots=1
fixture=oversized-histories file=config/study/library.json expect=object array.roadmaps=0
fixture=oversized-histories file=share/omarchy/study/data.json expect=object array.habits=35 array.tasks=250 array.sessions=2100 array.areas=28
fixture=oversized-histories file=state/study/state.json expect=object
fixture=roadmap-rich file=cache/study/scan.json expect=object
fixture=roadmap-rich file=config/study/config.json expect=object array.roots=1
fixture=roadmap-rich file=config/study/library.json expect=object array.roadmaps=2
fixture=roadmap-rich file=share/omarchy/study/data.json expect=object array.habits=0 array.tasks=0 array.sessions=0 array.areas=4
fixture=roadmap-rich file=state/study/state.json expect=object
fixture=web-protected file=cache/study/scan.json expect=object
fixture=web-protected file=config/study/config.json expect=object array.roots=1
fixture=web-protected file=config/study/library.json expect=object array.roadmaps=0
fixture=web-protected file=share/omarchy/study/data.json expect=object array.habits=0 array.tasks=0 array.sessions=0 array.areas=4
fixture=web-protected file=state/study/state.json expect=object
```

## Per-fixture expectations

### `empty-install`

**Files present:** `.gitkeep` only (no legacy source files).

**Expected imported records:** all types 0. Config/library/state/scan/data missing.

**Warnings/skips:** 5 missing-source warnings (`config.json`, `library.json`,
`state.json`, `scan.json`, `data.json`); notes directory absent (0 notes
skipped). Not a silent success. No destination database may be published for
an empty legacy root unless the caller explicitly accepts an empty import.

**IDs / timestamps / units:** none.

### `minimal-install`

**Files present:** `config/study/config.json`, `config/study/library.json`,
`state/study/state.json`, `share/omarchy/study/data.json`. `scan.json` absent;
`notes/` absent.

**Expected imported records:** roots 1 (`main` -> `~/Learning/courses`);
folders 0; courses 0; lessons 0; scan cache 0; roadmaps 0; web definitions 0;
progress entries 0; last none; watch days 0; downloads 0; habits 0; habit-log
dates 0; tasks 0; sessions 0; areas 4 defaults (`Focus`, `Coding`, `Study`,
`Reading`); prefs defaults 25/5/`Focus`.

**Warnings/skips:** 1 missing optional source warning (`scan.json`); notes
directory absent (0 notes skipped); no errors for valid empty objects/arrays.

**IDs / timestamps / units:** no record IDs to preserve; defaults are not
written back over missing fields. `data.json` has no timestamped records.

### `full-install`

**Files present:** all five sources plus `config/study/notes/` containing
decoy note `53285826c6d46343.md` (synthetic SHA-1 name for
`main:Algorithms`, content marked "must never be read, imported, or modified").

**Expected imported records by type:**

| Type | Count | Notes |
| --- | --- | --- |
| roots | 2 | `main` (`~/Learning/courses`), `archive` (`~/Archive/courses`) |
| folders | 1 | `main:Algorithms` layout `course` (matches detected) |
| courses | 3 | `main:Algorithms`, `web:abc123` playlist, `web:def456` site/article course |
| lessons | 8 | 3 local video (one in chapter group `Chapters`) + 2 playlist videos + 3 site pages |
| lesson metadata overrides | 3 | two local titles/hidden/bookmarks + one article-page title |
| bookmarks | 2 | both on `main:Algorithms/1 - Arrays.mp4` (`at` 90.5 s and 12 s) |
| progress entries | 5 | positions/durations/seq/seen preserved; article page has 0/0 duration but `seen: true` |
| last playback | 1 | `web:abc123/youtube:vid00000002` |
| course watch days | 2 dates / 2 course entries | `2026-03-04` `main:Algorithms` 600 s; `2026-03-05` `web:abc123` 900 s |
| download registrations | 0 imported / 1 detected | synthetic path `/nonexistent/...mkv` is absent: warn, do not create file or delete anything |
| course tasks | 2 | 1 done (`doneAt` ISO), 1 open |
| course links | 2 | 1 `link` URL, 1 `snippet` text with `truncated: true` |
| roadmaps | 2 | `rm_0001` Backend Path; `rm_0002` empty |
| stages | 2 | Foundations (2 course refs), Practice (1 course ref) |
| stage tasks | 2 | 1 open, 1 done |
| roadmap tasks | 2 | 1 open, 1 done |
| roadmap links | 1 | `link` kind |
| web definitions | 2 | `web:abc123` playlist source; `web:def456` site source |
| web sources | 2 | 1 playlist, 1 site |
| scan cache roots | 3 | `main`, `archive`, `web` |
| cached file records | 5 | 3 local (one cached probe error) + 2 playlist durations; site pages have no file record (0 duration) |
| scan docs | 1 | `Algorithms/notes.pdf` |
| habits | 2 | `h_read`, `h_stretch` |
| habit-log dates / marks | 3 dates / 4 valid marks | `2026-01-01` 1, `2026-01-02` 2, `2026-01-03` 1 |
| global tasks | 3 | tags `study`, `health`, empty; one done |
| sessions | 4 | 2 manual (`s_0001`, `s_0002`) + 2 video (`mpv:2026-03-04:main:Algorithms`, `mpv:2026-03-05:web:abc123`) |
| areas | 4 | defaults |
| prefs | 1 | 25 focus / 5 break / last label `Coding` |

**Expected warnings/skips:**

- Notes deliberately skipped: 1 decoy note reported as present/skipped, contents
  never read, copied, or modified.
- Unknown fields ignored with notices/warnings: `futureUnknownSetting`
  (config), `futureUnknownCourseField` (course), `futureField` (habit),
  `futureStoreField` (data) — 4 notices.
- Download registration path absent: 1 warning; 0 durable download records.
- Legacy `window` (`1100x720`, unpinned): ignored/reported, not imported as an
  app requirement (1 notice).
- Cached probe error (`synthetic probe error`) on `3 - Trees.mkv`: retained as
  rebuildable cache metadata with a warning; no durable record depends on it.
- Article-only course `web:def456` uses pages-seen progress (1 of 3 seen =
  33.3%), not duration.
- Watch time must not be double-counted: `mpv:` session seconds (600 + 900 =
  1,500 s) mirror the course watch-day totals (1,500 s). Summary totals count
  the video sessions once; `state.days` drives the separate course-watch
  streak (`streakMinutes: 10`, both days meet 600 s threshold => 2-day streak).
  Daily consistency uses habits/focus/video separately as defined in `DATA.md`.
- Course `order` swaps the two local videos (Graphs before Arrays) and must be
  preserved exactly; lesson `hidden: true` on Graphs preserved.

**IDs / timestamps / units:** all IDs exact, including `web:` course/lesson
IDs and `mpv:YYYY-MM-DD:<course_id>` session IDs. `data.json` timestamps are
epoch milliseconds; library/state/scan ISO timestamps are UTC `+00:00`; local
dates are the stored `YYYY-MM-DD` values. No invalid timestamps; no duplicate
IDs.

### `malformed-json/truncated-config`

**Files present:** `config/study/config.json` (truncated JSON:
`{"version": 1, "roots": [`).

**Expected imported records:** 0.

**Warnings/skips:** fatal parse error naming `config.json`; must not substitute
default config or publish a ready database. Report error, nonzero exit/abort.
All other sources are absent (would add missing warnings only if reported).

**IDs / timestamps:** none parsed.

### `malformed-json/non-object-library`

**Files present:** `config/study/library.json` (valid JSON array `["not", "an", "object"]`).

**Expected imported records:** 0.

**Warnings/skips:** fatal "not an object" error for `library.json`; no ready
database; no fallback to empty library silently.

**IDs / timestamps:** none.

### `malformed-json/syntax-state`

**Files present:** `state/study/state.json` (invalid trailing comma:
`{"version": 1, "lessons": {"main:Course/a.mp4":},}`).

**Expected imported records:** 0.

**Warnings/skips:** fatal JSON parse error naming `state.json`; abort/rollback,
no ready database.

**IDs / timestamps:** none parsed.

### `malformed-json/empty-scan`

**Files present:** `cache/study/scan.json` (zero bytes).

**Expected imported records:** 0 (cache has no records; durable sources are
missing).

**Warnings/skips:** malformed `scan.json`. Because scan/durations are
rebuildable cache, the importer should report a loud warning and continue with
an empty cache rather than trust/parse partial data; missing durable sources
are reported as warnings. It must never silently treat malformed cache as valid
or publish corrupt cache rows. If the importer chooses a stricter fatal policy
for all malformed JSON, it must still report the parse error and never publish
a partial database.

**IDs / timestamps:** none parsed.

### `malformed-json/non-object-data`

**Files present:** `share/omarchy/study/data.json` (valid JSON string
`"not an object"`).

**Expected imported records:** 0.

**Warnings/skips:** fatal "not an object" error for `data.json`; no fallback to
empty store silently; no ready database.

**IDs / timestamps:** none.

### `duplicate-ids`

**Files present:** all five JSON sources.

**Expected imported records (raw -> imported):**

| Type | Raw | Imported | Rule |
| --- | --- | --- | --- |
| habits | 3 | 2 | keep first `dup-h`, drop second with warning; keep `h-ok` |
| habit-log marks | 4 | 3 | dedupe `dup-h` in `2026-01-01`; 2 dates kept |
| global tasks | 3 | 2 | keep first `dup-t` (`First task`, tag `a`), keep `t-ok` |
| sessions | 3 | 2 | keep first `dup-s` (600 s Focus), keep `s-ok` |
| areas | 3 | 2 | `Focus` duplicate case-insensitive; keep `Focus`, `Coding` |
| bookmarks | 2 | 1 | keep first `dup-bm` at 10 s; drop second at 20 s |
| roadmaps | 2 | 1 | keep first `rm-dup` (`First RM`) |
| stages | 2 | 1 | keep first `stg-dup` (`Stage One`) |
| stage course refs | 2 | 1 | keep first `main:Course` in `courseIds` |
| scan courses | 1 | 1 | `main:Course` |
| scan lessons | 2 | 1 | duplicate lesson ID `main:Course/a.mp4`, keep first `title: "A"` |
| cached file records | 1 | 1 | one duration record for `main:Course/a.mp4` |

**Expected warnings/skips:** 10 duplicate warnings total: duplicate habit id,
duplicate habit-log entry, duplicate task id, duplicate session id, duplicate
area, duplicate bookmark id, duplicate roadmap id, duplicate stage id,
duplicate stage course reference, duplicate scan lesson id. First occurrence
wins; subsequent duplicates dropped explicitly, never silently. (Source
`normalizeStore` does not dedupe session IDs at all and view code can
double-count duplicate stage refs; import must warn and keep canonical IDs
unique.)

**IDs / timestamps:** valid IDs kept verbatim, including `dup-h`/`dup-t`/
`dup-s`/`dup-bm`/`rm-dup`/`stg-dup` first occurrences. Epoch-ms and ISO
timestamps are valid. `habitLogs` has 2 valid local dates (`2026-01-01`,
`2026-01-02`).

### `invalid-timestamps`

**Files present:** all five JSON sources.

**Expected imported records (raw -> imported), strict skip-with-warning:**

| Type | Raw | Imported | Skipped reasons |
| --- | --- | --- | --- |
| habits | 3 | 1 | `h-bad-date` invalid `createdDate` `2026-13-40`; `h-bad-both` invalid date + non-numeric `createdAt` |
| habit-log dates / marks | 4 keys | 1 date / 1 mark | `2026-02-30` impossible date; `nope` invalid date; `2026-01-02` value not array |
| global tasks | 3 | 1 | `t-neg-ms` negative `createdAt`; `t-str-ms` non-numeric `createdAt` |
| sessions | 4 | 1 | `s-bad-date` invalid date `2026-01-32`; `s-bad-ended` negative `endedAt`; `s-zero` seconds 0 |
| areas | 2 | 1 | empty string skipped |
| bookmarks | 4 | 1 | bad ISO `createdAt`; missing `at`; negative `at` |
| roadmap tasks | 2 | 1 | done task with invalid `doneAt` `2026-99-99...` skipped; valid done task kept |
| roadmap links | 1 | 0 | `createdAt` is number `12345`, not ISO string |
| progress entries | 3 | 1 | `a` invalid `updatedAt`; `b` negative `seq` and invalid `seenAt`; `c` valid |
| last playback | 1 | 0 | invalid `at` string |
| course watch days | 3 dates | 1 date / 1 entry | invalid date key; string `"junk"` value; negative `-5` value |
| downloads | 2 | 0 | non-string `path`; valid-shaped path `/nonexistent/...` missing on disk |
| scan courses / lessons | 1 / 3 | 1 / 3 | structural metadata valid; invalid `scannedAt` warned (ignored timestamp) |
| cached file records | 3 | 2 | `a` 100 s, `c` 120 s; `b` duration -50 invalid skipped |
| prefs | 1 | defaults | `focusMinutes: 0` out of range warns -> default 25; empty `lastLabel` warns -> `Focus` |
| window | 1 | 0 | `width` string and `pinned` string ignored, not imported |

**Expected warnings/skips:** one explicit warning per skipped record/field, with
reason; never coerce via `Number()`/`Date.now()` or silently clamp negatives.
Invalid `scannedAt` on a cache root warns and omits that cache timestamp while
keeping structural course/lesson metadata. No malformed record is imported with
a fabricated date; no ready database is lost.

**IDs / timestamps:** valid IDs (`h-ok`, `t-ok`, `s-ok`, `bm-good`,
`task-good`, `main:Course/c.mp4`) are preserved exactly and imported. Invalid
records and the missing-file download registration (`good/path`, reported and
warned only, 0 Download records) are skipped. All valid epoch-ms/ISO timestamps
and local dates preserved.

### `oversized-histories`

**Files present:** all five JSON sources (large `data.json` ~2,100 sessions,
250 tasks, 35 habits, 420 habit-log days, 28 areas).

**Expected imported records:** exactly the raw counts, with **no cap**:
habits 35, habit-log dates 420 / marks 420, global tasks 250, sessions 2,100,
areas 28; config roots 1; library empty (roadmaps 0); state empty; scan empty.

**Warnings/skips:** zero cap/truncation warnings. Legacy `normalizeStore` would
drop to 30 habits / 200 tasks / last 2,000 sessions / last 400 log days / 24
areas; the importer must preserve all valid records and not silently apply
those UI caps. (If a future storage limit exists it must be an explicit reported
error, never silent truncation.)

**IDs / timestamps:** preserve `h0000..h0034`, `t0000..t0249`,
`s00000..s02099`, `Area 01..Area 28`. Task/session epoch-ms timestamps are
minute-spaced valid values; session local dates span `2025-01-01..2025-12-31`;
habit-log keys are 420 consecutive valid ISO local dates starting `2025-01-01`.

### `offline-root`

**Files present:** all five JSON sources. Config root path is
`/mnt/study-fixture-offline/courses` (guaranteed absent).

**Expected imported records:** roots 1 (offline); cached course 1
(`main:Offline Course`) with custom title/topic/readilyTag; lessons 2; cached
durations 2 (300 s, 420 s); progress entries 2 (seq 3 and 5, seen flags);
bookmarks 1 (`bm_offline_1` at 42.25 s); last playback 1; roadmaps 1; stages 1;
stage course refs 2 (1 resolved `main:Offline Course`, 1 unresolved
`main:Missing Course`); tasks/links 0; data store empty defaults (areas 4).

**Expected warnings/skips:** 1 offline-root warning (`main` unavailable; use
cached scan tree and durable metadata, do not fail and do not delete); 1
unresolved course-reference warning for `main:Missing Course` (retain as
unresolved node/reference, never count complete, never cascade-delete). No
media file is required to exist for the fixture to parse; preserving metadata
must not depend on the root being mounted.

**IDs / timestamps:** preserve `main:Offline Course`,
`main:Offline Course/01 - Intro.mp4` (custom title, hidden false, bookmark),
`main:Offline Course/02 - Next.mp4`, `rm_offline`, `stg_offline`, and
`main:Missing Course` unresolved string; `order` default scan order preserved.
State ISO timestamps UTC `+00:00`; local dates none.

### `moved-lessons`

**Files present:** all five JSON sources.

**Expected imported records:** courses 1 (`main:Course`); order list 2 IDs
(`main:Course/Moved/01 - Intro.mp4`, `main:Course/02 - Next.mp4`); resolved
scan lessons 2 with cached durations 300 s / 420 s; resolved progress 1
(`Moved/01` pos 30/300 seq 4); unresolved stale lesson metadata 1
(`main:Course/Old/99 - Gone.mp4`, custom title `Gone (custom)`, hidden true,
bookmark `bm_gone`); unresolved stale progress 1 (pos 42/600 seq 2); total
bookmarks 2 (1 on resolved moved lesson `bm_moved`, 1 on unresolved stale
lesson).

**Expected warnings/skips:** 1 unresolved lesson reference warning for
`main:Course/Old/99 - Gone.mp4` (referenced by durable `library.lessons` and
`state.lessons` but absent from scan cache): retain as unresolved record or
explicitly report; never silently delete metadata/progress/bookmarks. Moved
lesson `Moved/01 - Intro.mp4` keeps its custom title, bookmark, progress and
position in `order`. No duplicate/missing-file error for the resolved lessons.

**IDs / timestamps:** preserve exact IDs including stale unresolved ID and
custom order list; ISO timestamps UTC `+00:00`; positions/bookmark `at` in
seconds; seq preserved (4, 2).

### `web-protected`

**Files present:** all five JSON sources.

**Expected imported records:** config roots 1; course override 1
(`web:prot999` Protected Course, topic Security); scan course 1; web definition
1 (`web:prot999`); source definitions 3 (playlist, loose video, site); lessons
3 (1 playlist video 240 s, 1 loose video 120 s, 1 site page 0 s in group
`Chapter 1`); cached durations 2; progress entry 1 (`pvid0001` seen true seq 2);
state days/downloads 0; data store empty defaults (areas 4).

**Expected warnings/skips:** 3 passwords present (`synthetic-secret-password-123`,
`synthetic-secret-video-456`, `synthetic-secret-site-789`) -> **0 imported**;
each protected source reported as requiring reauthentication. Never write any
password (or hash of it) to SQLite, reports, logs, argv, or error text. 2
credential-bearing URLs (`https://fixture-user:fixture-pass@example.invalid/private-toc/`
and lesson URL `.../private-toc/page`) must be redacted/stripped of userinfo in
reports/logs (and not stored with plaintext credentials); expected report form
`https://***@example.invalid/private-toc/` or equivalent without credentials.
Passwords/source secrets are redacted from all output; report must mention
protected sources need reauthentication.

**IDs / timestamps:** preserve `web:prot999`, lesson IDs
`web:prot999/youtube:pvid0001`, `web:prot999/vimeo:000000001`,
`web:prot999/web:private-page`; definition/source ordering preserved. ISO
timestamps (`addedAt`, `updatedAt`, `seenAt`, `last.at`, `fetchedAt`,
`scannedAt`) are UTC `+00:00`.

### `mpv-out-of-order`

**Files present:** all five JSON sources.

**Expected imported records:** config roots 1; library course overrides 2
(`main:Video Course`, `web:mpv001`); roadmaps 0; scan local course 1 with 2
lessons + web course 1 with 1 lesson (total 3 lessons); cached file records 3
(600 s, 600 s, 200 s); progress entries 3; last playback 1; course watch days
2 dates / 3 course entries (`2026-06-01`: `main:Video Course` 300 s;
`2026-06-02`: `main:Video Course` 420 s + `web:mpv001` 200 s; total 920 s);
downloads 0; data habits/logs/tasks 0, sessions 4, areas 4.

**Sessions by typed source:** 3 video sessions with legacy external keys
`mpv:2026-06-01:main:Video Course` (300 s), `mpv:2026-06-02:main:Video Course`
(420 s), `mpv:2026-06-02:web:mpv001` (200 s); 1 manual/focus session
`s_manual_1` (1,500 s, label `Focus`). Typed source must not be inferred only
from the ID prefix at query time; retain `mpv:` IDs as external dedupe keys.

**Out-of-order progress sequence:** per-lesson sequences are preserved exactly
and independently: `main:Video Course/01 - First.mp4` seq **9** (updated
2026-06-01), `main:Video Course/02 - Second.mp4` seq **3** (updated
2026-06-02), `web:mpv001/vimeo:123456789` seq **12** (updated 2026-06-02).
Sequence numbers are not global timestamps and must not be renumbered by
import. Runtime playback reporting must still reject a report whose
`sequence <= stored sequence` (e.g. seq 8 or 9 for First, seq 3 for Second after
stored 3, seq 12 or lower for Clip) and ignore it without changing stored
position/seen/updatedAt; higher seq applies. (Import itself only maps persisted
state, which already holds the highest accepted sequence.)

**Warnings/skips:** none.

**Watch-time deduplication:** two-day video session seconds total 920 s
(2026-06-01: 300 s; 2026-06-02: 420 + 200 = 620 s) and `state.days` totals
match exactly (920 s two-day total; 620 s on 2026-06-02). Summary focus time
for 2026-06-02 is manual 1,500 s + video 620 s = 2,120 s, with watch time
counted exactly once (do not add `state.days` on top of video sessions).
`state.days` is used for the separate course-watch streak. All timestamps
valid: data.json epoch ms; state ISO UTC `+00:00`; local dates `2026-06-01`,
`2026-06-02`.

### `roadmap-rich`

**Files present:** all five JSON sources.

**Expected imported records:** config roots 1; library course overrides 3;
roadmaps 2 (`rm_fullstack`, `rm_empty`); stages 3 (`stg_found`, `stg_back`,
`stg_cap`); ordered stage course references 5 across 4 unique IDs:
`main:Web Basics`, `web:site01`, `main:Databases`, `main:Web Basics`
(repeated intentionally), `main:Missing Capstone` (unresolved); roadmap-level
tasks 3 (1 done); stage-owned tasks 4 (1 done); roadmap-level links 2 (1 `link`
with URL, 1 `snippet` multiline text); web definitions 1 (`web:site01` site
source); scan courses 3 (2 local + 1 site), lessons 6 (4 local video + 2 site
pages with 0 duration), cached file records 4 local durations, scan docs 0;
state progress 3 (Web Basics HTML seen/300 s, Databases SQL pos 100/500 seq 1,
site page `web:site01/web:basics` seen with 0 duration); last playback 1; watch
days 0; data store empty defaults (areas 4).

**Expected warnings/skips:** 1 unresolved course reference warning:
`main:Missing Capstone` has no course in cache; retain the course node/reference
as unresolved/blocked, never count complete, never silently delete it from the
stage. No duplicate warnings.

**Roadmap mapping expectations:** legacy stage order is preserved; future
import maps each stage to a node, each ordered course reference to a course
node connected deterministically in order, and stage-owned tasks to the stage
node while preserving owner identity. `rm_fullstack` with 3 stages maps to a
chain of 3 stage nodes with 2 deterministic chain edges (plus ordered course
nodes/edges per mapping rules); `rm_empty` has 0 stages. `main:Web Basics`
appears in Foundations and Backend; aggregated roadmap progress must deduplicate
it (count course watch/progress once, not twice). Roadmap tasks/links stay
owned by the roadmap (`rm_fullstack`), stage tasks stay owned by their stages
(`stg_found`, `stg_back`, `stg_cap`), links/snippets retain kind/title/content/
createdAt verbatim. Article-only site pages use pages-seen progress, never
duration.

**IDs / timestamps:** preserve `rm_fullstack`, `rm_empty`, all stage IDs,
`rmt-1..3`, `stt-1..4`, `rml-1..2`, course IDs `main:Web Basics`,
`main:Databases`, `web:site01`, and unresolved `main:Missing Capstone` exact.
ISO timestamps (`doneAt`, `createdAt`, state `updatedAt`/`seenAt`, scan
`scannedAt`/`fetchedAt`) are UTC `+00:00`; local dates none.
