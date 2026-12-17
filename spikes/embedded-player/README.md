# Embedded playback spike (Phase 01, disposable)

Proves real libmpv video inside a pinned GPUI 0.3.0 view on Wayland via the
software render path: libmpv SW render (`bgr0`, dedicated render thread) →
RGBA conversion → GPUI `RenderImage`/`img()` atlas upload. See
`docs/spikes/embedded-playback.md` for the full evidence record, measured
timings, threading/fencing design, and unsupported cases. Not shipped code.

```bash
bash tools/make_media.sh        # synthetic test media (git-ignored)
cargo run --release             # interactive window (controls + keyboard)
cargo run --release -- --auto-test --report /tmp/report.txt
cargo run --release -- --headless --width 1280 --height 720
cargo test && cargo clippy --all-targets -- -D warnings
```

Layout: `src/main.rs` GPUI view + auto-test coordinator, `src/mpv_ffi.rs`
the only `unsafe` (narrow libmpv adapter: owner thread, render thread,
wake-only callbacks), `src/frame.rs` pure conversion/statistics.
