# Design and implementation references

## Quiet MD

- Repository: `https://github.com/s1dashu/quiet-md`
- Inspected commit: `6e794fd4f023c626b790ea28db61a1bd612347f4`
- Local read-only inspection copy: `/tmp/opencode/quiet-md-reference` (not a dependency)

Owner explicitly likes Quiet MD’s minimal Rust/GPUI UI. Studia adopts the following patterns:

- Semantic light/dark neutral tokens from `docs/design/DESIGN_SYSTEM.md`.
- Flat sidebar directly on the window surface from `src/sidebar.rs` and `AGENTS.md`.
- Shared component and geometry discipline from `src/design/` and the design documentation.
- Canvas interaction concepts (gesture state, pan/zoom, hit-test separation) from `src/board/canvas.rs` as technical reading only.

Do not copy Quiet’s general whiteboard feature set, branding, icons, application architecture wholesale, or code without an explicit license-compatible decision and attribution in a future third-party notice. Studia roadmaps are typed learning DAGs with progress semantics, not Excalidraw documents.

## Study plugin

- Path: `/home/unyxed/.config/omarchy/plugins/unyxed.study`
- Commit: `32034f567c0cacf05190259c42cca8889833c0b9`

Read-only behavior reference for habits, timer, progress, library, playback, and import. Its QML, Python backend, and shell theme are not runtime dependencies.

## roadmap.sh

Visual inspiration only: understandable learning nodes and editable directed paths. Do not copy brand, artwork, proprietary assets, or site content. Studia adds typed courses, progress, keyboard outline editing, and local persistence.

## Dependency/media research

`gpui_interop` 0.2.1 targets `bite-gpui` rather than pinned `gpui` 0.3.0 and is **not drop-in compatible**. GPUI 0.3 does not expose the same Linux DMA-buf composition path, and installed libmpv advertises OpenGL/software rendering rather than wgpu. Any interop requires a proven bridge/fork or a measured alternative and must pass ADR 0004’s feasibility gate.
