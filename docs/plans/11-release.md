# Phase 11: Settings, polish, and release

## Objective

Turn feature parity into a dependable standalone Linux application.

## Slices

1. Complete roots, player, resume, seen threshold, report interval, course streak, web, subtitle/audio, download, theme, and reduced-motion settings with validation.
2. Add tool diagnostics for mpv/ffprobe/yt-dlp and actionable install/error guidance. No Omarchy command may remain.
3. Audit window sizing, pin/always-on-top feasibility, dialogs, menus, notifications, keyboard focus, accessibility labels, text scaling, and minimum supported viewport.
4. Inspect actual native captures at default/minimum sizes and with long/malformed user content. Run the project design skill review, fix findings, and record any unverified environment limitations.
5. Rehearse import from a copy of real data, schema backup/restore, interrupted import recovery, cache rebuild, offline roots, app restart during timer/playback/download, and update migration.
6. Add application icon, Linux desktop entry, packaging/build instructions, README install/use/troubleshooting, license notices for adapted assets/scripts, and a versioned changelog.
7. Resolve every parity inventory row and complete clean-build verification.

## Release gate

- Fresh install works without Omarchy or a Python runtime.
- Optional import is accurate, reported, and nondestructive.
- No open critical/high data-loss, secret-leak, unsafe-delete, or SSRF defects.
- Full tests, formatting, clippy, build, and native smoke tests pass.
- Primary workflows are keyboard usable and reduced-motion aware.
- Documentation matches actual behavior and known limitations.

## Post-1.0 candidates

System tray/global shortcuts, cloud sync/export, additional platforms, plugin APIs, and other expansion are not allowed to delay or destabilize the standalone Linux release.
