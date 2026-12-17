//! Narrow libmpv FFI adapter for the Phase 01 spike. This is the ONLY module
//! in the spike crate that contains `unsafe` (ffi boundaries below). The
//! root Studia crate keeps `unsafe_code = "forbid"`; a production version of
//! this code would need its own ADR-justified adapter crate (ADR 0004).
//!
//! Threading (measured design, see docs/spikes/embedded-playback.md):
//! - Owner thread: exclusive user of `mpv_handle` (init, commands,
//!   properties, `mpv_wait_event`, terminate). GPUI main thread never calls
//!   libmpv.
//! - Render thread: exclusive caller of `mpv_render_*` for one render
//!   context. Ownership: the owner thread creates the render context
//!   (the SW backend has no GL context to migrate), the render thread
//!   uses it and frees it exactly once before exiting, and only then
//!   does the owner call `mpv_terminate_destroy`. It renders into a CPU
//!   buffer via the SW render API (`MPV_RENDER_API_TYPE_SW`, format
//!   `bgr0`), preserving BGR order (GPUI frames are BGRA; alpha is set).
//! - Callbacks (`mpv_set_wakeup_callback`, render update callback) only set
//!   an atomic / notify a condvar. No callback calls any mpv API.
//! - `MPV_RENDER_PARAM_ADVANCED_CONTROL` is deliberately NOT set: it makes
//!   deadlock fatal on any threading mistake. Without it libmpv degrades
//!   with log warnings instead, which is what a spike wants to observe.

#![allow(unsafe_code)]

use crate::frame::{FrameData, SpikeStats, bgr0_to_bgra_strided};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::PathBuf;
use std::ptr::addr_of;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// FFI types (mirroring /usr/include/mpv/{client,render,render_gl}.h, mpv 0.42)
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}
#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

/// `mpv_render_param`: field order is ABI-guaranteed by the header.
#[repr(C)]
struct MpvRenderParam {
    type_: c_int,
    data: *mut c_void,
}

/// `mpv_event`. Only the three leading fields are read; `data` is copied
/// (for log messages) before the next `mpv_wait_event` call invalidates it.
#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

/// `mpv_event_property`.
#[repr(C)]
#[allow(dead_code)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

/// `mpv_event_log_message`.
#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

type WakeupFn = unsafe extern "C" fn(*mut c_void);
type RenderUpdateFn = unsafe extern "C" fn(*mut c_void);

#[link(name = "mpv")]
unsafe extern "C" {
    fn mpv_create() -> *mut MpvHandle;
    fn mpv_initialize(ctx: *mut MpvHandle) -> c_int;
    fn mpv_terminate_destroy(ctx: *mut MpvHandle);
    fn mpv_set_option_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;
    fn mpv_set_property_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;
    fn mpv_get_property_string(ctx: *mut MpvHandle, name: *const c_char) -> *mut c_char;
    fn mpv_command(ctx: *mut MpvHandle, args: *const *const c_char) -> c_int;
    fn mpv_observe_property(
        ctx: *mut MpvHandle,
        reply_userdata: u64,
        name: *const c_char,
        format: c_int,
    ) -> c_int;
    fn mpv_wait_event(ctx: *mut MpvHandle, timeout: f64) -> *mut MpvEvent;
    fn mpv_set_wakeup_callback(ctx: *mut MpvHandle, cb: Option<WakeupFn>, cb_ctx: *mut c_void);
    fn mpv_request_log_messages(ctx: *mut MpvHandle, level: *const c_char) -> c_int;
    fn mpv_free(data: *mut c_void);
    fn mpv_error_string(error: c_int) -> *const c_char;

    fn mpv_render_context_create(
        res: *mut *mut MpvRenderContext,
        ctx: *mut MpvHandle,
        params: *mut MpvRenderParam,
    ) -> c_int;
    fn mpv_render_context_set_update_callback(
        ctx: *mut MpvRenderContext,
        cb: Option<RenderUpdateFn>,
        cb_ctx: *mut c_void,
    );
    fn mpv_render_context_update(ctx: *mut MpvRenderContext) -> u64;
    fn mpv_render_context_render(ctx: *mut MpvRenderContext, params: *mut MpvRenderParam) -> c_int;
    fn mpv_render_context_free(ctx: *mut MpvRenderContext);
}

// `mpv_format` constants (client.h)
const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_DOUBLE: c_int = 5;

// `mpv_event_id` constants (client.h)
const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_LOG_MESSAGE: c_int = 2;
const EVENT_START_FILE: c_int = 6;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_VIDEO_RECONFIG: c_int = 17;
const EVENT_SEEK: c_int = 20;
const EVENT_PLAYBACK_RESTART: c_int = 21;
const EVENT_PROPERTY_CHANGE: c_int = 22;
const EVENT_QUEUE_OVERFLOW: c_int = 24;

// `mpv_render_param_type` constants (render.h)
const RP_INVALID: c_int = 0;
const RP_API_TYPE: c_int = 1;
const RP_ADVANCED_CONTROL: c_int = 10;
const RP_BLOCK_FOR_TARGET_TIME: c_int = 12;
const RP_SW_SIZE: c_int = 17;
const RP_SW_FORMAT: c_int = 18;
const RP_SW_STRIDE: c_int = 19;
const RP_SW_POINTER: c_int = 20;

const RENDER_UPDATE_FRAME: u64 = 1 << 0;

/// Next index when cycling a track list of `len` items: advances from
/// `current`, wrapping to 0; an absent current (`None`, e.g. aid not in the
/// enumerated list) starts at the first track instead of overflowing.
fn next_track_index(current: Option<usize>, len: usize) -> usize {
    debug_assert!(len > 0);
    current.map_or(0, |cur| (cur + 1) % len)
}

// ---------------------------------------------------------------------------
// Shared state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TrackInfo {
    pub index: usize,
    pub id: String,
    pub kind: String,
    pub title: String,
    pub lang: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Snapshot {
    pub time_pos: Option<f64>,
    pub duration: Option<f64>,
    pub paused: bool,
    pub volume: f64,
    pub speed: f64,
    pub aid: String,
    pub sid: String,
    pub tracks: Vec<TrackInfo>,
    pub path: Option<String>,
    pub error: Option<String>,
    pub last_log: Option<String>,
    pub eof: bool,
    pub idle: bool,
    pub loaded: bool,
}

impl Snapshot {
    pub fn audio_tracks(&self) -> Vec<&TrackInfo> {
        self.tracks.iter().filter(|t| t.kind == "audio").collect()
    }
    pub fn sub_tracks(&self) -> Vec<&TrackInfo> {
        self.tracks.iter().filter(|t| t.kind == "sub").collect()
    }
}

/// State shared by owner thread, render thread and GPUI main thread.
/// Locks are only ever held for short copies, never across an mpv/GPUI call.
pub struct Shared {
    latest_frame: Mutex<Option<FrameData>>,
    last_dims: Mutex<Option<(u32, u32)>>,
    snapshot: Mutex<Snapshot>,
    stats: Mutex<SpikeStats>,
    target_size: Mutex<(u32, u32)>,
    event_ready: AtomicBool,
    pub session_gen: AtomicU64,
    pub started_at: Instant,
}

impl Shared {
    pub fn new(target_w: u32, target_h: u32) -> Arc<Self> {
        Arc::new(Self {
            latest_frame: Mutex::new(None),
            last_dims: Mutex::new(None),
            snapshot: Mutex::new(Snapshot::default()),
            stats: Mutex::new(SpikeStats::default()),
            target_size: Mutex::new((target_w, target_h)),
            event_ready: AtomicBool::new(false),
            session_gen: AtomicU64::new(0),
            started_at: Instant::now(),
        })
    }

    fn publish_frame(&self, frame: FrameData) {
        *self.last_dims.lock().expect("dims lock") = Some((frame.width, frame.height));
        let mut slot = self.latest_frame.lock().expect("latest lock");
        let mut stats = self.stats.lock().expect("stats lock");
        if slot.is_some() {
            stats.frames_dropped_unshown += 1;
        }
        stats.frames_published += 1;
        *slot = Some(frame);
    }

    pub fn last_dims(&self) -> Option<(u32, u32)> {
        *self.last_dims.lock().expect("dims lock")
    }

    pub fn take_frame(&self) -> Option<FrameData> {
        let frame = self.latest_frame.lock().expect("latest lock").take();
        if frame.is_some() {
            self.with_stats(|s| s.frames_displayed += 1);
        }
        frame
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().expect("snapshot lock").clone()
    }

    pub fn set_snapshot(&self, snap: Snapshot) {
        *self.snapshot.lock().expect("snapshot lock") = snap;
    }

    pub fn set_error(&self, msg: String) {
        self.snapshot.lock().expect("snapshot lock").error = Some(msg);
    }

    pub fn clear_error(&self) {
        self.snapshot.lock().expect("snapshot lock").error = None;
    }

    pub fn target_size(&self) -> (u32, u32) {
        *self.target_size.lock().expect("target lock")
    }

    pub fn set_target_size(&self, w: u32, h: u32) {
        let mut cur = self.target_size.lock().expect("target lock");
        *cur = (w.max(16), h.max(16));
    }

    pub fn with_stats<R>(&self, f: impl FnOnce(&mut SpikeStats) -> R) -> R {
        f(&mut self.stats.lock().expect("stats lock"))
    }

    pub fn stats(&self) -> SpikeStats {
        *self.stats.lock().expect("stats lock")
    }
}

/// Wake-only signal for the render thread. The mpv update callback calls
/// `wake()` and nothing else (no mpv API, no allocation beyond the lock).
struct WakeSignal {
    ready: Mutex<bool>,
    cvar: Condvar,
}

impl WakeSignal {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ready: Mutex::new(false),
            cvar: Condvar::new(),
        })
    }
    fn wake(&self) {
        *self.ready.lock().expect("wake lock") = true;
        self.cvar.notify_one();
    }
    /// Waits up to `timeout`; returns the flag value (and clears it).
    fn wait_and_clear(&self, timeout: Duration) -> bool {
        let mut guard = self.ready.lock().expect("wake lock");
        if *guard {
            *guard = false;
            return true;
        }
        let (g, _) = self.cvar.wait_timeout(guard, timeout).expect("wake wait");
        let was = *g;
        drop(g);
        // Clear again: a wake that raced the timeout still means "render now";
        // the caller re-checks via mpv_render_context_update anyway.
        let mut guard = self.ready.lock().expect("wake lock");
        let had = *guard;
        *guard = false;
        was || had
    }
}

// ---------------------------------------------------------------------------
// Control channel (GPUI main / headless coordinator -> owner thread)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum Control {
    TogglePause,
    SeekRelative(f64),
    SeekAbsolute(f64),
    SetVolume(f64),
    ToggleMute,
    SetSpeed(f64),
    CycleAudio,
    CycleSub,
    LoadReplace(PathBuf),
    Reopen,
    Shutdown,
}

enum OwnerAction {
    Continue,
    Reopen,
    Shutdown,
}

// ---------------------------------------------------------------------------
// Small safe-ish wrappers over the FFI (all unsafe confined in this module)
// ---------------------------------------------------------------------------

fn cstr(s: &str) -> CString {
    CString::new(s).expect("mpv string arg contains NUL")
}

fn err_string(code: c_int) -> String {
    // SAFETY: mpv_error_string returns a static string for any code.
    unsafe {
        let p = mpv_error_string(code);
        if p.is_null() {
            return format!("mpv error {code}");
        }
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

fn check(code: c_int, what: &str) -> Result<(), String> {
    if code < 0 {
        Err(format!("{what}: {} ({code})", err_string(code)))
    } else {
        Ok(())
    }
}

/// Calls one mpv function on the owner thread only.
struct Handle(*mut MpvHandle);

impl Handle {
    fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let n = cstr(name);
        let v = cstr(value);
        // SAFETY: handle is alive and owned by the calling (owner) thread.
        let rc = unsafe { mpv_set_option_string(self.0, n.as_ptr(), v.as_ptr()) };
        check(rc, &format!("set_option {name}"))
    }

    fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let n = cstr(name);
        let v = cstr(value);
        // SAFETY: see set_option.
        let rc = unsafe { mpv_set_property_string(self.0, n.as_ptr(), v.as_ptr()) };
        check(rc, &format!("set_property {name}={value}"))
    }

    fn get_property(&self, name: &str) -> Option<String> {
        let n = cstr(name);
        // SAFETY: returned string is owned by caller and freed with mpv_free.
        let p = unsafe { mpv_get_property_string(self.0, n.as_ptr()) };
        if p.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { mpv_free(p.cast::<c_void>()) };
        Some(s)
    }

    fn command(&self, args: &[&str]) -> Result<(), String> {
        let cargs: Vec<CString> = args.iter().map(|a| cstr(a)).collect();
        let mut ptrs: Vec<*const c_char> = cargs.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        // SAFETY: pointers stay valid for the duration of the call.
        let rc = unsafe { mpv_command(self.0, ptrs.as_ptr()) };
        check(rc, &format!("command {}", args.join(" ")))
    }

    fn observe(&self, name: &str, format: c_int) {
        let n = cstr(name);
        // SAFETY: owner thread only.
        let _ = unsafe { mpv_observe_property(self.0, 0, n.as_ptr(), format) };
    }

    /// Reads the documented properties into a snapshot. Owner thread only.
    fn refresh_snapshot(&self, shared: &Arc<Shared>, loaded_hint: bool) {
        let get_f64 = |name: &str| self.get_property(name).and_then(|s| s.parse::<f64>().ok());
        let count: usize = self
            .get_property("track-list/count")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mut tracks = Vec::new();
        for i in 1..=count {
            let field = |name: &str| {
                self.get_property(&format!("track-list/{i}/{name}"))
                    .unwrap_or_default()
            };
            tracks.push(TrackInfo {
                index: i,
                id: field("id"),
                kind: field("type"),
                title: field("title"),
                lang: field("lang"),
                selected: field("selected") == "yes",
            });
        }
        let prev = shared.snapshot();
        let snap = Snapshot {
            time_pos: get_f64("time-pos"),
            duration: get_f64("duration"),
            paused: self.get_property("pause").as_deref() == Some("yes"),
            volume: get_f64("volume").unwrap_or(prev.volume),
            speed: get_f64("speed").unwrap_or(1.0),
            aid: self.get_property("aid").unwrap_or_default(),
            sid: self.get_property("sid").unwrap_or_default(),
            tracks,
            path: self.get_property("path"),
            error: prev.error,
            last_log: prev.last_log,
            eof: self.get_property("eof-reached").as_deref() == Some("yes"),
            idle: self.get_property("idle-active").as_deref() == Some("yes"),
            loaded: loaded_hint || prev.loaded,
        };
        shared.set_snapshot(snap);
    }
}

// ---------------------------------------------------------------------------
// Render thread
// ---------------------------------------------------------------------------

unsafe extern "C" fn render_update_cb(ctx: *mut c_void) {
    // SAFETY: ctx is a leaked-for-session Arc<WakeSignal> pointer kept alive
    // by the render thread for the whole render-context lifetime. Wake only:
    // no mpv calls, no allocation.
    unsafe {
        let sig = &*(ctx.cast::<WakeSignal>());
        sig.wake();
    }
}

fn align_stride(width_bytes: usize) -> usize {
    // mpv asks for 64-byte stride/pointer alignment for fast SIMD paths.
    width_bytes.div_ceil(64) * 64
}

#[allow(clippy::needless_pass_by_value)]
fn render_loop(
    shared: Arc<Shared>,
    ctx_usize: usize,
    signal: Arc<WakeSignal>,
    stop: Arc<AtomicBool>,
    session: u64,
) {
    // SAFETY: pointer created by owner before this thread was spawned and
    // only used here (and freed at the end of this function).
    let ctx = ctx_usize as *mut MpvRenderContext;
    let (mut w, mut h) = shared.target_size();
    let mut stride = align_stride((w as usize) * 4);
    let mut buf = vec![0u8; stride * (h as usize)];
    let mut seq: u64 = 0;
    let format_c = cstr("bgr0");

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let (tw, th) = shared.target_size();
        if (tw, th) != (w, h) {
            w = tw;
            h = th;
            stride = align_stride((w as usize) * 4);
            buf = vec![0u8; stride * (h as usize)];
        }
        if !signal.wait_and_clear(Duration::from_millis(50)) {
            shared.with_stats(|s| s.watchdog_timeouts += 1);
            continue;
        }
        // SAFETY: render thread exclusivity (see module docs).
        let flags = unsafe { mpv_render_context_update(ctx) };
        if flags & RENDER_UPDATE_FRAME == 0 {
            continue;
        }
        let mut size = [w.cast_signed(), h.cast_signed()];
        let mut block = 0 as c_int; // BLOCK_FOR_TARGET_TIME=0: don't sleep inside render
        let mut params = [
            MpvRenderParam {
                type_: RP_SW_SIZE,
                data: size.as_mut_ptr().cast::<c_void>(),
            },
            MpvRenderParam {
                type_: RP_SW_FORMAT,
                data: format_c.as_ptr().cast_mut().cast::<c_void>(),
            },
            MpvRenderParam {
                type_: RP_SW_STRIDE,
                data: std::ptr::addr_of_mut!(stride).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: RP_SW_POINTER,
                data: buf.as_mut_ptr().cast::<c_void>(),
            },
            MpvRenderParam {
                type_: RP_BLOCK_FOR_TARGET_TIME,
                data: std::ptr::addr_of_mut!(block).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: RP_INVALID,
                data: std::ptr::null_mut(),
            },
        ];
        let t0 = Instant::now();
        // SAFETY: buffer/stride/size stay valid and unaliased during the call.
        let rc = unsafe { mpv_render_context_render(ctx, params.as_mut_ptr()) };
        let render_dur = t0.elapsed();
        shared.with_stats(|s| {
            s.render_calls += 1;
            s.render_durations.record(render_dur);
        });
        if rc < 0 {
            shared.set_error(format!("mpv_render_context_render: {}", err_string(rc)));
            continue;
        }
        let t1 = Instant::now();
        let Some(bgra) = bgr0_to_bgra_strided(&buf, w, h, stride) else {
            shared.set_error("SW frame conversion: short buffer".into());
            continue;
        };
        let convert_dur = t1.elapsed();
        shared.with_stats(|s| s.convert_durations.record(convert_dur));
        seq += 1;
        shared.publish_frame(FrameData {
            session,
            seq,
            width: w,
            height: h,
            bgra,
            rendered_at: Instant::now(),
        });
    }
    // SAFETY: freed exactly once, on the render thread, before the owner
    // calls mpv_terminate_destroy (owner joins this thread first).
    unsafe { mpv_render_context_free(ctx) };
}

// ---------------------------------------------------------------------------
// Owner thread / session lifecycle
// ---------------------------------------------------------------------------

struct Session {
    handle: Handle,
    render_thread: Option<JoinHandle<()>>,
    render_stop: Arc<AtomicBool>,
    media: PathBuf,
}

unsafe extern "C" fn wakeup_cb(ctx: *mut c_void) {
    // SAFETY: ctx points at Shared::event_ready (AtomicBool inside the
    // Arc<Shared> held alive by the owner thread). Wake only.
    unsafe {
        let flag = &*(ctx.cast::<AtomicBool>());
        flag.store(true, Ordering::SeqCst);
    }
}

#[allow(clippy::too_many_lines)]
fn create_session(shared: &Arc<Shared>, media: PathBuf) -> Result<Session, String> {
    // SAFETY: mpv_create has no preconditions.
    let raw = unsafe { mpv_create() };
    if raw.is_null() {
        return Err("mpv_create returned null".into());
    }
    let handle = Handle(raw);

    let init = |handle: &Handle| -> Result<(), String> {
        handle.set_option("config", "no")?;
        handle.set_option("vo", "libmpv")?;
        handle.set_option("hwdec", "no")?; // honest SW decode for this spike
        handle.set_option("input-default-bindings", "no")?;
        handle.set_option("input-vo-keyboard", "no")?;
        handle.set_option("video-timing-offset", "0")?;
        // SAFETY: owner thread, handle just created.
        let rc = unsafe { mpv_initialize(handle.0) };
        check(rc, "mpv_initialize")?;
        Ok(())
    };
    if let Err(e) = init(&handle) {
        // SAFETY: aborting init still requires terminate on the handle.
        unsafe { mpv_terminate_destroy(handle.0) };
        return Err(e);
    }

    // Wakeup callback ctx: stable address inside Arc<Shared>.
    let event_ptr: *mut c_void = addr_of!(shared.event_ready).cast_mut().cast();
    // SAFETY: owner thread; Shared outlives the session (owner holds a clone).
    unsafe { mpv_set_wakeup_callback(handle.0, Some(wakeup_cb), event_ptr) };
    // SAFETY: owner thread only.
    let log_rc = unsafe { mpv_request_log_messages(handle.0, cstr("warn").as_ptr()) };
    let _ = log_rc;

    for (name, fmt) in [
        ("time-pos", FORMAT_DOUBLE),
        ("duration", FORMAT_DOUBLE),
        ("pause", FORMAT_FLAG),
        ("volume", FORMAT_DOUBLE),
        ("speed", FORMAT_DOUBLE),
        ("aid", FORMAT_STRING),
        ("sid", FORMAT_STRING),
        ("eof-reached", FORMAT_FLAG),
        ("idle-active", FORMAT_FLAG),
        ("path", FORMAT_STRING),
    ] {
        handle.observe(name, fmt);
    }

    // Render context: SW backend, created from the owner thread, used and
    // freed exclusively by the render thread (no GL context to migrate;
    // ADVANCED_CONTROL deliberately off — see module docs).
    let session = shared.session_gen.load(Ordering::SeqCst) + 1;
    shared.session_gen.store(session, Ordering::SeqCst);
    let api = cstr("sw");
    let mut advanced = 0 as c_int;
    let mut params = [
        MpvRenderParam {
            type_: RP_API_TYPE,
            data: api.as_ptr().cast_mut().cast::<c_void>(),
        },
        MpvRenderParam {
            type_: RP_ADVANCED_CONTROL,
            data: std::ptr::addr_of_mut!(advanced).cast::<c_void>(),
        },
        MpvRenderParam {
            type_: RP_INVALID,
            data: std::ptr::null_mut(),
        },
    ];
    let mut rctx: *mut MpvRenderContext = std::ptr::null_mut();
    // SAFETY: params valid for the call; handle alive.
    let rc = unsafe {
        mpv_render_context_create(std::ptr::addr_of_mut!(rctx), handle.0, params.as_mut_ptr())
    };
    if rc < 0 || rctx.is_null() {
        // No render thread or callback exists yet, so reverse-order cleanup
        // is just destroying the core (no leaked handle, no dangling ctx).
        let detail = if rc < 0 {
            format!("{} ({rc})", err_string(rc))
        } else {
            "returned null context".to_string()
        };
        // SAFETY: owner thread; handle still owned here.
        unsafe { mpv_terminate_destroy(handle.0) };
        return Err(format!("mpv_render_context_create(sw): {detail}"));
    }

    let signal = WakeSignal::new();
    let signal_for_cb = Arc::clone(&signal);
    let cb_ptr = Arc::as_ptr(&signal_for_cb).cast_mut().cast::<c_void>();
    // SAFETY: the render thread owns a `signal` clone for the whole context
    // lifetime, and frees the context before that clone is dropped.
    unsafe { mpv_render_context_set_update_callback(rctx, Some(render_update_cb), cb_ptr) };

    let stop = Arc::new(AtomicBool::new(false));
    let render_thread = {
        let shared2 = Arc::clone(shared);
        let stop2 = Arc::clone(&stop);
        let ctx_usize = rctx as usize;
        match thread::Builder::new()
            .name("spike-mpv-render".into())
            .spawn(move || render_loop(shared2, ctx_usize, signal, stop2, session))
        {
            Ok(join) => join,
            Err(e) => {
                // Reverse-order cleanup on spawn failure: no render thread
                // is running, so clear the callback first (the signal
                // allocation is still alive via `signal_for_cb` in this
                // scope), free the context on this thread, then terminate.
                unsafe {
                    mpv_render_context_set_update_callback(rctx, None, std::ptr::null_mut());
                    mpv_render_context_free(rctx);
                    mpv_terminate_destroy(handle.0);
                }
                return Err(format!("spawn render thread: {e}"));
            }
        }
    };
    // Setting the update callback above raises an immediate callback; also
    // wake once so the first (possibly black) frame is rendered promptly.
    signal_for_cb.wake();

    let media_str = media.to_string_lossy().into_owned();
    if let Err(e) = handle.command(&["loadfile", &media_str, "replace"]) {
        // Reverse-order cleanup: stop and join the render thread first
        // (it frees the render context), then clear the wakeup callback
        // and terminate the core. Nothing is leaked or left running.
        stop.store(true, Ordering::SeqCst);
        let _ = render_thread.join();
        unsafe {
            mpv_set_wakeup_callback(handle.0, None, std::ptr::null_mut());
            mpv_terminate_destroy(handle.0);
        }
        return Err(e);
    }
    shared.with_stats(|s| s.sessions_created += 1);
    shared.clear_error();
    handle.refresh_snapshot(shared, false);

    Ok(Session {
        handle,
        render_thread: Some(render_thread),
        render_stop: stop,
        media,
    })
}

fn teardown_session(shared: &Arc<Shared>, mut session: Session) {
    session.render_stop.store(true, Ordering::SeqCst);
    if let Some(join) = session.render_thread.take() {
        // Render thread frees the render context before returning.
        let _ = join.join();
    }
    // SAFETY: render context already freed; owner thread terminates the core.
    unsafe {
        mpv_set_wakeup_callback(session.handle.0, None, std::ptr::null_mut());
        mpv_terminate_destroy(session.handle.0);
    }
    shared.with_stats(|s| s.sessions_torn_down += 1);
    // Drop any stale frame from the dead session (generation fencing: the
    // frame's session != current session_gen once a new session starts).
    let _ = shared.take_frame();
    let mut snap = shared.snapshot();
    snap.loaded = false;
    snap.time_pos = None;
    shared.set_snapshot(snap);
}

fn handle_control(session: &mut Session, shared: &Arc<Shared>, ctrl: Control) -> OwnerAction {
    let h = &session.handle;
    let result: Result<OwnerAction, String> = (|| {
        match ctrl {
            Control::TogglePause => {
                h.command(&["cycle", "pause"])?;
                Ok(OwnerAction::Continue)
            }
            Control::SeekRelative(s) => {
                h.command(&["seek", &format!("{s}"), "relative"])?;
                Ok(OwnerAction::Continue)
            }
            Control::SeekAbsolute(s) => {
                h.command(&["seek", &format!("{s}"), "absolute"])?;
                Ok(OwnerAction::Continue)
            }
            Control::SetVolume(v) => {
                h.set_property("volume", &format!("{v:.0}"))?;
                Ok(OwnerAction::Continue)
            }
            Control::ToggleMute => {
                h.command(&["cycle", "mute"])?;
                Ok(OwnerAction::Continue)
            }
            Control::SetSpeed(v) => {
                h.set_property("speed", &format!("{v}"))?;
                Ok(OwnerAction::Continue)
            }
            Control::CycleAudio => {
                let snap = shared.snapshot();
                let audios = snap.audio_tracks();
                if !audios.is_empty() {
                    // mpv track ids are stable per file; cycle by position.
                    // Absent aid (not enumerated) starts at the first track.
                    let cur = audios.iter().position(|t| t.id == snap.aid);
                    let next = audios[next_track_index(cur, audios.len())];
                    h.set_property("aid", &next.id)?;
                }
                Ok(OwnerAction::Continue)
            }
            Control::CycleSub => {
                let snap = shared.snapshot();
                let subs = snap.sub_tracks();
                if !subs.is_empty() {
                    let mut choices: Vec<String> = vec!["no".to_string()];
                    choices.extend(subs.iter().map(|t| t.id.clone()));
                    let cur = choices.iter().position(|c| *c == snap.sid);
                    let next = &choices[next_track_index(cur, choices.len())];
                    h.set_property("sid", next)?;
                }
                Ok(OwnerAction::Continue)
            }
            Control::LoadReplace(path) => {
                let p = path.to_string_lossy().into_owned();
                shared.clear_error();
                h.command(&["loadfile", &p, "replace"])?;
                session.media = path;
                Ok(OwnerAction::Continue)
            }
            Control::Reopen => Ok(OwnerAction::Reopen),
            Control::Shutdown => Ok(OwnerAction::Shutdown),
        }
    })();
    match result {
        Ok(action) => action,
        Err(e) => {
            shared.set_error(e);
            OwnerAction::Continue
        }
    }
}

#[allow(clippy::too_many_lines, clippy::needless_pass_by_value)]
fn owner_loop(shared: Arc<Shared>, rx: mpsc::Receiver<Control>, initial: PathBuf) {
    let mut media = initial;
    'sessions: loop {
        let mut session = match create_session(&shared, media.clone()) {
            Ok(s) => s,
            Err(e) => {
                shared.set_error(format!("session create failed: {e}"));
                // Still drain controls so a Shutdown/Reopen can be honoured.
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(Control::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return;
                    }
                    Ok(Control::LoadReplace(p)) => {
                        media = p;
                        continue 'sessions;
                    }
                    Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => continue 'sessions,
                }
            }
        };

        let mut dirty = true;
        let mut last_refresh = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .unwrap_or_else(Instant::now);
        let mut loaded = false;
        loop {
            // 1) Controls (short poll; mpv_wait_event below also has a timeout)
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(ctrl) => {
                    let is_load = matches!(ctrl, Control::LoadReplace(_));
                    match handle_control(&mut session, &shared, ctrl) {
                        OwnerAction::Continue => {
                            if is_load {
                                loaded = false;
                                dirty = true;
                            }
                        }
                        OwnerAction::Reopen => {
                            media.clone_from(&session.media);
                            teardown_session(&shared, session);
                            continue 'sessions;
                        }
                        OwnerAction::Shutdown => {
                            teardown_session(&shared, session);
                            return;
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    teardown_session(&shared, session);
                    return;
                }
            }

            // 2) Drain mpv events without blocking.
            loop {
                // SAFETY: event pointer is valid until the next wait call;
                // log-message strings are copied before looping.
                let ev = unsafe { mpv_wait_event(session.handle.0, 0.0) };
                if ev.is_null() {
                    break;
                }
                // SAFETY: see above.
                let (id, err, data) = unsafe { ((*ev).event_id, (*ev).error, (*ev).data) };
                if id == EVENT_NONE {
                    break;
                }
                shared.with_stats(|s| s.update_callbacks += 1);
                match id {
                    EVENT_LOG_MESSAGE => {
                        // SAFETY: data valid until next wait_event call.
                        unsafe {
                            let msg = &*(data.cast::<MpvEventLogMessage>());
                            let text = if msg.text.is_null() {
                                String::new()
                            } else {
                                CStr::from_ptr(msg.text).to_string_lossy().into_owned()
                            };
                            let level = if msg.level.is_null() {
                                String::new()
                            } else {
                                CStr::from_ptr(msg.level).to_string_lossy().into_owned()
                            };
                            if level == "warn" || level == "error" || level == "fatal" {
                                let mut snap = shared.snapshot();
                                snap.last_log = Some(format!("{level}: {text}"));
                                shared.set_snapshot(snap);
                                eprintln!("[mpv {level}] {text}");
                            }
                        }
                    }
                    EVENT_FILE_LOADED => {
                        loaded = true;
                        dirty = true;
                        shared.clear_error();
                    }
                    EVENT_END_FILE => {
                        loaded = false;
                        dirty = true;
                    }
                    EVENT_START_FILE => {
                        loaded = false;
                    }
                    EVENT_PROPERTY_CHANGE => {
                        dirty = true;
                        // Copy name for potential debugging (unused beyond dirty).
                        unsafe {
                            let prop = &*(data.cast::<MpvEventProperty>());
                            let _ = prop.name;
                        }
                    }
                    EVENT_VIDEO_RECONFIG
                    | EVENT_SEEK
                    | EVENT_PLAYBACK_RESTART
                    | EVENT_QUEUE_OVERFLOW => {
                        dirty = true;
                    }
                    EVENT_SHUTDOWN => {
                        teardown_session(&shared, session);
                        return;
                    }
                    _ => {}
                }
                if err < 0 && id == EVENT_LOG_MESSAGE {
                    // log errors already captured above
                }
                // Prevent unbounded drains if events flood.
                if shared.event_ready.swap(false, Ordering::SeqCst) {
                    // wakeup flag consumed; loop continues draining anyway
                }
            }

            // 3) Throttled snapshot refresh (owner thread only).
            if dirty && last_refresh.elapsed() >= Duration::from_millis(100) {
                session.handle.refresh_snapshot(&shared, loaded);
                // Snapshot.loaded mirrors the event-tracked value.
                let mut snap = shared.snapshot();
                snap.loaded = loaded;
                shared.set_snapshot(snap);
                last_refresh = Instant::now();
                dirty = false;
            }
        }
    }
}

/// Public handle used by the GPUI view (main thread) and the headless runner.
/// Sending a control never calls mpv on the caller's thread.
pub struct PlayerHandle {
    tx: mpsc::Sender<Control>,
    owner: Option<JoinHandle<()>>,
}

impl PlayerHandle {
    pub fn start(shared: Arc<Shared>, media: PathBuf) -> (Self, mpsc::Sender<Control>) {
        let (tx, rx) = mpsc::channel::<Control>();
        let owner = thread::Builder::new()
            .name("spike-mpv-owner".into())
            .spawn(move || owner_loop(shared, rx, media))
            .expect("spawn mpv owner thread");
        let sender = tx.clone();
        (
            Self {
                tx,
                owner: Some(owner),
            },
            sender,
        )
    }

    pub fn shutdown(&mut self) {
        let _ = self.tx.send(Control::Shutdown);
        if let Some(join) = self.owner.take() {
            let _ = join.join();
        }
    }
}

impl Drop for PlayerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Headless (no GPUI) runner: proves the player core on its own and gives a
/// render-cost baseline without GPUI atlas uploads.
pub fn run_headless(shared: &Arc<Shared>, media: PathBuf, secs: u64) -> i32 {
    let (mut player, _tx) = PlayerHandle::start(Arc::clone(shared), media);
    thread::sleep(Duration::from_secs(secs));
    let stats = shared.stats();
    let snap = shared.snapshot();
    let fps = stats.fps(shared.started_at);
    println!(
        "HEADLESS frames_published={} frames_displayed(taken)={} fps={fps:.1} \
         render_mean_ms={:.2} render_max_ms={:.2} convert_mean_ms={:.3} convert_max_ms={:.3} \
         dropped_unshown={} waits_gt50ms={} time_pos={:?} duration={:?} paused={} \
         volume={} aid={} sid={} tracks={} error={:?} last_log={:?}",
        stats.frames_published,
        stats.frames_displayed,
        stats.render_durations.mean_ms(),
        stats.render_durations.max_ms(),
        stats.convert_durations.mean_ms(),
        stats.convert_durations.max_ms(),
        stats.frames_dropped_unshown,
        stats.watchdog_timeouts,
        snap.time_pos,
        snap.duration,
        snap.paused,
        snap.volume,
        snap.aid,
        snap.sid,
        snap.tracks.len(),
        snap.error,
        snap.last_log,
    );
    player.shutdown();
    i32::from(stats.frames_published <= 10)
}

#[cfg(test)]
mod tests {
    use super::next_track_index;

    #[test]
    fn next_track_index_wraps_and_defaults() {
        assert_eq!(
            next_track_index(None, 3),
            0,
            "absent current starts at first"
        );
        assert_eq!(next_track_index(Some(0), 3), 1);
        assert_eq!(next_track_index(Some(1), 3), 2);
        assert_eq!(next_track_index(Some(2), 3), 0, "wraps past the end");
        assert_eq!(next_track_index(None, 1), 0);
        assert_eq!(next_track_index(Some(0), 1), 0);
    }
}
