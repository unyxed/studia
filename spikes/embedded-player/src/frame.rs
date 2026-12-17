//! Pure, safe frame conversion and timing statistics (no FFI, no GPUI).

use std::time::{Duration, Instant};

/// One software-rendered frame handed from the mpv render thread to the UI.
///
/// `bgra` is tightly packed BGRA8 (`B,G,R,255` per pixel). GPUI's
/// `RenderImage` pipeline stores BGRA: its image decode swaps RGBA→BGRA
/// (`gpui` platform.rs) and the wgpu atlas texture is `Bgra8Unorm`, so mpv
/// `bgr0` bytes are preserved as-is with the unused byte replaced by alpha.

#[derive(Debug)]
pub struct FrameData {
    pub session: u64,
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub rendered_at: Instant,
}

/// Convert one mpv SW frame in `bgr0` layout (byte order B,G,R,unused per
/// pixel, rows possibly padded to `stride`) into tightly packed BGRA8.
///
/// This is the byte order GPUI expects in a `RenderImage` frame buffer
/// (see `FrameData::bgra`), so channels are *preserved*, not swapped: the
/// only change is dropping mpv's uninitialized 4th byte and writing alpha
/// 255. Returns `None` on a size mismatch instead of panicking.
#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn bgr0_to_bgra_strided(
    bgr0: &[u8],
    width: u32,
    height: u32,
    stride: usize,
) -> Option<Vec<u8>> {
    let width = width as usize;
    let height = height as usize;
    let pixels = width.checked_mul(height)?;
    let row_bytes = width.checked_mul(4)?;
    if stride < row_bytes {
        return None;
    }
    if height == 0 {
        return Some(Vec::new());
    }
    let needed = stride.checked_mul(height - 1)?.checked_add(row_bytes)?;
    if bgr0.len() < needed {
        return None;
    }
    let mut out = vec![0u8; pixels * 4];
    for y in 0..height {
        let row = &bgr0[y * stride..y * stride + width * 4];
        for (src, dst) in row
            .chunks_exact(4)
            .zip(out[y * width * 4..(y + 1) * width * 4].chunks_exact_mut(4))
        {
            dst[0] = src[0]; // B (preserved)
            dst[1] = src[1]; // G (preserved)
            dst[2] = src[2]; // R (preserved)
            dst[3] = 255; // A (mpv's 4th byte is uninitialized garbage)
        }
    }
    Some(out)
}

/// Rolling summary of measured durations. Kept deliberately tiny: count,
/// total and max are enough to report mean/p95-style claims honestly in a
/// spike without pretending at percentiles we did not compute.
#[derive(Debug, Default, Clone, Copy)]
pub struct DurationStats {
    pub count: u64,
    pub total_us: u64,
    pub max_us: u64,
}

#[allow(clippy::cast_precision_loss)]
impl DurationStats {
    pub fn record(&mut self, d: Duration) {
        let us = u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
        self.count += 1;
        self.total_us = self.total_us.saturating_add(us);
        self.max_us = self.max_us.max(us);
    }

    pub fn mean_us(&self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            self.total_us as f64 / self.count as f64
        }
    }

    pub fn mean_ms(&self) -> f64 {
        self.mean_us() / 1000.0
    }

    pub fn max_ms(&self) -> f64 {
        self.max_us as f64 / 1000.0
    }
}

/// All counters shared between the mpv threads and the GPUI main thread.
/// Guarded by one mutex in `Shared`; contention is trivial (a few updates
/// per frame, never held across an mpv or GPUI call).
#[derive(Debug, Default, Clone, Copy)]
pub struct SpikeStats {
    pub update_callbacks: u64,
    pub render_calls: u64,
    pub frames_published: u64,
    pub frames_displayed: u64,
    pub frames_dropped_unshown: u64,
    pub render_durations: DurationStats,
    pub convert_durations: DurationStats,
    pub ui_tick_durations: DurationStats,
    pub ui_tick_gaps: DurationStats,
    pub render_image_build: DurationStats,
    pub sessions_created: u64,
    pub sessions_torn_down: u64,
    pub watchdog_timeouts: u64,
}

#[allow(clippy::cast_precision_loss)]
impl SpikeStats {
    pub fn fps(&self, started: Instant) -> f64 {
        let secs = started.elapsed().as_secs_f64();
        if secs <= 0.0 {
            0.0
        } else {
            self.frames_published as f64 / secs
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgr0_to_bgra_preserves_channel_order_and_sets_alpha() {
        // Two pixels: (B=10,G=20,R=30,garbage=0xEE), (B=200,G=100,R=50,garbage=0).
        // GPUI RenderImage frames are BGRA, so B,G,R order is preserved as-is.
        let src = [10u8, 20, 30, 0xEE, 200, 100, 50, 0];
        let out = bgr0_to_bgra_strided(&src, 2, 1, 8).expect("valid size");
        assert_eq!(out, vec![10, 20, 30, 255, 200, 100, 50, 255]);
    }

    #[test]
    fn bgr0_to_bgra_respects_padded_stride() {
        // 2x2, stride 16: 8 bytes of pixel data then 8 bytes of padding/garbage per row.
        let src = [
            1u8, 2, 3, 0xEE, 4, 5, 6, 0xEE, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 7u8, 8,
            9, 0xEE, 10, 11, 12, 0xEE, 0xCD, 0xCD, 0xCD, 0xCD, 0xCD, 0xCD, 0xCD, 0xCD,
        ];
        let out = bgr0_to_bgra_strided(&src, 2, 2, 16).expect("valid size");
        assert_eq!(
            out,
            vec![1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
    }

    #[test]
    fn bgr0_to_bgra_rejects_short_buffers_and_tight_stride() {
        assert!(bgr0_to_bgra_strided(&[1, 2, 3], 2, 1, 8).is_none());
        assert!(bgr0_to_bgra_strided(&[], 0, 0, 0).is_some());
        // stride smaller than width*4 must be rejected
        assert!(bgr0_to_bgra_strided(&[0u8; 32], 2, 1, 4).is_none());
    }

    #[test]
    fn duration_stats_mean_and_max() {
        let mut s = DurationStats::default();
        assert_eq!(s.mean_ms(), 0.0);
        s.record(Duration::from_millis(2));
        s.record(Duration::from_millis(4));
        assert_eq!(s.count, 2);
        assert_eq!(s.mean_ms(), 3.0);
        assert_eq!(s.max_ms(), 4.0);
    }
}
