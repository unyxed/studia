# ADR 0001: Standalone foundation

- Status: Accepted
- Date: 2026-12-17

## Context

Studia reimplements an Omarchy plugin whose QML UI and Python CLI are feature-rich but tied to the shell. The user selected full feature parity over milestones, Linux first, one-time import followed by independent data, and incremental native Rust replacement.

## Decision

Use a single Rust package with a UI-independent library and a GPUI binary. Keep the original plugin untouched and treat it as executable documentation, not a runtime dependency. Start with one package rather than a workspace of crates.

## Consequences

The project stays easy to navigate and build. Module visibility and tests must enforce core/UI separation because Cargo does not. Split crates only when compilation, reuse, or ownership needs make the benefit concrete.
