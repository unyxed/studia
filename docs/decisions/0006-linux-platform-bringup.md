# ADR 0006: Linux platform bring-up

- Status: Accepted
- Date: 2026-12-17

## Context

The initial GPUI scaffold stayed alive without showing a compositor window. Three independent investigations and A/B runs proved that `gpui_platform` had neither Linux backend feature, so its headless windows returned success while discarding drawing. After enabling backends, the real window exited because upstream `.SystemUIFont` did not resolve on the host.

## Decision

Enable `gpui_platform` features `wayland` and `x11` explicitly. Initialize `env_logger`, set a stable title/application ID, and use Liberation Sans in the scaffold pending a platform-aware font resolver. Do not vendor GPUI for this issue.

## Verification

The corrected application appeared in Hyprland as a mapped, visible native Wayland client (`io.github.unyxed.studia`, title `Studia`) and a pixel capture showed the rendered title and tagline. Formatting, tests, clippy, and compilation passed afterward.

## Consequences

Removing backend features can silently reintroduce headless behavior. Native smoke verification must inspect an actual client and rendered pixels, not merely a running process. Theme work owns a portable font-selection solution.
