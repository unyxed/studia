//! Phase 01 embedded-playback spike: real libmpv video inside a GPUI 0.3.0
//! view on Wayland, via the measured software frame path:
//!
//!   libmpv SW render (bgr0, render thread)
//!     -> BGRA conversion, alpha inserted (render thread)
//!     -> GPUI `RenderImage` + `img()` atlas upload (GPUI main thread)
//!
//! This is deliberately NOT the zero-copy DMA-buf/wgpu path: pinned GPUI
//! 0.3.0 exposes no external-texture API and `gpui_interop` 0.2.1 targets
//! the bite-gpui fork. See docs/spikes/embedded-playback.md for evidence.
//!
//! Modes:
//!   (default)            interactive window
//!   --auto-test          scripted controls + report file, then clean exit
//!   --headless           player core only, no GPUI window (render baseline)

#![deny(unsafe_code)]

mod frame;
mod mpv_ffi;

use frame::SpikeStats;
use gpui::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, ObjectFit, Render, RenderImage,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, img, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use mpv_ffi::{Control, PlayerHandle, Shared};
use smallvec::SmallVec;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const APP_ID: &str = "io.github.unyxed.studia.spike";

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Cli {
    media: PathBuf,
    media2: PathBuf,
    corrupt: PathBuf,
    headless: bool,
    auto_test: bool,
    report: Option<PathBuf>,
    width: u32,
    height: u32,
}

fn default_media(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("media")
        .join(name)
}

fn parse_cli() -> Cli {
    let mut cli = Cli {
        media: default_media("synthetic-720p.mkv"),
        media2: default_media("synthetic-second-360p.mkv"),
        corrupt: default_media("corrupt.mkv"),
        headless: false,
        auto_test: false,
        report: None,
        width: 640,
        height: 360,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--media" => cli.media = args.next().map(PathBuf::from).unwrap_or(cli.media),
            "--media2" => cli.media2 = args.next().map(PathBuf::from).unwrap_or(cli.media2),
            "--corrupt" => {
                cli.corrupt = args.next().map(PathBuf::from).unwrap_or(cli.corrupt);
            }
            "--report" => {
                cli.report = args.next().map(PathBuf::from);
            }
            "--headless" => cli.headless = true,
            "--auto-test" => cli.auto_test = true,
            "--width" => {
                cli.width = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(cli.width);
            }
            "--height" => {
                cli.height = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(cli.height);
            }
            "--help" | "-h" => {
                println!(
                    "usage: embedded-player-spike [--media P] [--media2 P] [--corrupt P] \
                     [--width N] [--height N] [--headless] [--auto-test [--report P]]"
                );
                std::process::exit(0);
            }
            other => eprintln!("ignoring unknown-hot arg: {other}"),
        }
    }
    cli
}

// ---------------------------------------------------------------------------
// Auto-test coordinator (background thread; only talks via Control channel
// and Shared state, plus resize/fullscreen requests the UI tick applies)
// ---------------------------------------------------------------------------

struct AutoShared {
    resize_req: Mutex<Option<(f32, f32)>>,
    fullscreen_toggles: Mutex<u32>,
    /// Last fullscreen state reported by the UI tick (`Window::is_fullscreen`).
    fullscreen_now: AtomicBool,
    finished: AtomicBool,
    /// Set (only) by the coordinator at the end; false until every stage passed.
    all_pass: AtomicBool,
    lines: Arc<Mutex<Vec<String>>>,
}

impl AutoShared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            resize_req: Mutex::new(None),
            fullscreen_toggles: Mutex::new(0),
            fullscreen_now: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            all_pass: AtomicBool::new(false),
            lines: Arc::new(Mutex::new(Vec::new())),
        })
    }
    fn line(&self, s: String) {
        println!("{s}");
        self.lines.lock().expect("lines").push(s);
    }
}

fn wait_until<F: Fn() -> bool>(timeout: Duration, cond: F) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    cond()
}

fn stats_line(shared: &Shared) -> String {
    let s: SpikeStats = shared.stats();
    let snap = shared.snapshot();
    format!(
        "STATS elapsed_s={:.1} published={} displayed={} dropped_unshown={} \
         render_mean_ms={:.2} render_max_ms={:.2} convert_mean_ms={:.3} convert_max_ms={:.3} \
         ui_tick_mean_ms={:.2} ui_tick_max_ms={:.2} ui_gap_mean_ms={:.2} ui_gap_max_ms={:.2} \
         image_build_mean_ms={:.2} image_build_max_ms={:.2} sessions_created={} sessions_torn_down={} \
         waits_gt50ms={} events={} time_pos={:?} duration={:?} paused={} volume={:.0} speed={} \
         aid={} sid={} tracks={} last_dims={:?} session_gen={} error={:?} last_log={:?}",
        shared.started_at.elapsed().as_secs_f64(),
        s.frames_published,
        s.frames_displayed,
        s.frames_dropped_unshown,
        s.render_durations.mean_ms(),
        s.render_durations.max_ms(),
        s.convert_durations.mean_ms(),
        s.convert_durations.max_ms(),
        s.ui_tick_durations.mean_ms(),
        s.ui_tick_durations.max_ms(),
        s.ui_tick_gaps.mean_ms(),
        s.ui_tick_gaps.max_ms(),
        s.render_image_build.mean_ms(),
        s.render_image_build.max_ms(),
        s.sessions_created,
        s.sessions_torn_down,
        s.watchdog_timeouts,
        s.update_callbacks,
        snap.time_pos,
        snap.duration,
        snap.paused,
        snap.volume,
        snap.speed,
        snap.aid,
        snap.sid,
        snap.tracks.len(),
        shared.last_dims(),
        shared.session_gen.load(Ordering::SeqCst),
        snap.error,
        snap.last_log,
    )
}

#[allow(clippy::too_many_lines, clippy::needless_pass_by_value)]
fn run_auto(shared: Arc<Shared>, tx: mpsc::Sender<Control>, auto: Arc<AutoShared>, cli: Cli) {
    let mut all_ok = true;
    let pass = |auto: &Arc<AutoShared>, name: &str, ok: bool, detail: String| {
        auto.line(format!(
            "AUTO {name} {} {detail}",
            if ok { "PASS" } else { "FAIL" }
        ));
        ok
    };
    let snap = |shared: &Arc<Shared>| shared.snapshot();
    let frames = |shared: &Arc<Shared>| shared.stats().frames_published;

    // 1. First frames arrive and playback (time + frames) advances.
    let ok = wait_until(Duration::from_secs(10), || frames(&shared) >= 5);
    all_ok &= pass(
        &auto,
        "first_frames",
        ok,
        format!("published={}", frames(&shared)),
    );
    let frames0 = frames(&shared);
    let t0 = snap(&shared).time_pos;
    std::thread::sleep(Duration::from_secs(2));
    let t1 = snap(&shared).time_pos;
    all_ok &= pass(
        &auto,
        "playback_advances",
        matches!((t0, t1), (Some(a), Some(b)) if b > a + 1.0) && frames(&shared) > frames0 + 10,
        format!(
            "time_pos {t0:?} -> {t1:?} frames {frames0} -> {}",
            frames(&shared)
        ),
    );

    // 2. Pause: requires the paused property AND frozen playback time.
    let _ = tx.send(Control::TogglePause);
    let paused_ok = wait_until(Duration::from_secs(3), || snap(&shared).paused);
    let p0 = snap(&shared).time_pos;
    std::thread::sleep(Duration::from_millis(1200));
    let p1 = snap(&shared).time_pos;
    all_ok &= pass(
        &auto,
        "pause_freezes",
        paused_ok && matches!((p0, p1), (Some(a), Some(b)) if (b - a).abs() < 0.35),
        format!("paused={paused_ok} time_pos {p0:?} -> {p1:?}"),
    );
    let _ = tx.send(Control::TogglePause);
    let _ = wait_until(Duration::from_secs(3), || !snap(&shared).paused);

    // 3. Seeks land near the target and frames keep flowing from a baseline.
    let frames0 = frames(&shared);
    let _ = tx.send(Control::SeekAbsolute(20.0));
    let ok = wait_until(Duration::from_secs(4), || {
        snap(&shared).time_pos.is_some_and(|t| t >= 18.5) && frames(&shared) > frames0 + 3
    });
    all_ok &= pass(
        &auto,
        "seek_absolute_20",
        ok && frames(&shared) > frames0 + 3,
        format!(
            "time_pos={:?} frames {frames0} -> {}",
            snap(&shared).time_pos,
            frames(&shared)
        ),
    );
    let before = snap(&shared).time_pos.unwrap_or(0.0);
    let frames0 = frames(&shared);
    let _ = tx.send(Control::SeekRelative(-5.0));
    let ok = wait_until(Duration::from_secs(4), || {
        snap(&shared).time_pos.is_some_and(|t| t < before - 2.0) && frames(&shared) > frames0 + 3
    });
    all_ok &= pass(
        &auto,
        "seek_relative_-5",
        ok && frames(&shared) > frames0 + 3,
        format!(
            "before={before} now={:?} frames {frames0} -> {}",
            snap(&shared).time_pos,
            frames(&shared)
        ),
    );

    // 4. Volume + speed properties, each with a per-stage frame baseline.
    let frames0 = frames(&shared);
    let _ = tx.send(Control::SetVolume(42.0));
    let ok = wait_until(Duration::from_secs(3), || {
        (40.0..=45.0).contains(&snap(&shared).volume) && frames(&shared) > frames0 + 3
    });
    all_ok &= pass(
        &auto,
        "volume_42",
        ok && frames(&shared) > frames0 + 3,
        format!(
            "volume={} frames {frames0} -> {}",
            snap(&shared).volume,
            frames(&shared)
        ),
    );
    let _ = tx.send(Control::ToggleMute);
    std::thread::sleep(Duration::from_millis(300));
    let _ = tx.send(Control::ToggleMute);
    let frames0 = frames(&shared);
    let _ = tx.send(Control::SetSpeed(1.5));
    let ok = wait_until(Duration::from_secs(3), || {
        (1.4..=1.6).contains(&snap(&shared).speed) && frames(&shared) > frames0 + 3
    });
    all_ok &= pass(
        &auto,
        "speed_1.5",
        ok && frames(&shared) > frames0 + 3,
        format!(
            "speed={} frames {frames0} -> {}",
            snap(&shared).speed,
            frames(&shared)
        ),
    );
    let _ = tx.send(Control::SetSpeed(1.0));
    let _ = wait_until(Duration::from_secs(2), || {
        (0.9..=1.1).contains(&snap(&shared).speed)
    });

    // 5. Tracks: exact enumeration for the synthetic file, then cycling
    //    must change aid/sid from a baseline while frames advance.
    let ok = wait_until(Duration::from_secs(4), || {
        let s = snap(&shared);
        s.audio_tracks().len() == 2 && s.sub_tracks().len() == 1
    });
    let s = snap(&shared);
    all_ok &= pass(
        &auto,
        "track_enumeration",
        ok,
        format!(
            "audio={} sub={} tracks={:?}",
            s.audio_tracks().len(),
            s.sub_tracks().len(),
            s.tracks
                .iter()
                .map(|t| format!("{}:{}:{}:{}", t.index, t.kind, t.id, t.lang))
                .collect::<Vec<_>>()
        ),
    );
    let aid0 = snap(&shared).aid.clone();
    let frames0 = frames(&shared);
    let _ = tx.send(Control::CycleAudio);
    let ok = wait_until(Duration::from_secs(3), || {
        let s = snap(&shared);
        s.aid != aid0 && !s.aid.is_empty() && frames(&shared) > frames0 + 3
    });
    all_ok &= pass(
        &auto,
        "audio_cycle",
        ok && frames(&shared) > frames0 + 3,
        format!(
            "aid {aid0} -> {} frames {frames0} -> {}",
            snap(&shared).aid,
            frames(&shared)
        ),
    );
    let sid0 = snap(&shared).sid.clone();
    let frames0 = frames(&shared);
    let _ = tx.send(Control::CycleSub);
    let ok = wait_until(Duration::from_secs(3), || {
        let s = snap(&shared);
        s.sid != sid0 && !s.sid.is_empty() && frames(&shared) > frames0 + 3
    });
    all_ok &= pass(
        &auto,
        "subtitle_cycle",
        ok && frames(&shared) > frames0 + 3,
        format!(
            "sid {sid0} -> {} frames {frames0} -> {}",
            snap(&shared).sid,
            frames(&shared)
        ),
    );

    // 6. Resize: SW frame dimensions must actually follow the small window
    //    (and differ from the pre-resize dims), then follow the restore.
    let dims_before = shared.last_dims();
    let frames0 = frames(&shared);
    *auto.resize_req.lock().expect("resize") = Some((640.0, 480.0));
    let small_ok = wait_until(Duration::from_secs(5), || {
        frames(&shared) > frames0 + 10
            && shared
                .last_dims()
                .is_some_and(|(w, h)| (400..=760).contains(&w) && (200..=420).contains(&h))
    });
    let small_dims = shared.last_dims();
    let frames1 = frames(&shared);
    *auto.resize_req.lock().expect("resize") = Some((1180.0, 760.0));
    let restore_ok = wait_until(Duration::from_secs(5), || {
        frames(&shared) > frames1 + 10
            && shared
                .last_dims()
                .is_some_and(|(w, h)| w >= 900 && (450..=760).contains(&h))
    });
    all_ok &= pass(
        &auto,
        "resize",
        small_ok && restore_ok && small_dims.is_some() && small_dims != dims_before,
        format!(
            "dims_before={dims_before:?} dims_after_small={small_dims:?} \
             dims_after_restore={:?} frames {frames0} -> {}",
            shared.last_dims(),
            frames(&shared)
        ),
    );

    // 7. Fullscreen: the UI tick must report is_fullscreen()=true, frames
    //    must advance while fullscreen, and toggling back must report false.
    let frames0 = frames(&shared);
    *auto.fullscreen_toggles.lock().expect("fs") += 1;
    let fs_on = wait_until(Duration::from_secs(5), || {
        auto.fullscreen_now.load(Ordering::SeqCst)
    });
    let fs_frames0 = frames(&shared);
    std::thread::sleep(Duration::from_millis(1200));
    let fs_frames_ok = frames(&shared) > fs_frames0 + 10;
    *auto.fullscreen_toggles.lock().expect("fs") += 1;
    let fs_off = wait_until(Duration::from_secs(5), || {
        !auto.fullscreen_now.load(Ordering::SeqCst)
    });
    all_ok &= pass(
        &auto,
        "fullscreen_toggle",
        fs_on && fs_frames_ok && fs_off && frames(&shared) > frames0 + 20,
        format!(
            "entered={fs_on} frames_while_fullscreen {} -> {} exited={fs_off} \
             total {} -> {}",
            fs_frames0,
            frames(&shared),
            frames0,
            frames(&shared)
        ),
    );

    // 8. Repeated full teardown/reopen (new mpv core + render context).
    for i in 1..=3 {
        let gen0 = shared.session_gen.load(Ordering::SeqCst);
        let frames0 = frames(&shared);
        let _ = tx.send(Control::Reopen);
        let ok = wait_until(Duration::from_secs(6), || {
            shared.session_gen.load(Ordering::SeqCst) > gen0 && frames(&shared) > frames0 + 5
        });
        all_ok &= pass(
            &auto,
            &format!("reopen_{i}"),
            ok,
            format!(
                "gen {gen0} -> {} frames {} -> {}",
                shared.session_gen.load(Ordering::SeqCst),
                frames0,
                frames(&shared)
            ),
        );
        std::thread::sleep(Duration::from_millis(700));
    }

    // 9. Replace media during playback (same session, loadfile replace).
    let frames0 = frames(&shared);
    let _ = tx.send(Control::LoadReplace(cli.media2.clone()));
    let ok = wait_until(Duration::from_secs(5), || {
        let s = snap(&shared);
        s.duration.is_some_and(|d| (15.0..25.0).contains(&d))
            && s.path
                .as_deref()
                .is_some_and(|p| p.contains("synthetic-second-360p"))
            && frames(&shared) > frames0 + 5
    });
    all_ok &= pass(
        &auto,
        "replace_media",
        ok && frames(&shared) > frames0 + 5,
        format!(
            "duration={:?} path={:?} frames {frames0} -> {}",
            snap(&shared).duration,
            snap(&shared).path,
            frames(&shared)
        ),
    );

    // 10. Corrupt media: requires *positive* failure evidence (new mpv log
    //     error naming the format failure, or a snapshot error) together
    //     with idle/unloaded state and stalled frames -- not merely
    //     `!loaded`, which could be a timing artifact.
    let log_before = snap(&shared).last_log.clone();
    let _ = tx.send(Control::LoadReplace(cli.corrupt.clone()));
    let evidence = wait_until(Duration::from_secs(6), || {
        let s = snap(&shared);
        let log_err = s
            .last_log
            .as_deref()
            .is_some_and(|l| l.contains("Failed to recognize file format"))
            && s.last_log != log_before;
        !s.loaded && s.idle && (log_err || s.error.is_some())
    });
    let s = snap(&shared);
    let frames_after_evidence = frames(&shared);
    std::thread::sleep(Duration::from_millis(600));
    let frames_stalled = frames(&shared) <= frames_after_evidence + 1;
    all_ok &= pass(
        &auto,
        "corrupt_rejected_no_crash",
        evidence && frames_stalled,
        format!(
            "loaded={} eof={} idle={} error={:?} last_log={:?} frames {} -> {}",
            s.loaded,
            s.eof,
            s.idle,
            s.error,
            s.last_log,
            frames_after_evidence,
            frames(&shared)
        ),
    );

    // 11. Recover by loading the primary media again (path + new frames).
    let frames0 = frames(&shared);
    let _ = tx.send(Control::LoadReplace(cli.media.clone()));
    let ok = wait_until(Duration::from_secs(6), || {
        let s = snap(&shared);
        s.loaded
            && s.path
                .as_deref()
                .is_some_and(|p| p.contains("synthetic-720p"))
            && frames(&shared) > frames0 + 5
    });
    all_ok &= pass(
        &auto,
        "recover_after_corrupt",
        ok,
        format!(
            "path={:?} frames {frames0} -> {}",
            snap(&shared).path,
            frames(&shared)
        ),
    );

    let line = stats_line(&shared);
    auto.line(line);
    auto.line(format!(
        "AUTO overall {}",
        if all_ok { "PASS" } else { "FAIL" }
    ));
    if let Some(report) = &cli.report {
        let mut text = auto.lines.lock().expect("lines").join("\n");
        text.push('\n');
        match std::fs::write(report, &text) {
            Ok(()) => println!("AUTO report written to {}", report.display()),
            Err(e) => {
                eprintln!("failed to write report {}: {e}", report.display());
                all_ok = false;
            }
        }
    }
    auto.all_pass.store(all_ok, Ordering::SeqCst);
    auto.finished.store(true, Ordering::SeqCst);
}

// ---------------------------------------------------------------------------
// GPUI view
// ---------------------------------------------------------------------------

struct SpikeView {
    shared: Arc<Shared>,
    player: Option<PlayerHandle>,
    tx: mpsc::Sender<Control>,
    focus: FocusHandle,
    current: Option<Arc<RenderImage>>,
    current_desc: String,
    snapshot: mpv_ffi::Snapshot,
    stale_dropped: u64,
    last_notify: Instant,
    auto: Option<Arc<AutoShared>>,
    media2: PathBuf,
}

impl SpikeView {
    fn send(&mut self, ctrl: Control) {
        let _ = self.tx.send(ctrl);
    }

    fn quit_now(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut player) = self.player.take() {
            player.shutdown();
        }
        cx.quit();
    }

    /// Runs on the GPUI main thread from the tick task. Returns true when
    /// the app should stop ticking (auto-test finished and we quit).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>, gap: Duration) -> bool {
        let tick_start = Instant::now();

        // Apply auto-test resize/fullscreen requests.
        if let Some(auto) = &self.auto {
            if let Some((w, h)) = auto.resize_req.lock().expect("resize").take() {
                println!("AUTO applying resize {w}x{h}");
                window.resize(size(px(w), px(h)));
            }
            let toggles = {
                let mut n = auto.fullscreen_toggles.lock().expect("fs");
                let v = *n;
                *n = 0;
                v
            };
            for _ in 0..toggles {
                println!("AUTO applying fullscreen toggle");
                window.toggle_fullscreen();
            }
            auto.fullscreen_now
                .store(window.is_fullscreen(), Ordering::SeqCst);
        }

        // SW render target follows the video area (viewport minus controls),
        // capped so a fullscreen 4K window cannot force a giant CPU buffer.
        let vp = window.viewport_size();
        let sf = window.scale_factor();
        let tw = ((f32::from(vp.width) - 32.0).max(160.0) * sf) as u32;
        let th = ((f32::from(vp.height) - 170.0).max(120.0) * sf) as u32;
        self.shared.set_target_size(tw.min(1280), th.min(720));

        // Drain the newest frame (drop stale-session frames).
        let mut got_frame = false;
        while let Some(frame) = self.shared.take_frame() {
            if frame.session != self.shared.session_gen.load(Ordering::SeqCst) {
                self.stale_dropped += 1;
                continue;
            }
            let t0 = Instant::now();
            // GPUI RenderImage frames are BGRA (its decode swaps RGBA->BGRA
            // and the atlas texture is Bgra8Unorm), so the preserved bgr0
            // byte order in `frame.bgra` is fed through unchanged.
            if let Some(bgra_img) =
                image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
            {
                let mut frames: SmallVec<[image::Frame; 1]> = SmallVec::new();
                frames.push(image::Frame::from_parts(
                    bgra_img,
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(33, 1),
                ));
                let new_image = Arc::new(RenderImage::new(frames));
                if let Some(old) = self.current.replace(new_image) {
                    // Deferral is handled inside drop_image (painted-image sets).
                    let _ = window.drop_image(old);
                }
                self.current_desc = format!(
                    "{}x{} seq={} session={} age={:.1}ms",
                    frame.width,
                    frame.height,
                    frame.seq,
                    frame.session,
                    frame.rendered_at.elapsed().as_secs_f64() * 1000.0
                );
                got_frame = true;
            }
            self.shared
                .with_stats(|s| s.render_image_build.record(t0.elapsed()));
            break; // newest frame only; any remainder is overwritten anyway
        }

        self.snapshot = self.shared.snapshot();

        let mut should_quit = false;
        if let Some(auto) = &self.auto
            && auto.finished.load(Ordering::SeqCst)
        {
            println!("{}", stats_line(&self.shared));
            should_quit = true;
        }

        let proc_dur = tick_start.elapsed();
        self.shared.with_stats(|s| {
            s.ui_tick_durations.record(proc_dur);
            s.ui_tick_gaps.record(gap);
        });

        if got_frame || self.last_notify.elapsed() >= Duration::from_millis(250) {
            self.last_notify = Instant::now();
            cx.notify();
        }

        if should_quit {
            self.quit_now(window, cx);
            return true;
        }
        false
    }
}

impl Render for SpikeView {
    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = &self.snapshot;
        let stats = self.shared.stats();
        let elapsed = self.shared.started_at.elapsed().as_secs_f64();
        let fps = if elapsed > 0.0 {
            #[allow(clippy::cast_precision_loss)]
            let fps_pub = stats.frames_published as f64 / elapsed;
            fps_pub
        } else {
            0.0
        };
        let fmt_t = |v: Option<f64>| match v {
            Some(t) => format!("{t:.1}s"),
            None => "—".to_string(),
        };
        let tracks_desc = if snap.tracks.is_empty() {
            "no tracks yet".to_string()
        } else {
            snap.tracks
                .iter()
                .map(|t| {
                    format!(
                        "{}{}:{}:{}:{}",
                        if t.selected { "*" } else { "" },
                        t.index,
                        t.kind,
                        t.id,
                        if t.lang.is_empty() {
                            t.title.clone()
                        } else {
                            t.lang.clone()
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join("  ")
        };

        let button =
            |id: &'static str, label: String, ctrl: Option<Control>, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(rgb(0x0026_2626))
                    .text_color(rgb(0x00fa_fafa))
                    .cursor_pointer()
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(c) = &ctrl {
                            this.send(c.clone());
                        }
                        cx.notify();
                    }))
            };

        let video_area = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .w_full()
            .bg(rgb(0x0000_0000))
            .flex()
            .items_center()
            .justify_center()
            .child(match &self.current {
                Some(image) => div()
                    .size_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        img(image.clone())
                            .id("spike-video")
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
                None => div()
                    .text_color(rgb(0x00a1_a1a1))
                    .child("waiting for first frame…")
                    .into_any_element(),
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x001c_1c1c))
            .text_color(rgb(0x00fa_fafa))
            .font_family("Liberation Sans")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                match key {
                    "space" => this.send(Control::TogglePause),
                    "left" => this.send(Control::SeekRelative(-5.0)),
                    "right" => this.send(Control::SeekRelative(5.0)),
                    "m" => this.send(Control::ToggleMute),
                    "f" => window.toggle_fullscreen(),
                    _ => {}
                }
                cx.notify();
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                }),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .child("Studia Phase 01 spike — libmpv SW frames in GPUI (not production)")
                    .child(format!(
                        "gen={} stale_dropped={}",
                        self.shared.session_gen.load(Ordering::SeqCst),
                        self.stale_dropped
                    )),
            )
            .child(video_area)
            .child(
                div()
                    .px_3()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_xs()
                    .child(format!(
                        "{} / {}  {}  vol={:.0} speed={} aid={} sid={}  frame={}",
                        fmt_t(snap.time_pos),
                        fmt_t(snap.duration),
                        if snap.paused { "PAUSED" } else { "playing" },
                        snap.volume,
                        snap.speed,
                        snap.aid,
                        snap.sid,
                        self.current_desc,
                    ))
                    .child(format!(
                        "pub={} disp={} drop_unshown={} fps_pub={fps:.1} render={:.2}/{:.2}ms \
                         convert={:.3}/{:.3}ms img_build={:.2}/{:.2}ms ui_tick={:.2}/{:.2}ms \
                         ui_gap={:.2}/{:.2}ms waits>50ms={} events={}",
                        stats.frames_published,
                        stats.frames_displayed,
                        stats.frames_dropped_unshown,
                        stats.render_durations.mean_ms(),
                        stats.render_durations.max_ms(),
                        stats.convert_durations.mean_ms(),
                        stats.convert_durations.max_ms(),
                        stats.render_image_build.mean_ms(),
                        stats.render_image_build.max_ms(),
                        stats.ui_tick_durations.mean_ms(),
                        stats.ui_tick_durations.max_ms(),
                        stats.ui_tick_gaps.mean_ms(),
                        stats.ui_tick_gaps.max_ms(),
                        stats.watchdog_timeouts,
                        stats.update_callbacks,
                    ))
                    .child(format!("tracks: {tracks_desc}"))
                    .when_some(snap.error.clone(), |d, e| d.child(format!("ERROR: {e}")))
                    .when_some(snap.last_log.clone(), |d, e| {
                        d.child(format!("mpv log: {e}"))
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(button(
                        "toggle-pause",
                        if snap.paused {
                            "Play (space)".into()
                        } else {
                            "Pause (space)".into()
                        },
                        Some(Control::TogglePause),
                        cx,
                    ))
                    .child(button(
                        "seek-back",
                        "−10s".into(),
                        Some(Control::SeekRelative(-10.0)),
                        cx,
                    ))
                    .child(button(
                        "seek-fwd",
                        "+10s".into(),
                        Some(Control::SeekRelative(10.0)),
                        cx,
                    ))
                    .child(button(
                        "seek-start",
                        "Seek 20s".into(),
                        Some(Control::SeekAbsolute(20.0)),
                        cx,
                    ))
                    .child(button(
                        "vol-down",
                        "Vol −".into(),
                        Some(Control::SetVolume((snap.volume - 10.0).clamp(0.0, 130.0))),
                        cx,
                    ))
                    .child(button(
                        "vol-up",
                        "Vol +".into(),
                        Some(Control::SetVolume((snap.volume + 10.0).clamp(0.0, 130.0))),
                        cx,
                    ))
                    .child(button(
                        "mute",
                        "Mute (m)".into(),
                        Some(Control::ToggleMute),
                        cx,
                    ))
                    .child(button(
                        "audio",
                        "Next audio".into(),
                        Some(Control::CycleAudio),
                        cx,
                    ))
                    .child(button(
                        "subs",
                        "Cycle subs".into(),
                        Some(Control::CycleSub),
                        cx,
                    ))
                    .child(
                        div()
                            .id("fullscreen")
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(rgb(0x0026_2626))
                            .text_color(rgb(0x00fa_fafa))
                            .cursor_pointer()
                            .child("Fullscreen (f)")
                            .on_click(cx.listener(|_, _, window, _| {
                                window.toggle_fullscreen();
                            })),
                    )
                    .child(button(
                        "replace",
                        "Replace media".into(),
                        Some(Control::LoadReplace(self.media2.clone())),
                        cx,
                    ))
                    .child(button(
                        "reopen",
                        "Reopen (teardown)".into(),
                        Some(Control::Reopen),
                        cx,
                    ))
                    .child(
                        div()
                            .id("quit")
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(rgb(0x007f_1d1d))
                            .text_color(rgb(0x00fa_fafa))
                            .cursor_pointer()
                            .child("Quit")
                            .on_click(cx.listener(|this, _, window, cx| {
                                println!("{}", stats_line(&this.shared.clone()));
                                this.quit_now(window, cx);
                            })),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

fn main() {
    let cli = parse_cli();

    if cli.headless {
        let shared = Shared::new(cli.width, cli.height);
        std::process::exit(mpv_ffi::run_headless(&shared, cli.media.clone(), 8));
    }

    env_logger::init();
    let shared = Shared::new(cli.width, cli.height);
    let (player, tx) = PlayerHandle::start(Arc::clone(&shared), cli.media.clone());

    let auto: Option<Arc<AutoShared>> = if cli.auto_test {
        let auto = AutoShared::new();
        let auto2 = Arc::clone(&auto);
        let shared2 = Arc::clone(&shared);
        let tx2 = tx.clone();
        let cli2 = cli.clone();
        std::thread::spawn(move || run_auto(shared2, tx2, auto2, cli2));
        Some(auto)
    } else {
        None
    };

    let auto_exit = auto.clone();
    let media2 = cli.media2.clone();
    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), cx);
        let shared_c = Arc::clone(&shared);
        let tx_c = tx.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Studia Phase 01 embedded playback spike".into()),
                    ..Default::default()
                }),
                app_id: Some(APP_ID.to_owned()),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    let view: SpikeView = SpikeView {
                        shared: Arc::clone(&shared_c),
                        player: Some(player),
                        tx: tx_c,
                        focus,
                        current: None,
                        current_desc: "—".into(),
                        snapshot: mpv_ffi::Snapshot::default(),
                        stale_dropped: 0,
                        last_notify: Instant::now(),
                        auto,
                        media2: media2.clone(),
                    };
                    // Foreground tick loop: 8ms timer, measures its own gaps.
                    cx.spawn(async move |this, cx| {
                        let mut last = Instant::now();
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(8))
                                .await;
                            let now = Instant::now();
                            let gap = now.duration_since(last);
                            last = now;
                            let quit = this
                                .update_in(cx, |view: &mut SpikeView, window: &mut Window, cx: &mut Context<SpikeView>| view.tick(window, cx, gap))
                                .unwrap_or(true);
                            if quit {
                                break;
                            }
                        }
                    })
                    .detach();
                    view
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    // Propagate auto-test stage failures to the process exit code. In
    // interactive mode this is always None and the exit code stays 0.
    if let Some(auto) = auto_exit
        && !auto.all_pass.load(Ordering::SeqCst)
    {
        eprintln!("AUTO overall FAIL (see report/log)");
        std::process::exit(1);
    }
}
