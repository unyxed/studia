# Extending Studia

Studia should grow by adding coherent capabilities, not by adding special cases to a window or a giant service.

## Feature checklist

Before implementing a new idea:

1. Write the user outcome and whether it belongs in the current release.
2. Identify the owning feature module and the domain entities/invariants.
3. Decide whether the data is durable, user-owned, cache, or runtime state.
4. Add a forward SQLite migration and importer/export considerations if durable.
5. Define typed commands, queries, and revisioned events/snapshots.
6. Keep filesystem/network/process/media implementations behind platform seams.
7. Build a headless domain test before UI.
8. Add light/dark tokens, keyboard behavior, reduced motion, empty/error/loading states.
9. Update parity/product/roadmap/ADRs and the handoff.

## Module pattern

Prefer feature-oriented vertical modules over global buckets of unrelated functions:

```text
features/today/{domain,commands,repo}
features/roadmap/{domain,commands,repo}
features/playback/{domain,commands,repo}
ui/today, ui/roadmap, ui/playback
platform/mpv, platform/web, platform/notifications
migrations/ (centrally ordered across all features)
```

A feature may start as one file and become a directory when it grows. Shared code must have at least two real consumers and a stable meaning. Do not create generic `utils`, universal repository traits, event buses for everything, or a plugin engine speculatively.

## Compatibility rules

- Never change an existing migration after release.
- Add fields with explicit defaults and preserve legacy import identity.
- Version persisted external formats and integration payloads.
- Commands validate ownership and invariants even if the UI already does.
- Snapshots use revisions; background jobs use generations and stable entity IDs.
- New themes use semantic roles, never component-specific raw colors.
- New roadmap node types must define progress, Continue, import, and outline behavior.
- New playback backends must preserve the same progress/reporting contract; UI must not depend directly on libmpv.

## When to split crates

The single package is intentional. Consider a workspace only for independently reusable core crates, compile-time isolation that solves a measured problem, or a media backend with materially different build requirements. Record the tradeoff in an ADR first.

## When to add dependencies

Justify maintained status, license, platform support, build cost, and why a small standard-library/current-dependency solution is insufficient. Pin media/GPU integration versions exactly and commit the lockfile.
