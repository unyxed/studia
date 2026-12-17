//! Semantic Light/Dark/System token resolution for the Phase 01 spike.
//!
//! Core values come from `DESIGN.md` (Quiet-informed Neutral ramp). Components
//! consume roles, never raw hex. Derived roles (`border`, `hover`, `muted`, …)
//! are computed from core roles by documented compositing so light and dark
//! stay paired by construction.

use std::path::PathBuf;
use std::process::Command;

/// A resolved appearance (never "system" itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    /// Parses `light` / `dark` (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

/// The user's theme preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemePreference {
    Light,
    Dark,
    System,
}

impl ThemePreference {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        }
    }

    /// Parses `light` / `dark` / `system` (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

/// An sRGB colour with alpha (`a` in 0.0..=1.0). Kept GPUI-free on purpose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Srgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Srgb {
    #[must_use]
    pub const fn rgb(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xff) as u8,
            g: ((hex >> 8) & 0xff) as u8,
            b: (hex & 0xff) as u8,
            a: 1.0,
        }
    }

    #[must_use]
    pub const fn rgba(hex: u32, a: f32) -> Self {
        let mut c = Self::rgb(hex);
        c.a = a;
        c
    }

    #[must_use]
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    #[must_use]
    pub const fn hex(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Composites this colour over an opaque background, returning an opaque colour.
    #[must_use]
    pub fn over(self, bg: Self) -> Self {
        let mix = |fg: u8, bg: u8| -> u8 {
            let fg = f32::from(fg);
            let bg = f32::from(bg);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let v = (fg * self.a + bg * (1.0 - self.a)).round() as u8;
            v
        };
        Self {
            r: mix(self.r, bg.r),
            g: mix(self.g, bg.g),
            b: mix(self.b, bg.b),
            a: 1.0,
        }
    }

    /// WCAG 2.x relative luminance of the RGB channels (alpha ignored; call
    /// [`Self::over`] first for translucent colours).
    #[must_use]
    pub fn luminance(self) -> f64 {
        fn channel(v: u8) -> f64 {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// WCAG contrast ratio against `other`. Both colours should be opaque
    /// (composite translucent colours over their real background first).
    #[must_use]
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }
}

/// Complete semantic token set for one resolved appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub appearance: Appearance,
    // Core roles (DESIGN.md).
    pub canvas: Srgb,
    pub surface: Srgb,
    pub ink: Srgb,
    pub secondary: Srgb,
    pub accent: Srgb,
    pub danger: Srgb,
    // Supporting functional roles.
    pub on_accent: Srgb,
    pub focus: Srgb,
    pub scrim: Srgb,
    // Derived roles (documented compositing, see `build`).
    pub border: Srgb,
    pub input_border: Srgb,
    pub hover: Srgb,
    pub muted: Srgb,
    pub on_danger: Srgb,
    pub disabled_fg: Srgb,
    pub disabled_fill: Srgb,
    /// Hovered destructive fill: `danger` moved 15% toward `ink` (darker in
    /// Light, lighter in Dark) so `on_danger` text stays ≥ 4.5:1 on hover.
    pub danger_hover: Srgb,
    /// Secondary-strength text that remains ≥ 4.5:1 on `muted` fills
    /// (unselected segmented labels): `ink` at 65% over `muted`.
    pub secondary_on_muted: Srgb,
    /// Same treatment for `hover` fills (unselected nav rows on hover).
    pub secondary_on_hover: Srgb,
    /// Primary-button hover fill: `accent` at 82% over `surface`
    /// (Quiet/shadcn `primary/80` treatment, kept opaque for GPUI shadows).
    pub accent_hover: Srgb,
}

impl Tokens {
    #[must_use]
    pub fn light() -> Self {
        Self::build(Appearance::Light)
    }

    #[must_use]
    pub fn dark() -> Self {
        Self::build(Appearance::Dark)
    }

    #[must_use]
    pub fn for_appearance(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Light => Self::light(),
            Appearance::Dark => Self::dark(),
        }
    }

    fn build(appearance: Appearance) -> Self {
        let (canvas, surface, ink, secondary, accent, danger, on_accent, focus, on_danger) =
            match appearance {
                Appearance::Light => (
                    Srgb::rgb(0x00FA_FAFA),
                    Srgb::rgb(0x00FF_FFFF),
                    Srgb::rgb(0x000A_0A0A),
                    Srgb::rgb(0x0073_7373),
                    Srgb::rgb(0x0017_1717),
                    Srgb::rgb(0x00E7_000B),
                    Srgb::rgb(0x00FA_FAFA), // on #171717
                    Srgb::rgb(0x0073_7373), // secondary-strength: >= 4.5:1 on canvas/surface
                    Srgb::rgb(0x00FF_FFFF), // on #E7000B
                ),
                Appearance::Dark => (
                    Srgb::rgb(0x001C_1C1C),
                    Srgb::rgb(0x0026_2626),
                    Srgb::rgb(0x00FA_FAFA),
                    Srgb::rgb(0x00A1_A1A1),
                    Srgb::rgb(0x00E5_E5E5),
                    Srgb::rgb(0x00FF_6467),
                    Srgb::rgb(0x0017_1717), // on #E5E5E5
                    Srgb::rgb(0x00A1_A1A1),
                    Srgb::rgb(0x000A_0A0A), // on #FF6467 (white would be only ~2.9:1)
                ),
            };

        // Derived roles, composited over the surface/canvas they sit on:
        // - border:       ink at 10% over surface (light #E7E7E7; dark #3B3B3B)
        // - input_border: ink at 15% over surface
        // - hover:        ink at 6% over surface (hovered row/button fill on `surface`)
        // - muted:        ink at 5% over canvas (selected row, progress track, segmented track)
        // - disabled_fg:  ink at 50% over surface (WCAG-exempt, still >= 3:1)
        // - disabled_fill: ink at 8% over surface (a quiet fill that keeps
        //   `disabled_fg` above 3:1 in both themes; an accent-tinted fill
        //   collapsed to the same grey as the text in the first spike build)
        let border = ink.with_alpha(0.10).over(surface);
        let input_border = ink.with_alpha(0.15).over(surface);
        let hover = ink.with_alpha(0.06).over(surface);
        let muted = ink.with_alpha(0.05).over(canvas);
        let disabled_fg = ink.with_alpha(0.50).over(surface);
        let disabled_fill = ink.with_alpha(0.08).over(surface);
        let danger_hover = ink.with_alpha(0.15).over(danger);
        let secondary_on_muted = ink.with_alpha(0.65).over(muted);
        let secondary_on_hover = ink.with_alpha(0.65).over(hover);
        let accent_hover = accent.with_alpha(0.82).over(surface);

        Self {
            appearance,
            canvas,
            surface,
            ink,
            secondary,
            accent,
            danger,
            on_accent,
            focus,
            // Modal scrim / media-control backing: black at 50% over whatever is
            // beneath. Text never sits directly on `scrim` over arbitrary
            // content except the synthetic near-black media frame (see evidence).
            scrim: Srgb::rgba(0x0000_0000, 0.50),
            border,
            input_border,
            hover,
            muted,
            on_danger,
            disabled_fg,
            disabled_fill,
            danger_hover,
            secondary_on_muted,
            secondary_on_hover,
            accent_hover,
        }
    }
}

/// Result of resolving a preference against the detected system appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedTheme {
    pub tokens: Tokens,
    pub preference: ThemePreference,
    /// Detected system appearance, if any (recorded for display/diagnostics).
    pub system: Option<Appearance>,
    /// True only when preference is System, detection failed, and we fell back
    /// to Light. Fallback is deliberate and documented: Light is the default
    /// that needs no platform signal.
    pub used_light_fallback: bool,
}

/// Resolves Light/Dark/System. `System` follows `system`; when that is `None`
/// it resolves to Light and flags `used_light_fallback`.
#[must_use]
pub fn resolve(preference: ThemePreference, system: Option<Appearance>) -> ResolvedTheme {
    let (appearance, used_light_fallback) = match preference {
        ThemePreference::Light => (Appearance::Light, false),
        ThemePreference::Dark => (Appearance::Dark, false),
        ThemePreference::System => match system {
            Some(a) => (a, false),
            None => (Appearance::Light, true),
        },
    };
    ResolvedTheme {
        tokens: Tokens::for_appearance(appearance),
        preference,
        system,
        used_light_fallback,
    }
}

// ---------------------------------------------------------------------------
// System detection (spike-grade, Linux/GNOME-flavoured).
//
// Production should use the XDG settings portal asynchronously; here a
// synchronous best-effort probe is enough to prove resolution, and every
// step degrades to `None` -> documented Light fallback. Order:
//   1. `STUDIA_SYSTEM_APPEARANCE=light|dark` (explicit test/screenshot override)
//   2. `gsettings get org.gnome.desktop.interface color-scheme`
//   3. `~/.config/gtk-3.0/settings.ini` `gtk-application-prefer-dark-theme`
// ---------------------------------------------------------------------------

/// Parses `gsettings ... color-scheme` output such as `'prefer-dark'`.
#[must_use]
pub fn parse_color_scheme_output(output: &str) -> Option<Appearance> {
    let text = output.trim().trim_matches('\'').trim_matches('"');
    match text {
        "prefer-dark" => Some(Appearance::Dark),
        "prefer-light" => Some(Appearance::Light),
        _ => None,
    }
}

/// Parses GTK `settings.ini` content for `gtk-application-prefer-dark-theme`.
#[must_use]
pub fn parse_gtk_settings(text: &str) -> Option<Appearance> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("gtk-application-prefer-dark-theme=") {
            return match value.trim() {
                "true" | "1" => Some(Appearance::Dark),
                "false" | "0" => Some(Appearance::Light),
                _ => None,
            };
        }
    }
    None
}

/// Detects the system appearance, or `None` when no signal is available.
#[must_use]
pub fn detect_system_appearance() -> Option<Appearance> {
    if let Ok(value) = std::env::var("STUDIA_SYSTEM_APPEARANCE")
        && let Some(a) = Appearance::parse(&value)
    {
        return Some(a);
    }

    if let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        && output.status.success()
        && let Ok(text) = String::from_utf8(output.stdout)
        && let Some(a) = parse_color_scheme_output(&text)
    {
        return Some(a);
    }

    if let Ok(home) = std::env::var("HOME") {
        let path: PathBuf = [home.as_str(), ".config", "gtk-3.0", "settings.ini"]
            .iter()
            .collect();
        if let Ok(text) = std::fs::read_to_string(path)
            && let Some(a) = parse_gtk_settings(&text)
        {
            return Some(a);
        }
    }

    None
}

/// Parses `gsettings ... enable-animations` output (`true`/`false`).
#[must_use]
pub fn parse_animations_output(output: &str) -> Option<bool> {
    match output.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Best-effort reduced-motion detection: `None` means "unknown, assume motion
/// is allowed". `STUDIA_REDUCED_MOTION=1|0` overrides for tests/screenshots.
#[must_use]
pub fn detect_reduced_motion() -> Option<bool> {
    if let Ok(value) = std::env::var("STUDIA_REDUCED_MOTION") {
        return match value.trim() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        };
    }

    if let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        && output.status.success()
        && let Ok(text) = String::from_utf8(output.stdout)
        && let Some(enabled) = parse_animations_output(&text)
    {
        return Some(!enabled);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both() -> [(Appearance, Tokens); 2] {
        [
            (Appearance::Light, Tokens::light()),
            (Appearance::Dark, Tokens::dark()),
        ]
    }

    #[test]
    fn core_tokens_match_design_contract() {
        let l = Tokens::light();
        assert_eq!(l.canvas.hex(), 0x00FA_FAFA);
        assert_eq!(l.surface.hex(), 0x00FF_FFFF);
        assert_eq!(l.ink.hex(), 0x000A_0A0A);
        assert_eq!(l.secondary.hex(), 0x0073_7373);
        assert_eq!(l.accent.hex(), 0x0017_1717);
        assert_eq!(l.danger.hex(), 0x00E7_000B);

        let d = Tokens::dark();
        assert_eq!(d.canvas.hex(), 0x001C_1C1C);
        assert_eq!(d.surface.hex(), 0x0026_2626);
        assert_eq!(d.ink.hex(), 0x00FA_FAFA);
        assert_eq!(d.secondary.hex(), 0x00A1_A1A1);
        assert_eq!(d.accent.hex(), 0x00E5_E5E5);
        assert_eq!(d.danger.hex(), 0x00FF_6467);
    }

    #[test]
    fn hex_round_trips() {
        for hex in [0x00_0000u32, 0x00FA_FAFA, 0x00E7_000B, 0x0012_3456] {
            assert_eq!(Srgb::rgb(hex).hex(), hex);
        }
    }

    #[test]
    fn explicit_preferences_ignore_system() {
        assert_eq!(
            resolve(ThemePreference::Light, Some(Appearance::Dark))
                .tokens
                .appearance,
            Appearance::Light
        );
        assert_eq!(
            resolve(ThemePreference::Dark, Some(Appearance::Light))
                .tokens
                .appearance,
            Appearance::Dark
        );
    }

    #[test]
    fn system_follows_detection_and_falls_back_to_light() {
        let dark = resolve(ThemePreference::System, Some(Appearance::Dark));
        assert_eq!(dark.tokens.appearance, Appearance::Dark);
        assert!(!dark.used_light_fallback);

        let unknown = resolve(ThemePreference::System, None);
        assert_eq!(unknown.tokens.appearance, Appearance::Light);
        assert!(unknown.used_light_fallback);
        assert_eq!(unknown.system, None);
    }

    #[test]
    fn parses_preferences_and_appearances() {
        assert_eq!(ThemePreference::parse("Dark"), Some(ThemePreference::Dark));
        assert_eq!(
            ThemePreference::parse(" system "),
            Some(ThemePreference::System)
        );
        assert_eq!(ThemePreference::parse("blue"), None);
        assert_eq!(Appearance::parse("LIGHT"), Some(Appearance::Light));
    }

    #[test]
    fn parses_platform_probe_outputs() {
        assert_eq!(
            parse_color_scheme_output("'prefer-dark'\n"),
            Some(Appearance::Dark)
        );
        assert_eq!(
            parse_color_scheme_output("'prefer-light'"),
            Some(Appearance::Light)
        );
        assert_eq!(parse_color_scheme_output("'default'"), None);
        let ini = "[Settings]\ngtk-application-prefer-dark-theme=true\n";
        assert_eq!(parse_gtk_settings(ini), Some(Appearance::Dark));
        assert_eq!(
            parse_gtk_settings("gtk-application-prefer-dark-theme=false"),
            Some(Appearance::Light)
        );
        assert_eq!(parse_gtk_settings("[Settings]\n"), None);
        assert_eq!(parse_animations_output("false\n"), Some(false));
        assert_eq!(parse_animations_output("yes"), None);
    }

    /// Every resting text pairing the gallery renders must meet WCAG AA
    /// (4.5:1). Interactive-state pairings are pinned separately in
    /// `interactive_state_pairs_meet_wcag_aa`: raw `secondary`/`danger` text
    /// never sits on `muted`/`hover` fills — derived tokens are used there.
    #[test]
    fn text_pairs_meet_wcag_aa_in_both_themes() {
        let mut failures = Vec::new();
        for (appearance, t) in both() {
            let pairs: [(&str, Srgb, Srgb); 10] = [
                ("ink/canvas", t.ink, t.canvas),
                ("ink/surface", t.ink, t.surface),
                ("ink/muted", t.ink, t.muted),
                ("ink/hover", t.ink, t.hover),
                ("secondary/canvas", t.secondary, t.canvas),
                ("secondary/surface", t.secondary, t.surface),
                ("danger/canvas", t.danger, t.canvas),
                ("danger/surface", t.danger, t.surface),
                ("on_accent/accent", t.on_accent, t.accent),
                ("on_danger/danger", t.on_danger, t.danger),
            ];
            for (name, fg, bg) in pairs {
                let ratio = fg.contrast(bg);
                if ratio < 4.5 {
                    failures.push(format!("{appearance:?} {name}: {ratio:.2} < 4.5"));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "contrast failures:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn focus_ring_meets_non_text_contrast() {
        for (appearance, t) in both() {
            for (name, bg) in [("canvas", t.canvas), ("surface", t.surface)] {
                let ratio = t.focus.contrast(bg);
                assert!(
                    ratio >= 3.0,
                    "{appearance:?} focus/{name}: {ratio:.2} < 3.0"
                );
            }
        }
    }

    #[test]
    fn disabled_text_stays_distinguishable() {
        // WCAG exempts inactive components, but the spike holds a floor of
        // 3:1 so disabled controls remain visible, not decorative.
        for (appearance, t) in both() {
            let ratio = t.disabled_fg.contrast(t.surface);
            assert!(
                ratio >= 3.0,
                "{appearance:?} disabled/surface: {ratio:.2} < 3.0"
            );
            let ratio = t.disabled_fg.contrast(t.disabled_fill);
            assert!(
                ratio >= 3.0,
                "{appearance:?} disabled/disabled_fill: {ratio:.2} < 3.0"
            );
        }
    }

    #[test]
    fn scrim_darkens_white_content_substantially() {
        for t in [Tokens::light(), Tokens::dark()] {
            // Background seen through the scrim: scrim composited over canvas.
            let composited = t.scrim.over(t.canvas);
            // White control labels on that backing must clear 3:1 at minimum;
            // the media surface goes further with a near-black frame.
            let ratio = Srgb::rgb(0x00FF_FFFF).contrast(composited);
            assert!(ratio >= 3.0, "scrim composite ratio {ratio:.2}");
        }
    }

    /// Pins every derived hex value. This test is the source of truth for the
    /// token table in docs/spikes/theme-gallery.md — if a formula changes, both
    /// must change together.
    #[test]
    fn derived_token_hex_values_are_pinned() {
        let l = Tokens::light();
        assert_eq!(l.border.hex(), 0x00E7_E7E7);
        assert_eq!(l.input_border.hex(), 0x00DA_DADA);
        assert_eq!(l.hover.hex(), 0x00F0_F0F0);
        assert_eq!(l.muted.hex(), 0x00EE_EEEE);
        assert_eq!(l.disabled_fg.hex(), 0x0085_8585);
        assert_eq!(l.disabled_fill.hex(), 0x00EB_EBEB);
        assert_eq!(l.danger_hover.hex(), 0x00C6_020B);
        assert_eq!(l.secondary_on_muted.hex(), 0x005A_5A5A);
        assert_eq!(l.secondary_on_hover.hex(), 0x005B_5B5B);
        assert_eq!(l.accent_hover.hex(), 0x0041_4141);

        let d = Tokens::dark();
        assert_eq!(d.border.hex(), 0x003B_3B3B);
        assert_eq!(d.input_border.hex(), 0x0046_4646);
        assert_eq!(d.hover.hex(), 0x0033_3333);
        assert_eq!(d.muted.hex(), 0x0027_2727);
        assert_eq!(d.disabled_fg.hex(), 0x0090_9090);
        assert_eq!(d.disabled_fill.hex(), 0x0037_3737);
        assert_eq!(d.danger_hover.hex(), 0x00FE_7B7D);
        assert_eq!(d.secondary_on_muted.hex(), 0x00B0_B0B0);
        assert_eq!(d.secondary_on_hover.hex(), 0x00B4_B4B4);
        assert_eq!(d.accent_hover.hex(), 0x00C3_C3C3);
    }

    /// Every foreground/background pairing rendered in an *interactive* state
    /// (hover, selected, unselected-on-track, media bar) must meet WCAG AA.
    /// Raw `secondary` and `danger` text are never rendered on `muted`/`hover`
    /// fills (Light: 4.09:1 / 4.19:1) — the derived tokens below are.
    #[test]
    fn interactive_state_pairs_meet_wcag_aa() {
        let mut failures = Vec::new();
        for (appearance, t) in both() {
            // Media-bar stack from main.rs: near-black synthetic frame, then
            // `scrim`, then the seek button's white-15% hover fill.
            let frame = Srgb::rgb(0x0011_1111);
            let bar = t.scrim.over(frame);
            let seek_hover = Srgb::rgb(0x00FF_FFFF).with_alpha(0.15).over(bar);
            let white = Srgb::rgb(0x00FF_FFFF);
            let pairs: [(&str, Srgb, Srgb); 11] = [
                // Unselected segmented label sits on the `muted` track.
                ("secondary_on_muted/muted", t.secondary_on_muted, t.muted),
                // Unselected nav row label while its row is hovered.
                ("secondary_on_hover/hover", t.secondary_on_hover, t.hover),
                // Selected nav row / hovered rows with primary text.
                ("ink/muted", t.ink, t.muted),
                ("ink/hover", t.ink, t.hover),
                // Selected segment label on its raised `surface` fill.
                ("ink/surface", t.ink, t.surface),
                // Primary button resting and hovered.
                ("on_accent/accent", t.on_accent, t.accent),
                ("on_accent/accent_hover", t.on_accent, t.accent_hover),
                // Destructive button resting and hovered; menu "Delete" hover.
                ("on_danger/danger", t.on_danger, t.danger),
                ("on_danger/danger_hover", t.on_danger, t.danger_hover),
                // Media bar labels over scrim; seek button on its hover fill.
                ("white/scrim-over-frame", white, bar),
                ("white/seek_hover", white, seek_hover),
            ];
            for (name, fg, bg) in pairs {
                let ratio = fg.contrast(bg);
                if ratio < 4.5 {
                    failures.push(format!("{appearance:?} {name}: {ratio:.2} < 4.5"));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "interactive contrast failures:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn derived_tokens_are_paired_and_ordered() {
        let l = Tokens::light();
        let d = Tokens::dark();
        // Light derived fills sit between canvas and ink luminance; dark above canvas.
        assert!(l.muted.luminance() < l.canvas.luminance());
        assert!(d.muted.luminance() > d.canvas.luminance());
        assert!(l.hover.luminance() < l.surface.luminance());
        assert!(d.hover.luminance() > d.surface.luminance());
        assert_ne!(l.border, d.border);
        assert_ne!(l.input_border, d.input_border);
    }
}
