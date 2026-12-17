---
name: studia-design-system
description: The visual specification for Studia UI; read before creating or changing any user-visible interface in this repository.
---

# Studia UI rules

Precedence: accessibility and interaction safety, this specification, measurable craft, then taste. `DESIGN.md` is the detailed token and component registry. The source plugin at commit `32034f567c0cacf05190259c42cca8889833c0b9` is behavioral evidence; standalone values explicitly listed in `DESIGN.md` are maintainer-approved decisions.

## Read first

| Work | Required reading |
| --- | --- |
| Any UI | `DESIGN.md` and source `DESIGN.md` principles |
| Timer or navigation | Source `HourglassVisual.qml`, `TimerView.qml`, `Sidebar.qml` |
| Forms/settings/dialogs | `DESIGN.md`, relevant source view, accessibility rules below |
| Library/course/roadmap | Relevant parity rows and source view before layout work |
| Review/polish | Render the native window; browser screenshots are not a substitute |

## Non-negotiable traits

1. Warm-neutral quiet surfaces; the hourglass is the only expressive visual.
2. Use only `canvas`, `surface`, `ink`, `secondary`, `accent`, and `danger` plus documented opacity derivatives.
3. Dense but readable: remove excess spacing before reducing control sizes or font size.
4. No gradients, glassmorphism, decorative cards, marketing hero, or generic dashboard treatment.
5. One primary action per focused region; quiet secondary controls appear only when useful.
6. Plain-text user content, visible focus, keyboard equivalents, and reduced-motion behavior.

## Implementation contract

Use GPUI native elements and shared Studia components/tokens. Do not add a component framework just for styling. Reuse components before adding variants. Record new component variants and tokens in `DESIGN.md` with their source or decision.

Every interactive state must be covered: default, hover, active, focus-visible, disabled, selected where relevant, plus loading/error/empty where relevant. If the source has no visual state, make an accessibility-safe minimal choice and document it rather than copying another product.

## Native verification

Run `cargo check`, tests, formatting, and clippy. Launch the GPUI app and inspect actual native captures at default and minimum supported window sizes. Test keyboard navigation and reduced motion. If the environment cannot render or capture the app, say so explicitly and leave visual acceptance unchecked.
