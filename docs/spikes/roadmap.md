# Roadmap interaction spike record

Status: **complete for Phase 01** — disposable interaction spike only. Not a production roadmap editor, schema, or feature claim.

## Provenance and scope

- Standalone crate: `spikes/roadmap/` (`studia-roadmap-spike`), separate from the production package and excluded from the root manifest. No root Cargo files changed.
- Synthetic data only: one "Web foundations" roadmap with six nodes (three courses, one missing course reference, one stage gate, one milestone) and five dependency edges. No database, importer, user data, or legacy Study paths are read.
- Headless domain in `spikes/roadmap/src/lib.rs` (no GPUI dependency); native GPUI binary in `spikes/roadmap/src/main.rs`.
- Interaction concepts only, following `docs/REFERENCES.md` (gesture state separation, pan/zoom/hit-test separation from the Quiet MD technical reading). No Quiet MD, source plugin, or production code was used as a dependency or modified. This is a typed learning DAG spike, not a general whiteboard.
- Shared `docs/ROADMAP.md` and `docs/HANDOFF.md` were intentionally left for the integrating session so the three Phase 01 spike branches do not collide.
- The crate has its own `Cargo.lock` pinning `gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"` with explicit `wayland` and `x11` features, and `env_logger = "0.11.8"` (ADR 0006). Fonts are explicitly `Liberation Sans`; the app also initializes `env_logger`.

## Environment

- Date: 2026-12-17.
- Base commit: `d745171` (`fix: enable native Linux GPUI rendering`), branch `phase01-roadmap`.
- Host: Linux/Wayland, Hyprland 0.57.2, Rust/Cargo 1.100.1 (edition 2024).
- GPUI / `gpui_platform` / `gpui_platform_linux`: `0.3.0`; GPUI APIs were checked against the downloaded crate source/examples, not older snippets.
- Host smoke: binary launched via the Wayland backend and Hyprland listed a mapped, visible native Wayland client with `class = io.github.unyxed.studia.roadmap-spike`, title `Studia · Roadmap spike`, `xwayland = false`. The host's Omarchy floating-window rule resized the requested 1280×820 window to 1100×734.
- Capture environment: the shared host desktop had overlapping concurrent worktree windows, so deterministic interaction captures were taken in a dedicated nested Sway 1.12 headless session (`WLR_BACKENDS=headless`, `WLR_LIBINPUT_NO_DEVICES=1`, `WLR_RENDERER=pixman`) running the same native GPUI Wayland binary. Captures were driven with `wtype` (virtual keyboard) and a temporary test-only virtual-pointer helper outside the repository. Outputs: 1280×900 and 1100×734 (the host's effective minimum/floating size).
- Build note: `/tmp` hit its shared tmpfs quota while linking debug GPUI; verification used `CARGO_TARGET_DIR=/home/unyxed/.cache/studia-roadmap-spike-target` from `spikes/roadmap/`. The crate's `target/` is not committed.

## Spike semantics (disposable, not settled product rules)

- **Course node**: resolves progress from a synthetic course catalog by `CourseId`. A missing reference has `resolved = false`, `complete = false`, state `Missing`, is excluded from known unit totals, and is never a Continue target.
- **Milestone node**: local boolean completion, one unit.
- **Stage node**: aggregate gate. Progress is the deduplicated content of upstream ancestors, falling back to all non-stage roadmap content when it has no upstream content. Stage nodes are not themselves Continue targets.
- **Roadmap aggregate**: deduplicates courses referenced by multiple nodes; each milestone counts once; unresolved references are reported and prevent `complete = true`.
- **Continue**: picks the first unfinished, available, non-stage, non-missing node in deterministic topological order. Availability requires **every** predecessor to be complete.
- **Deterministic order**: Kahn topological sort with a min-heap keyed by `(node.order, node.id)`. Canvas layout never affects order, progress, or Continue.
- **Revisions**: every successful `connect`, `disconnect`, and `move_node` requires `expected_revision`, increments the roadmap revision by one, and returns a fresh snapshot. Validation and insertion are atomic; rejected mutations preserve state and revision.

## Headless verification

Run from `spikes/roadmap/`:

| Command | Result |
| --- | --- |
| `cargo fmt --check` | pass |
| `cargo test --test domain` | pass, 8/8 |
| `cargo test` | pass (0 unit, 0 binary, 8 domain, 0 doc) |
| `cargo clippy --all-targets -- -D warnings` | pass |
| `cargo check` | pass |

`spikes/roadmap/tests/domain.rs` covers:

| Required risk | Tests |
| --- | --- |
| Cycles and self-loops | `rejects_self_loops_duplicates_and_cycles_without_mutating`, `seed_rejects_cyclic_drafts`; rejected cycle leaves snapshot and revision identical |
| Cross-roadmap edges | `rejects_cross_roadmap_edges_atomically`; both directions rejected, neither roadmap mutates, same-roadmap edge still succeeds |
| All-predecessor Continue | `continue_requires_every_predecessor_to_be_complete`; C stays blocked while only A is complete, becomes available when both A and B are complete, and becomes Continue after the incomplete predecessor edge is removed |
| Deterministic topological ties | `topological_ties_and_continue_are_deterministic_and_layout_independent`; reversed insertion order and different layouts produce the same outline order and Continue, equal `(order)` ties break by ID, and moving a node changes only layout/revision |
| Missing content | `missing_content_is_unresolved_never_complete_and_never_continue`; missing node is unresolved/blocked from Continue, successor stays blocked, stage gate inherits unresolved progress, and even with every known unit complete the roadmap and gate are not complete |
| Expected revisions | `expected_revisions_reject_stale_writes_and_failures_do_not_bump`; stale connect/disconnect/move rejected atomically, failed cycle/missing/invalid-position attempts do not bump, fresh operations return incremented revisions |
| Progress deduplication | `aggregate_and_stage_progress_deduplicate_course_references`; duplicate course nodes count once in roadmap and stage progress |

## Native interaction verification

Captures are in `docs/spikes/captures/` and were inspected at 1280×900 and 1100×734 in both themes.

| Capability | Verified behavior | Evidence |
| --- | --- | --- |
| Initial canvas + synchronized outline | Synthetic graph fits the canvas, nodes show kind icon/shape + text label, title, progress bar, counts, state text; outline lists the same deterministic order and roadmap aggregate progress | `roadmap-light-1280.png`, `roadmap-dark-1280.png` |
| Light/dark inspection | Toolbar "Theme" button and `T` toggle the spike-local theme pair; inspected at both sizes | `roadmap-light-1100.png`, `roadmap-dark-1100.png` |
| Selection | Pointer click selects a node; outline row selection and canvas selected border/connected-edge emphasis stay synchronized; keyboard `↑`/`↓` selects in outline order with a visible focus ring; `Esc` clears | `roadmap-keyboard-continue.png` |
| Continue | Toolbar button and `C` select the deterministic Continue target; after editing `JS → CSS` in the outline, Continue immediately changed from CSS Layout to JavaScript Core, and reverted after removal | `roadmap-keyboard-continue.png`, `roadmap-outline-connect.png` |
| Node drag | Dragging a card previews the new position with a small elevation shadow and live edges; release commits `move_node` (`rev` incremented), outline order/progress unchanged | `roadmap-node-drag.png` |
| Canvas dependency connect | Dragging from a node's output port shows a dashed preview to the target input port, highlights the target card, and dropping adds the edge atomically; outline dependency chips/status update from the same snapshot | `roadmap-connect-drag.png`, `roadmap-canvas-connected.png` |
| Outline dependency editing | `P` opens an inline ordered candidate picker (`↑`/`↓`, `Enter`, `Esc`); adding `JavaScript Core → CSS Layout` updated canvas edges, outline order, statuses, counts, and Continue (`rev 0 → 1`). `X` picker and chip `×` click remove dependencies (`rev` increments). | `roadmap-outline-connect.png` |
| Cycle rejection in UI | Adding the existing-path successor `Foundations gate → CSS Layout` in the picker is rejected with "Can't add that dependency: it would create a cycle." in the footer; graph, counts, and `rev 1` stay unchanged | `roadmap-cycle-rejected.png` |
| Missing content in UI | `Legacy PHP Extension` resolves as unresolved: red semantic `danger` border/text, "MISSING CONTENT", "Missing content", "Unresolved", zero-filled progress track, excluded from 10/25 known units, aggregate shows "1 unresolved" | light/dark captures |
| Progress bars | Roadmap aggregate, per-outline-row, and per-canvas-node bars; stage gate shows 10/24 units and Blocked; CSS shows 4/8; HTML 6/6; JS 0/10; portfolio milestone 0/1 | light/dark captures |
| Pan / zoom / fit | Drag empty canvas pans; plain wheel pans; `Ctrl`+wheel zooms around the cursor; toolbar `−`/`+`/`Fit`, keyboard `0` fit (`+`/`-` wired), and pinch zoom handler are implemented. Auto-fit runs on first measured paint and on resize until the user manually changes the view; `Fit` restores it. | Verified behavior; `roadmap-light-1100.png` shows 81% fit at 1100×734 vs 103% at 1280×900 |
| Keyboard routes | `↑`/`↓` selection, `P` add predecessor, `X` remove predecessor, `Enter` apply, `Esc` cancel/clear, `C` Continue, `T` theme, `0` fit; `+`/`-` zoom keys are wired | Native nested-Sway keyboard run |

Not exercised in native UI: cross-roadmap rejection (only one synthetic roadmap is exposed; covered headlessly), input-port drag connecting a predecessor (implemented, output-port drag was exercised), pinch on physical touchpad hardware, keyboard `+`/`-` zoom keys, touch input, and real multi-monitor/GPU frame pacing.

## Theme note (local to spike)

This spike consumes the `DESIGN.md` roles only: light `canvas #FAFAFA`, `surface #FFFFFF`, `ink #0A0A0A`, `secondary #737373`, `accent #171717`, `danger #E7000B`; dark pair as specified. Spike-local supporting values pending the theme/component spike: `on_accent` `#FFFFFF` light / `#171717` dark, `focus` `#1D4ED8` light / `#93C5FD` dark. Borders, tracks, dots, hover/selected fills, and edge colors derive from `ink`/`secondary` opacity. No System resolver, contrast measurement, scrim, or reduced-motion system is implemented here; the theme spike owns those.

## Known gaps and unsupported cases

- Synthetic in-memory workspace only. No persistence, SQLite, migrations, import, production schema, or ownership rules; the production domain/storage belongs to Phase 02/08.
- No node creation/deletion/rename, edge deletion by clicking an edge, undo/redo, automatic arrangement, multi-roadmap UI, minimap, or large-graph virtualization/culling. Outline scrolling does not auto-scroll to keep keyboard selection visible.
- Edge routing is a simple horizontal cubic plus arrowhead. Backward/same-column edges can loop behind cards (visible in `roadmap-canvas-connected.png`); no crossing minimization, edge hit-testing, or edge labels.
- Keyboard shortcuts are global handlers on the focused window, not native tab-stop/AccessKit controls; the outline rows, chips, picker items, and toolbar buttons do not expose full accessibility roles or focus traversal yet.
- Zoom scales node geometry and clamps text sizes rather than using vector/LOD rendering; at minimum zoom small captions are tight but readable in captures. Pinch handler exists but was not tested on hardware.
- Stale-revision errors are enforced by the domain and unit tests, and the single-view UI always sends the current snapshot revision; no concurrent editor/background refresh exercises stale UI recovery yet.
- No System theme, contrast test, reduced-motion handling, or animation polish; only the spike-local Light/Dark pair.
- Host Hyprland launch was verified as a mapped native Wayland client; clean captures used nested headless Sway because the shared host desktop had overlapping concurrent sessions and Omarchy window rules. Does not duplicate the theme agent's gallery.

## Decision and next slice

- Roadmap interaction spike is **sufficient for Phase 01**: the native canvas/outline interaction model, semantic domain invariants, revision gating, and visual direction are validated with synthetic data and headless tests.
- Keep all spike code, synthetic data, and captures out of release paths; do not add `spikes/` to the production package.
- Next production slice (Phase 08): implement the roadmap domain and transactionally validated commands against SQLite with expected aggregate revisions, then turn these interaction lessons into production shared components with full keyboard/accessibility operations, undo, add/delete/edit, better edge routing, measured large-graph behavior, and the owner-approved theme resolver. Cross-roadmap and stale-revision UI flows should be exercised in the production slice.
