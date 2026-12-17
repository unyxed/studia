# ADR 0005: Themes and project visibility

- Status: Accepted
- Date: 2026-12-17

## Decision

Studia supports light, dark, and system themes through one semantic token contract. No component chooses raw theme-specific colors. The repository is private and proprietary/all rights reserved until the owner explicitly chooses another license or visibility.

## Consequences

Every visual feature requires both theme pairs and system-resolution testing. Dependency licenses remain independent and need notices during packaging. Do not publish crates or make the repository public without explicit permission.
