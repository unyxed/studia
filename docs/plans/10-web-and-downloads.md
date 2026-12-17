# Phase 10: Web courses and downloads

## Objective

Complete remote learning sources with bounded processes, secure fetching, recoverable downloads, and filesystem-safe destructive operations.

## Slices

1. Implement yt-dlp flat playlist/single-video extraction with timeout/output ceilings and refresh generations. Preserve old trees on failure and disappeared entries as unavailable.
2. Port tutorial-site TOC tests: same-host links, main/article preference, heading chapters, navigation exclusion, entry/response limits.
3. Preserve HTTPS/public-IP policy, DNS/redirect validation, byte/time caps, and image limits. Add hostile-network tests before remote covers.
4. Add web sources, loose-video dedupe, article browser opening/manual seen state, and downloaded-file fallback for both playback backends.
5. Implement resumable sequential downloads, collision-resistant sanitized names, immediate completed-file registration, observable progress, process-group cancellation, and restart recovery.
6. Implement stop-before-delete, PID-reuse protection where applicable, canonical regular-file/non-symlink checks, root containment, and web-course cascade cleanup.
7. Decide secure protected-source storage. Never import plaintext legacy passwords; pass secrets through protected channels and redact logs/reports.

## Acceptance

Refresh failures retain data; downloaded lessons remain playable offline; hostile URL/path and output/time-limit tests pass; cancellation/deletion cannot escape the configured root; protected-source decisions and failure UX are documented.
