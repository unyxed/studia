# Phase 01 theme/component spike — evidence

Status: **complete as a spike** (evidence only; nothing here is production UI).
Brief: `docs/plans/01-technical-spikes.md` §3. Decisions: ADR 0005 (themes), ADR 0006 (Linux platform bring-up).

## What was built

Standalone crate `spikes/theme-gallery/` (own `[workspace]`, no root `Cargo.toml` changes, no production-path code):

- `src/theme.rs` — pure semantic-token resolution (no GPUI types, headless-testable):
  `ThemePreference::{Light, Dark, System}`, `resolve(preference, system)`,
  `Tokens::light()/dark()`, WCAG luminance/contrast helpers, and platform probes.
- `src/main.rs` — GPUI 0.3.0 gallery binary (`gpui_platform` with `wayland` + `x11`,
  explicit `Liberation Sans`, matching ADR 0006). Flat sidebar on `canvas`
  (no card/border/shadow), 14px controls / 12px captions, 36px controls,
  10px control radius, 8px menu rows, 16px dialog radius, hairline separators.
  No gradients, glass, or cards-everywhere; panels appear only where a surface
  is real (menu, dialog, graph canvas, media frame).

Gallery contents (all synthetic): segmented Light/Dark/System control, primary/
secondary/ghost/danger/disabled buttons, editable text field + error-state field,
menu (deferred anchored layer, checkmark, separator, disabled + destructive items),
modal dialog on scrim, determinate + indeterminate progress, reduced-motion switch,
synthetic DAG graph surface, synthetic media surface with scrim control bar.

Run it: `cargo run --manifest-path spikes/theme-gallery/Cargo.toml -- [light|dark|system] [--reduced-motion|--no-reduced-motion] [--open-menu|--open-dialog]`
(the last two flags exist only to capture menu/dialog evidence states).

## Token contract

Core roles are the `DESIGN.md` values. Supporting roles are explicit per theme;
derived roles are composited from core roles (formulas in `theme.rs::Tokens::build`).

| Token | Light | Dark | Derivation / note |
| --- | --- | --- | --- |
| `canvas` | `#FAFAFA` | `#1C1C1C` | core |
| `surface` | `#FFFFFF` | `#262626` | core |
| `ink` | `#0A0A0A` | `#FAFAFA` | core |
| `secondary` | `#737373` | `#A1A1A1` | core |
| `accent` | `#171717` | `#E5E5E5` | core |
| `danger` | `#E7000B` | `#FF6467` | core |
| `on_accent` | `#FAFAFA` | `#171717` | text on filled `accent` |
| `focus` | `#737373` | `#A1A1A1` | keyboard ring; secondary-strength so it clears 3:1 (Quiet's `ring` hollow is fainter — see Gaps) |
| `scrim` | black 50% | black 50% | modal/media backing, composited over what is beneath |
| `border` | `#E7E7E7` | `#3B3B3B` | `ink` 10% over `surface` |
| `input_border` | `#DADADA` | `#464646` | `ink` 15% over `surface` |
| `hover` | `#F0F0F0` | `#333333` | `ink` 6% over `surface` |
| `muted` | `#EEEEEE` | `#272727` | `ink` 5% over `canvas` (selected row, tracks) |
| `on_danger` | `#FFFFFF` | `#0A0A0A` | text on solid `danger` (white on dark danger is only ~2.9:1) |
| `disabled_fg` / `disabled_fill` | `#858585` / `#EBEBEB` | `#909090` / `#373737` | `ink` 50% / 8% over `surface` |
| `danger_hover` | `#C6020B` | `#FE7B7D` | `ink` 15% over `danger` (darker in Light, lighter in Dark) |
| `secondary_on_muted` | `#5A5A5A` | `#B0B0B0` | `ink` 65% over `muted` (unselected segmented labels) |
| `secondary_on_hover` | `#5B5B5B` | `#B4B4B4` | `ink` 65% over `hover` (unselected nav rows on hover) |
| `accent_hover` | `#414141` | `#C3C3C3` | `accent` 82% over `surface` (primary-button hover) |

All derived hex values above are pinned against the Rust implementation by
`derived_token_hex_values_are_pinned` — the test, not this table, is the source
of truth (an earlier draft had border/disabled hex computed with Python's
banker's rounding and disagreed with Rust by one step).

Raw `secondary`/`danger` text is never rendered on `muted`/`hover` fills:
measured raw pairings fail AA (secondary/muted 4.09 Light, secondary/hover
4.16 Light, danger/hover 4.19 Light / 4.37 Dark, and the first build's
danger-button hover at `danger` 85% over surface measured 4.33 Light).
Interactive states use the derived tokens above instead.

## Measured contrast (unit-tested, WCAG ratios)

`cargo test` in the spike crate asserts every pairing below (text ≥ 4.5:1,
focus ≥ 3:1 vs canvas/surface, disabled ≥ 3:1 despite the WCAG inactive exemption).

| Pairing | Light | Dark |
| --- | --- | --- |
| ink / canvas | 18.97 | 16.33 |
| ink / surface | 19.80 | 14.50 |
| secondary / canvas | 4.54 | 6.60 |
| secondary / surface | 4.74 | 5.86 |
| danger / canvas | 4.57 | 5.90 |
| danger / surface | 4.77 | 5.24 |
| on_accent / accent | 17.18 | 14.23 |
| on_danger / danger | 4.77 | 6.85 |
| ink / muted | 17.06 | 14.31 |
| ink / hover | 17.37 | 12.10 |
| focus / surface (non-text ≥ 3) | 4.74 | 5.86 |
| focus / canvas | 4.54 | 6.60 |
| disabled_fg / disabled_fill (≥ 3 floor) | 3.10 | 3.73 |
| white / scrim-over-canvas (≥ 3 floor) | 4.12 | 19.30 |
| secondary_on_muted / muted (unselected segment) | 5.94 | 6.89 |
| secondary_on_hover / hover (unselected nav hover) | 5.96 | 6.09 |
| on_accent / accent_hover (primary hover) | 9.78 | 10.17 |
| on_danger / danger_hover (danger button + menu Delete hover) | 6.15 | 7.87 |
| white / scrim-over-media-frame (media bar labels) | 19.91 | 19.91 |

The last five rows are pinned by `interactive_state_pairs_meet_wcag_aa`, which
also covers ink/muted, ink/hover, ink/surface, on_accent/accent,
on_danger/danger, and white on the seek button's hover fill (scrim stack plus
white-15% hover) — every pairing the gallery renders in any state.

First-build defect found by screenshot and fixed: `disabled_fill` was accent-at-50%
over surface, which landed on nearly the same grey as `disabled_fg` (~1.1:1 in the
first capture). Re-derived as ink-at-8% (see table); the test now pins the pair.

## System preference evidence

Detection order in `detect_system_appearance()`: `STUDIA_SYSTEM_APPEARANCE` override →
`gsettings get org.gnome.desktop.interface color-scheme` → GTK `settings.ini`
`gtk-application-prefer-dark-theme` → `None` ⇒ documented **Light fallback**
(`ResolvedTheme.used_light_fallback`, unit-tested). Parsers are pure and tested.

On this host (Hyprland/Wayland, 2026-12-17): `color-scheme = 'prefer-dark'`,
`gtk-theme = 'Adwaita-dark'`. The gallery in System mode rendered Dark with the
header line “System via platform probe: Dark · resolved Dark” (sidebar also shows
“System: Dark”). Explicit Light/Dark args override the probe; unit tests cover
explicit-wins, system-follows, and unknown-falls-back-to-Light.

Known limitation: the probe runs once at startup (synchronous `gsettings` subprocess
is acceptable for a spike, not for production). Live portal change notification is
production work — see Gaps.

## Reduced motion

`detect_reduced_motion()`: `STUDIA_REDUCED_MOTION` override → `gsettings …
enable-animations` inverted → unknown = motion allowed. On this host animations are
enabled, so the gallery starts in normal mode (“motion: normal (spike has no animated
transitions)”); the sidebar switch toggles the state and the indeterminate segment
caption changes accordingly. The spike deliberately implements **zero** animated
transitions (state changes are immediate), which satisfies reduced-motion behaviour
trivially and proves no component depends on animation to communicate state.

## Interaction evidence (native, this host)

- Field focused at startup; typing via `wtype` appended text (`Synthetic course!XYZ|`
  captured), Backspace handled in code.
- Tab traversal: GPUI does **not** move focus on Tab by default — fixed during the
  spike with explicit `tab`/`shift-tab` bindings to `window.focus_next/focus_prev`
  (upstream `focus_visible.rs` pattern) and per-control tab stops. Verified: after
  Tab, the field cursor cleared and the focus ring moved to the menu button.
- Focus rings are keyboard-only (`is_focused && window.last_input_was_keyboard()`,
  GPUI focus-visible semantics); the field caret still follows plain focus.
  Captures show the startup-focused field with caret but no ring. Selection never
  uses the focus token: the selected graph node border is `accent`, selected
  segments/nav rows use `surface`/`muted` fills.
- Escape closes the dialog (footer readout “Cancelled with Esc (synthetic)” captured).
- Menu opens as a deferred anchored layer above following sections (a plain absolute
  child was painted over by later siblings; deferred layering fixed it).
- Mouse paths (buttons, menu items, scrim-click dismiss, segment switching, progress
  ±, play/pause, +10s seek, switch) are wired; they were exercised during capture
  sessions except scripted clicking (no Wayland mouse-injection tool is installed;
  `wtype` is keyboard-only). See Gaps for Enter/Space activation.

## Screenshots

Native `grim` window captures (1100×734 client area on this host, full-screen
capture cropped to the client geometry), committed under `docs/spikes/assets/`.
Regenerated after the reviewer-fix round: equal-third segmented wrappers and
the accent selected-node border are visible in the light/dark captures.

- `theme-gallery-light.png` — full gallery, Light
- `theme-gallery-dark.png` — full gallery, Dark
- `theme-gallery-menu-light.png` — menu open, Light (`--open-menu`)
- `theme-gallery-dialog-dark.png` — dialog on scrim, Dark (`--open-dialog`)

Capture caveat (verified, environment-wide): this Hyprland output runs with
sdrMaxLuminance 80 (HDR pipeline), and `grim` captures compress SDR whites
(a `foot` window with pure-white background captured as ~srgb(172,178,185);
our `#FFFFFF` surface captures as ~195). Screenshots therefore prove layout,
state legibility, and relative light/dark appearance — **not** literal pixel hex.
Exact token values are pinned by the unit tests above. Occasional `grim` captures
during rapid redraws showed screencopy tearing (rainbow bands); affected captures
were retaken.

## Verification run

With `CARGO_TARGET_DIR=~/.cache/studia-theme-gallery-target` (the `/tmp` tmpfs hit
its quota from parallel spike builds; artifacts are ephemeral and not committed):

- Spike: `cargo fmt --check` ✓, `cargo test` ✓ (13 theme tests + 1 clock test;
  includes `derived_token_hex_values_are_pinned` and
  `interactive_state_pairs_meet_wcag_aa` from the reviewer-fix round),
  `cargo clippy --all-targets -- -D warnings` ✓, `cargo build` ✓.
  Build artifacts stay out of git via `spikes/theme-gallery/.gitignore` (`/target/`).
- Root (unchanged): `cargo fmt --check` ✓, `cargo test` ✓ (1 test),
  `cargo clippy --all-targets -- -D warnings` ✓, `cargo check` ✓.
- Native runs: light / dark / system launches on Wayland (`xwayland=false` class
  `io.github.unyxed.studia.theme-gallery`), captures inspected at 1100×734.
  Only the spike's own processes were terminated.

## Gaps / production follow-ups (honest list)

1. **Enter/Space activation is not wired** on the div-based buttons (mouse click,
   Tab focus, and Escape work). The production button component must add activation
   keys; this spike proves focus visibility/traversal, not activation.
2. **Text field is a minimal key handler** (append/backspace at end, no selection,
   IME, or clipboard). Production should use GPUI's `EntityInputHandler` pattern
   (see upstream `input.rs` example) behind the same field chrome.
3. **No live system-change reaction**: probe is startup-only and synchronous.
   Production: XDG settings portal (`org.freedesktop.appearance`) async, with the
   same Light fallback when unavailable.
4. **Dialog does not trap or move focus**; menu items are mouse-only (no arrow-key
   navigation). Both belong in the production components.
5. **Focus colour diverges from Quiet's `ring`** (theirs is a faint halo colour;
   here `focus` is secondary-strength to clear 3:1 as a visible ring). Owner
   decision if the production ring should instead be a 2px high-contrast outline
   plus a faint halo.
6. **Scrim-over-arbitrary-video contrast is content-dependent**; white-on-scrim
   cleared 4.12:1 only over Light canvas. The media bar is proven over the synthetic
   near-black frame; production media controls should keep a solid scrim patch
   behind labels (as here) rather than text over raw video.
7. Graph/media surfaces are static shells (nodes not clickable/draggable, no real
   video) — intentionally synthetic; interactions belong to their own spikes.
8. Minimum-window-size behaviour was not exercised (captures at default size only).

## Recommendation

Adopt the token contract and derived-role formulas as the production theme layer
(pure module, GPUI-free, contrast-pinned by tests), the flat-sidebar + section
geometry as-is, and fix gaps 1–4 in the production components. Keep this crate and
its captures out of the release path.
