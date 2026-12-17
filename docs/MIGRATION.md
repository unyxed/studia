# Legacy Study import

## Contract

Import is an explicit, one-way operation from the Omarchy plugin’s data into a new Studia database. It is never triggered merely by launching the app. Studia does not watch, update, lock, or write legacy files afterward.

The initial interface should be a CLI such as:

```bash
studia import --from /path/to/copy-of-legacy-root --dry-run --report import-report.json
studia import --from /path/to/copy-of-legacy-root --report import-report.json
```

A GUI wizard may call the same service later. Path discovery can reproduce standard XDG locations only when the user confirms them; tests use explicit fixture roots and environment overrides.

## Source files

Read, as available:

- `~/.local/share/omarchy/study/data.json`
- `$XDG_CONFIG_HOME/study/config.json` and `library.json`
- `$XDG_CONFIG_HOME/study/notes/*.md` only to report their presence as deliberately skipped; do not read their contents
- `$XDG_STATE_HOME/study/state.json`
- `$XDG_CACHE_HOME/study/scan.json` and cached covers
- Download registrations and `.study-web` relationships, without executing media or scripts

Document in the report which files were found. Missing optional sources are warnings, not silent success.

## Safety and atomicity

1. Resolve and open sources read-only. Never follow a source path into an unintended write.
2. Refuse an existing non-empty Studia destination. Repeat imports into the same database are not merge operations.
3. Dry-run performs parsing, validation, mapping, and counts without creating the final database.
4. Stage the new database in the destination filesystem. Use one SQLite transaction for durable records.
5. On any error, roll back and clean only Studia-created staging files. Sources remain byte-for-byte unchanged.
6. Publish the database only after all required mapping succeeds; never expose a partial database as ready.
7. Write a report containing counts, warnings, skipped records and reasons, source versions, and destination schema version. Redact URLs with credentials and all passwords.

## Mapping rules

- Preserve valid legacy IDs, local dates, event timestamps, order, progress sequences, seen state, bookmarks, roadmap references, and download paths.
- Map each legacy roadmap/stage to nodes, each ordered course reference to a course node connected in deterministic order, and stage-owned tasks/links to their corresponding stage node. Preserve legacy owner identity so references are not ambiguous.
- Do not silently apply plugin normalization caps (30 habits, 200 tasks, 2,000 sessions, etc.) during import. Invalid records are reported with explicit reasons.
- Never import plaintext web passwords. Report that protected sources require reauthentication.
- Map legacy `mpv:` session IDs to typed video-source records while retaining a unique external key for deduplication.
- Import both focus sessions and course watch-day data without double-counting watch time in summaries.
- Do not import notes. Report their presence as deliberately skipped without reading or changing them; a future notes/Quiet MD decision is required first.
- Import valid scan/duration information only as cache. Durable records remain valid if the cache is deleted.
- Preserve custom lesson titles/order/hidden state and course metadata even when a referenced file is temporarily offline.
- Missing courses/lessons referenced by durable metadata should be retained as unresolved records or explicitly reported, not silently cascade-deleted.

## Required tests

Create synthetic golden fixtures covering: empty install; full install; malformed JSON; unknown fields; duplicate IDs; invalid dates/timestamps; oversized histories; missing/offline roots; local and web courses; moved lessons; article courses; deliberately skipped notes; downloads; protected sources; out-of-order mpv progress; and both streak datasets.

For each fixture verify dry-run writes nothing, report counts are accurate, source hashes do not change, destination rejection works, rollback leaves no ready database, and imported queries preserve the expected behavior. Run at least one manual import against a **copy** of real data before calling migration complete; never commit that data or its identifying report.
