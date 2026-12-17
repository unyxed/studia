# ADR 0002: Persistence and import

- Status: Accepted
- Date: 2026-12-17

## Context

Legacy state is spread across JSON configuration, library, state, cache, Markdown notes, and the Omarchy plugin data store. Concurrent mpv reports and timer state make ad-hoc whole-file JSON writes increasingly risky in a standalone app.

## Decision

Use SQLite as Studia’s canonical standalone database, accessed through a small storage layer with explicit migrations. Notes and Quiet MD integration are on hold by owner decision; legacy note files remain untouched and are reported as deliberately skipped. Build a separate read-only importer for the other legacy files. Do not maintain bidirectional compatibility or share live files with the plugin.

## Consequences

Transactions, queries, and migrations become explicit. The importer needs ID mapping and deduplication tests. SQLite does not replace media files, downloads, covers, or user documents. Import must be idempotent and must report records that cannot be mapped safely.
