//! Phase 01 native theme/component gallery spike.
//!
//! Disposable evidence harness — synthetic content only, never shipped in the
//! production window. Run:
//!   `theme-gallery [light|dark|system] [--reduced-motion|--no-reduced-motion]`
//! Default preference is System (resolved via the theme module, Light fallback).

#![allow(clippy::cast_precision_loss)]

use gpui::{
    Anchor, App, Bounds, Context, CursorStyle, Div, FocusHandle, Focusable, Hsla, KeyBinding,
    KeyDownEvent, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions, actions,
    anchored, deferred, div, point, prelude::*, px, relative, rgb, size,
};

actions!(gallery_focus, [FocusNext, FocusPrevious]);
use gpui_platform::application;
use theme_gallery_spike::theme::{
    Appearance, ResolvedTheme, ThemePreference, Tokens, detect_reduced_motion,
    detect_system_appearance, resolve,
};

const FONT: &str = "Liberation Sans";
const MEDIA_SECONDS_TOTAL: u32 = 720;

fn hsla(c: theme_gallery_spike::theme::Srgb) -> Hsla {
    Hsla::from(gpui::Rgba {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: c.a,
    })
}

fn transparent() -> Hsla {
    Hsla::from(gpui::Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    })
}

fn fmt_clock(total_seconds: u32) -> String {
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}

/// Creates a tab-stop focus handle with an explicit traversal order.
fn tab_handle(cx: &mut Context<Gallery>, index: isize) -> FocusHandle {
    cx.focus_handle().tab_index(index).tab_stop(true)
}

#[allow(clippy::struct_excessive_bools)] // spike view-state flags, each independent
struct Gallery {
    preference: ThemePreference,
    system: Option<Appearance>,
    reduced_motion: bool,
    nav_selected: &'static str,
    primary_clicks: u32,
    field_text: String,
    menu_open: bool,
    menu_action: String,
    dialog_open: bool,
    dialog_result: String,
    progress_pct: u8,
    playing: bool,
    media_seconds: u32,
    selected_node: usize,
    // Focus handles (explicit Tab order).
    seg_light: FocusHandle,
    seg_dark: FocusHandle,
    seg_system: FocusHandle,
    primary_btn: FocusHandle,
    field: FocusHandle,
    menu_btn: FocusHandle,
    dialog_btn: FocusHandle,
    prog_minus: FocusHandle,
    prog_plus: FocusHandle,
    play_btn: FocusHandle,
    seek_btn: FocusHandle,
    motion_switch: FocusHandle,
    dialog_cancel: FocusHandle,
    dialog_confirm: FocusHandle,
}

impl Gallery {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        preference: ThemePreference,
        system: Option<Appearance>,
        reduced_motion: bool,
        initial_menu_open: bool,
        initial_dialog_open: bool,
    ) -> Self {
        let gallery = Self {
            preference,
            system,
            reduced_motion,
            nav_selected: "Gallery",
            primary_clicks: 0,
            field_text: "Synthetic course".to_owned(),
            menu_open: initial_menu_open,
            menu_action: "Rename lesson".to_owned(),
            dialog_open: initial_dialog_open,
            dialog_result: "No dialog interaction yet.".to_owned(),
            progress_pct: 65,
            playing: false,
            media_seconds: 252,
            selected_node: 1,
            seg_light: tab_handle(cx, 1),
            seg_dark: tab_handle(cx, 2),
            seg_system: tab_handle(cx, 3),
            primary_btn: tab_handle(cx, 4),
            field: tab_handle(cx, 5),
            menu_btn: tab_handle(cx, 6),
            dialog_btn: tab_handle(cx, 7),
            prog_minus: tab_handle(cx, 8),
            prog_plus: tab_handle(cx, 9),
            play_btn: tab_handle(cx, 10),
            seek_btn: tab_handle(cx, 11),
            motion_switch: tab_handle(cx, 12),
            dialog_cancel: tab_handle(cx, 13),
            dialog_confirm: tab_handle(cx, 14),
        };
        window.focus(&gallery.field, cx);
        gallery
    }

    fn resolved(&self) -> ResolvedTheme {
        resolve(self.preference, self.system)
    }

    fn resolution_line(&self, r: &ResolvedTheme) -> String {
        let base = match self.preference {
            ThemePreference::Light => "Explicit Light".to_owned(),
            ThemePreference::Dark => "Explicit Dark".to_owned(),
            ThemePreference::System => match self.system {
                Some(a) => format!("System via platform probe: {}", a.label()),
                None => "System unavailable — Light fallback (documented)".to_owned(),
            },
        };
        format!(
            "{base} · resolved {} · motion: {}",
            r.tokens.appearance.label(),
            if self.reduced_motion {
                "reduced (no animation)"
            } else {
                "normal (spike has no animated transitions)"
            }
        )
    }
}

/// A 36px control with a reserved 2px focus-ring frame around it, so showing
/// focus never shifts layout.
fn ringed(inner: Stateful<Div>, focused: bool, t: &Tokens) -> Div {
    div()
        .rounded(px(12.0))
        .border_2()
        .border_color(if focused {
            hsla(t.focus)
        } else {
            transparent()
        })
        .child(inner)
}

#[allow(clippy::too_many_arguments)]
fn button(
    id: &'static str,
    label: impl Into<gpui::SharedString>,
    bg: Hsla,
    hover_bg: Hsla,
    fg: Hsla,
    border: Option<Hsla>,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(36.0))
        .px(px(14.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.0))
        .bg(bg)
        .text_color(fg)
        .text_size(px(14.0))
        .cursor_pointer()
        .hover(|style| style.bg(hover_bg))
        .when_some(border, |el, c| el.border_1().border_color(c))
        .child(label.into())
}

fn section(
    title: &'static str,
    caption: impl Into<gpui::SharedString>,
    t: &Tokens,
    content: impl IntoElement,
) -> Div {
    let caption: gpui::SharedString = caption.into();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(hsla(t.ink))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(hsla(t.secondary))
                        .child(caption),
                ),
        )
        .child(content)
}

fn mini_node(
    title: &'static str,
    state_label: &'static str,
    pct: Option<u8>,
    selected: bool,
    t: &Tokens,
) -> Div {
    let dot = hsla(if state_label == "Blocked" {
        t.danger
    } else {
        t.accent
    });
    div()
        .flex_none()
        .w(px(168.0))
        .h(px(66.0))
        .p(px(8.0))
        .rounded(px(8.0))
        .bg(hsla(t.surface))
        .border_1()
        .border_color(if selected {
            hsla(t.accent)
        } else {
            hsla(t.border)
        })
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(hsla(t.ink))
                .child(title),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().size(px(6.0)).rounded_full().bg(dot))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(if state_label == "Blocked" {
                            hsla(t.danger)
                        } else {
                            hsla(t.secondary)
                        })
                        .child(state_label),
                ),
        )
        .when_some(pct, |el, pct| {
            el.child(
                div()
                    .mt(px(2.0))
                    .h(px(4.0))
                    .w_full()
                    .rounded_full()
                    .bg(hsla(t.muted))
                    .child(
                        div()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(hsla(t.accent))
                            .w(px(150.0 * f32::from(pct) / 100.0)),
                    ),
            )
        })
}

impl Render for Gallery {
    #[allow(clippy::too_many_lines)] // single-file gallery: one place per component
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let r = self.resolved();
        let t = r.tokens;
        let (ink, surface, canvas, secondary, accent, on_accent) = (
            hsla(t.ink),
            hsla(t.surface),
            hsla(t.canvas),
            hsla(t.secondary),
            hsla(t.accent),
            hsla(t.on_accent),
        );
        let hover_fill = hsla(t.hover);
        let secondary_on_hover = hsla(t.secondary_on_hover);
        let accent_hover = hsla(t.accent_hover);
        // Focus rings are keyboard-only (GPUI focus-visible semantics);
        // the text field's caret still follows plain focus below.
        let primary_focused =
            self.primary_btn.is_focused(window) && window.last_input_was_keyboard();
        let field_focused = self.field.is_focused(window);

        // --- Sidebar (flat on canvas: no card, border or shadow) ----------
        let nav_items: Vec<Stateful<Div>> =
            ["Gallery", "Today", "Roadmaps", "Insights", "Settings"]
                .iter()
                .map(|name| {
                    let selected = *name == self.nav_selected;
                    div()
                        .id(format!("nav-{name}"))
                        .h(px(32.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .rounded(px(8.0))
                        .bg(if selected {
                            hsla(t.muted)
                        } else {
                            transparent()
                        })
                        .text_size(px(14.0))
                        .text_color(if selected { ink } else { secondary })
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(hover_fill).text_color(if selected {
                                ink
                            } else {
                                secondary_on_hover
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.nav_selected = name;
                            cx.notify();
                        }))
                        .child(*name)
                })
                .collect();

        let sidebar = div()
            .flex_none()
            .w(px(208.0))
            .h_full()
            .flex()
            .flex_col()
            .p(px(12.0))
            .gap_1()
            .bg(canvas)
            .child(
                div()
                    .px(px(8.0))
                    .pt(px(4.0))
                    .pb(px(12.0))
                    .flex()
                    .flex_col()
                    .gap_0()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(ink)
                            .child("Studia"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(secondary)
                            .child("Theme gallery spike"),
                    ),
            )
            .children(nav_items)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(secondary)
                                    .child("Reduced motion"),
                            )
                            .child(ringed(
                                div()
                                    .id("motion-switch")
                                    .track_focus(&self.motion_switch)
                                    .w(px(36.0))
                                    .h(px(22.0))
                                    .px(px(2.0))
                                    .flex()
                                    .items_center()
                                    .rounded_full()
                                    .bg(if self.reduced_motion {
                                        accent
                                    } else {
                                        hsla(t.input_border)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reduced_motion = !this.reduced_motion;
                                        cx.notify();
                                    }))
                                    .when(self.reduced_motion, |el| el.child(div().flex_1()))
                                    .child(div().size(px(16.0)).rounded_full().bg(
                                        if self.reduced_motion {
                                            on_accent
                                        } else {
                                            surface
                                        },
                                    )),
                                self.motion_switch.is_focused(window)
                                    && window.last_input_was_keyboard(),
                                &t,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(secondary)
                            .child(format!(
                                "System: {} · spike only",
                                self.system
                                    .map_or("unknown".to_owned(), |a| a.label().to_owned())
                            )),
                    ),
            );

        // --- Header: title + theme segmented control -----------------------
        let seg = |id: &'static str,
                   label: &'static str,
                   pref: ThemePreference,
                   handle: &FocusHandle,
                   this: &Gallery,
                   cx: &mut Context<Gallery>|
         -> Div {
            let selected = this.preference == pref;
            ringed(
                div()
                    .id(id)
                    .track_focus(handle)
                    .flex_1()
                    .h(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.0))
                    .bg(if selected { surface } else { transparent() })
                    .when(selected, |el| el.border_1().border_color(hsla(t.border)))
                    .text_size(px(12.0))
                    .text_color(if selected {
                        ink
                    } else {
                        hsla(t.secondary_on_muted)
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.preference = pref;
                        cx.notify();
                    }))
                    .child(label),
                handle.is_focused(window) && window.last_input_was_keyboard(),
                &t,
            )
            .flex_1()
        };

        let header = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(ink)
                            .child("Theme gallery"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .p(px(3.0))
                            .w(px(320.0))
                            .rounded(px(12.0))
                            .bg(hsla(t.muted))
                            .child(seg(
                                "seg-light",
                                "Light",
                                ThemePreference::Light,
                                &self.seg_light.clone(),
                                self,
                                cx,
                            ))
                            .child(seg(
                                "seg-dark",
                                "Dark",
                                ThemePreference::Dark,
                                &self.seg_dark.clone(),
                                self,
                                cx,
                            ))
                            .child(seg(
                                "seg-system",
                                "System",
                                ThemePreference::System,
                                &self.seg_system.clone(),
                                self,
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(secondary)
                    .child(self.resolution_line(&r)),
            );

        // --- Buttons --------------------------------------------------------
        let buttons = section(
            "Buttons",
            "36px · Tab reaches each control",
            &t,
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(ringed(
                            button(
                                "btn-primary",
                                format!("Continue · {}", self.primary_clicks),
                                accent,
                                accent_hover,
                                on_accent,
                                None,
                            )
                            .track_focus(&self.primary_btn)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.primary_clicks += 1;
                                cx.notify();
                            })),
                            primary_focused,
                            &t,
                        ))
                        .child(
                            button(
                                "btn-secondary",
                                "Secondary",
                                surface,
                                hover_fill,
                                ink,
                                Some(hsla(t.input_border)),
                            )
                            .on_click(cx.listener(|_, _, _, _| {})),
                        )
                        .child(
                            button("btn-ghost", "Ghost", transparent(), hover_fill, ink, None)
                                .on_click(cx.listener(|_, _, _, _| {})),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(ringed(
                            button(
                                "btn-danger-open",
                                "Delete lesson…",
                                hsla(t.danger),
                                hsla(t.danger_hover),
                                hsla(t.on_danger),
                                None,
                            )
                            .track_focus(&self.dialog_btn)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dialog_open = true;
                                cx.notify();
                            })),
                            self.dialog_btn.is_focused(window) && window.last_input_was_keyboard(),
                            &t,
                        ))
                        .child(
                            // Disabled: deliberately not focusable or clickable.
                            div()
                                .h(px(36.0))
                                .px(px(14.0))
                                .flex()
                                .items_center()
                                .rounded(px(10.0))
                                .bg(hsla(t.disabled_fill))
                                .text_color(hsla(t.disabled_fg))
                                .text_size(px(14.0))
                                .child("Disabled"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(secondary)
                                .child(format!(
                                    "Primary clicked {}× (synthetic).",
                                    self.primary_clicks
                                )),
                        ),
                ),
        );

        // --- Fields ---------------------------------------------------------
        let field_display = if self.field_text.is_empty() {
            "Course name".to_owned()
        } else if field_focused {
            format!("{}|", self.field_text)
        } else {
            self.field_text.clone()
        };
        let fields = section(
            "Fields",
            "click + type · Backspace edits",
            &t,
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(ink)
                                .child("Course name"),
                        )
                        .child(ringed(
                            div()
                                .id("field-title")
                                .track_focus(&self.field)
                                .h(px(36.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .rounded(px(10.0))
                                .bg(surface)
                                .border_1()
                                .border_color(hsla(t.input_border))
                                .text_size(px(14.0))
                                .cursor(CursorStyle::IBeam)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    window.focus(&this.field.clone(), cx);
                                }))
                                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                    if event.keystroke.key == "backspace" {
                                        this.field_text.pop();
                                    } else if let Some(text) = &event.keystroke.key_char
                                        && text.chars().count() == 1
                                        && !event.keystroke.modifiers.control
                                        && !event.keystroke.modifiers.alt
                                        && !event.keystroke.modifiers.platform
                                    {
                                        this.field_text.push_str(text);
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .text_color(if self.field_text.is_empty() {
                                            secondary
                                        } else {
                                            ink
                                        })
                                        .child(field_display),
                                ),
                            field_focused && window.last_input_was_keyboard(),
                            &t,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(ink)
                                .child("Workspace folder (error state)"),
                        )
                        .child(
                            div()
                                .h(px(36.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .rounded(px(10.0))
                                .bg(surface)
                                .border_1()
                                .border_color(hsla(t.danger))
                                .text_size(px(14.0))
                                .text_color(ink)
                                .child("my/courses"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(div().size(px(6.0)).rounded_full().bg(hsla(t.danger)))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(hsla(t.danger))
                                        .child("Use a folder name without “/”."),
                                ),
                        ),
                ),
        );

        // --- Menu -----------------------------------------------------------
        let menu_item = |id: String,
                         label: String,
                         fg: Hsla,
                         hover_bg: Hsla,
                         hover_fg: Hsla,
                         check: bool,
                         cx: &mut Context<Gallery>|
         -> Stateful<Div> {
            let action = label.clone();
            div()
                .id(id)
                .h(px(32.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(8.0))
                .text_size(px(14.0))
                .text_color(fg)
                .cursor_pointer()
                .hover(|s| s.bg(hover_bg).text_color(hover_fg))
                .on_click(cx.listener(move |this, _, _, cx| {
                    action.clone_into(&mut this.menu_action);
                    this.menu_open = false;
                    if action == "Delete lesson…" {
                        this.dialog_open = true;
                        "Opened from Delete lesson menu item.".clone_into(&mut this.dialog_result);
                    }
                    cx.notify();
                }))
                .child(div().w(px(14.0)).child(if check { "✓" } else { "" }))
                .child(label)
        };
        let menu = section(
            "Menu",
            format!("last action: {}", self.menu_action),
            &t,
            div()
                .relative()
                .child(
                    div().w(px(200.0)).child(ringed(
                        button(
                            "btn-menu",
                            if self.menu_open {
                                "Lesson actions ▴"
                            } else {
                                "Lesson actions ▾"
                            },
                            surface,
                            hover_fill,
                            ink,
                            Some(hsla(t.input_border)),
                        )
                        .track_focus(&self.menu_btn)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu_open = !this.menu_open;
                            cx.notify();
                        })),
                        self.menu_btn.is_focused(window) && window.last_input_was_keyboard(),
                        &t,
                    )),
                )
                .when(self.menu_open, |el| {
                    el.child(
                        deferred(
                            anchored()
                                .anchor(Anchor::TopLeft)
                                .offset(point(px(0.0), px(44.0)))
                                .snap_to_window_with_margin(px(8.0))
                                .child(
                                    div()
                                        .w(px(224.0))
                                        .p(px(4.0))
                                        .flex()
                                        .flex_col()
                                        .rounded(px(10.0))
                                        .bg(surface)
                                        .border_1()
                                        .border_color(hsla(t.border))
                                        .shadow_lg()
                                        .child(menu_item(
                                            "menu-rename".to_owned(),
                                            "Rename lesson".to_owned(),
                                            ink,
                                            hover_fill,
                                            ink,
                                            self.menu_action == "Rename lesson",
                                            cx,
                                        ))
                                        .child(menu_item(
                                            "menu-duplicate".to_owned(),
                                            "Duplicate".to_owned(),
                                            ink,
                                            hover_fill,
                                            ink,
                                            self.menu_action == "Duplicate",
                                            cx,
                                        ))
                                        .child(
                                            div()
                                                .h(px(32.0))
                                                .px(px(8.0))
                                                .flex()
                                                .items_center()
                                                .rounded(px(8.0))
                                                .text_size(px(14.0))
                                                .text_color(hsla(t.disabled_fg))
                                                .child("Share (unavailable)"),
                                        )
                                        .child(div().h(px(1.0)).my(px(4.0)).bg(hsla(t.border)))
                                        .child(menu_item(
                                            "menu-delete".to_owned(),
                                            "Delete lesson…".to_owned(),
                                            hsla(t.danger),
                                            hsla(t.danger_hover),
                                            hsla(t.on_danger),
                                            false,
                                            cx,
                                        )),
                                ),
                        )
                        .priority(1),
                    )
                }),
        );

        // --- Progress -------------------------------------------------------
        let progress = section(
            "Progress",
            "determinate · no fake motion",
            &t,
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .h(px(6.0))
                        .w_full()
                        .rounded_full()
                        .bg(hsla(t.muted))
                        .child(
                            div()
                                .h(px(6.0))
                                .rounded_full()
                                .bg(accent)
                                .w(relative(f32::from(self.progress_pct) / 100.0)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(secondary)
                                .child(format!(
                                    "{}% · {} of 40 lessons",
                                    self.progress_pct,
                                    u32::from(self.progress_pct) * 40 / 100
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_1()
                                .child(ringed(
                                    button(
                                        "btn-prog-minus",
                                        "−10%",
                                        surface,
                                        hover_fill,
                                        ink,
                                        Some(hsla(t.input_border)),
                                    )
                                    .track_focus(&self.prog_minus)
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.progress_pct =
                                                this.progress_pct.saturating_sub(10);
                                            cx.notify();
                                        },
                                    )),
                                    self.prog_minus.is_focused(window)
                                        && window.last_input_was_keyboard(),
                                    &t,
                                ))
                                .child(ringed(
                                    button(
                                        "btn-prog-plus",
                                        "+10%",
                                        surface,
                                        hover_fill,
                                        ink,
                                        Some(hsla(t.input_border)),
                                    )
                                    .track_focus(&self.prog_plus)
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.progress_pct = (this.progress_pct + 10).min(100);
                                            cx.notify();
                                        },
                                    )),
                                    self.prog_plus.is_focused(window)
                                        && window.last_input_was_keyboard(),
                                    &t,
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .h(px(6.0))
                                .w_full()
                                .rounded_full()
                                .bg(hsla(t.muted))
                                .child(
                                    div()
                                        .h(px(6.0))
                                        .w_full()
                                        .rounded_full()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h(px(6.0))
                                                .ml(px(120.0))
                                                .w(px(96.0))
                                                .rounded_full()
                                                .bg(secondary),
                                        ),
                                ),
                        )
                        .child(div().text_size(px(12.0)).text_color(secondary).child(
                            if self.reduced_motion {
                                "Indeterminate: static segment (reduced motion)."
                            } else {
                                "Indeterminate: static segment in this spike (no animation built)."
                            },
                        )),
                ),
        );

        // --- Graph surface (synthetic DAG fragment) -------------------------
        let arrow = |t: &Tokens| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_0()
                .child(div().w(px(10.0)).h(px(1.0)).bg(hsla(t.secondary)))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(hsla(t.secondary))
                        .child("›"),
                )
                .child(div().w(px(10.0)).h(px(1.0)).bg(hsla(t.secondary)))
        };
        let graph = section(
            "Graph surface",
            "synthetic nodes · state by icon+text",
            &t,
            div()
                .h(px(132.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(hsla(t.border))
                .bg(canvas)
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(mini_node(
                            "Foundations",
                            "Complete",
                            Some(100),
                            self.selected_node == 0,
                            &t,
                        ))
                        .child(arrow(&t))
                        .child(mini_node(
                            "Roadmaps",
                            "In progress",
                            Some(self.progress_pct),
                            self.selected_node == 1,
                            &t,
                        ))
                        .child(arrow(&t))
                        .child(mini_node(
                            "Exam track",
                            "Blocked",
                            None,
                            self.selected_node == 2,
                            &t,
                        )),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(secondary)
                        .child("Selection is shown by the accent border."),
                ),
        );

        // --- Media surface (synthetic frame, no video) ----------------------
        let white = hsla(theme_gallery_spike::theme::Srgb::rgb(0x00FA_FAFA));
        let white_dim = Hsla::from(gpui::Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.7,
        });
        let media = section(
            "Media surface",
            "synthetic frame · scrim controls",
            &t,
            div()
                .id("media-surface")
                .relative()
                .h(px(132.0))
                .rounded(px(10.0))
                .overflow_hidden()
                .border_1()
                .border_color(hsla(t.border))
                .bg(rgb(0x0011_1111))
                .child(
                    div()
                        .absolute()
                        .top(px(10.0))
                        .left(px(12.0))
                        .flex()
                        .flex_col()
                        .gap_0()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .text_color(white)
                                .child("Synthetic lesson video"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(white_dim)
                                .child("No media loaded in this spike"),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(0.0))
                        .left(px(0.0))
                        .right(px(0.0))
                        .h(px(40.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .gap_2()
                        .bg(hsla(t.scrim))
                        .child(ringed(
                            button(
                                "btn-play",
                                if self.playing { "Pause" } else { "Play" },
                                accent,
                                accent_hover,
                                on_accent,
                                None,
                            )
                            .track_focus(&self.play_btn)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.playing = !this.playing;
                                cx.notify();
                            })),
                            self.play_btn.is_focused(window) && window.last_input_was_keyboard(),
                            &t,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .h(px(4.0))
                                .rounded_full()
                                .bg(Hsla::from(gpui::Rgba {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: 0.45,
                                }))
                                .child(div().h(px(4.0)).rounded_full().bg(white).w(relative(
                                    self.media_seconds as f32 / MEDIA_SECONDS_TOTAL as f32,
                                ))),
                        )
                        .child(div().text_size(px(12.0)).text_color(white).child(format!(
                            "{} / {}",
                            fmt_clock(self.media_seconds),
                            fmt_clock(MEDIA_SECONDS_TOTAL)
                        )))
                        .child(ringed(
                            button(
                                "btn-seek",
                                "+10s",
                                transparent(),
                                Hsla::from(gpui::Rgba {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: 0.15,
                                }),
                                white,
                                Some(Hsla::from(gpui::Rgba {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: 0.35,
                                })),
                            )
                            .track_focus(&self.seek_btn)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.media_seconds =
                                    (this.media_seconds + 10).min(MEDIA_SECONDS_TOTAL);
                                cx.notify();
                            })),
                            self.seek_btn.is_focused(window) && window.last_input_was_keyboard(),
                            &t,
                        )),
                ),
        );

        // --- Assemble -------------------------------------------------------
        let separator = |t: &Tokens| div().h(px(1.0)).bg(hsla(t.border));
        let main = div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(16.0))
            .bg(surface)
            .child(header)
            .child(separator(&t))
            .child(
                div()
                    .flex()
                    .gap_6()
                    .child(div().flex_1().child(buttons))
                    .child(div().flex_1().child(fields)),
            )
            .child(separator(&t))
            .child(
                div()
                    .flex()
                    .gap_6()
                    .child(div().flex_1().child(menu))
                    .child(div().flex_1().child(progress)),
            )
            .child(separator(&t))
            .child(
                div()
                    .flex()
                    .gap_6()
                    .child(div().flex_1().child(graph))
                    .child(div().flex_1().child(media)),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(secondary)
                    .child(format!(
                        "Dialog: {} · Tab moves focus (rings keyboard-only); Esc closes dialog.",
                        self.dialog_result
                    )),
            );

        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .bg(canvas)
            .font_family(FONT)
            .text_size(px(14.0))
            .text_color(ink)
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| {
                window.focus_next(cx);
            }))
            .on_action(cx.listener(|_, _: &FocusPrevious, window, cx| {
                window.focus_prev(cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.dialog_open {
                    this.dialog_open = false;
                    "Cancelled with Esc (synthetic).".clone_into(&mut this.dialog_result);
                    cx.notify();
                }
            }))
            .child(sidebar)
            .child(main);

        if self.dialog_open {
            root = root.child(
                div()
                    .id("dialog-scrim")
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(hsla(t.scrim))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.dialog_open = false;
                        "Dismissed via scrim (synthetic).".clone_into(&mut this.dialog_result);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .occlude()
                            .w(px(392.0))
                            .p(px(24.0))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .rounded(px(16.0))
                            .bg(surface)
                            .border_1()
                            .border_color(hsla(t.border))
                            .shadow_lg()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .child("Delete synthetic lesson?"),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .line_height(px(20.0))
                                    .text_color(secondary)
                                    .child(
                                        "This removes the synthetic node from the graph surface. Course history is kept. (Spike: nothing is actually deleted.)",
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        ringed(
                                            button(
                                                "btn-dialog-cancel",
                                                "Cancel",
                                                surface,
                                                hover_fill,
                                                ink,
                                                Some(hsla(t.input_border)),
                                            )
                                            .track_focus(&self.dialog_cancel)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.dialog_open = false;
                                                "Cancelled (synthetic)."
                                                    .clone_into(&mut this.dialog_result);
                                                cx.notify();
                                            })),
                                            self.dialog_cancel.is_focused(window) && window.last_input_was_keyboard(),
                                            &t,
                                        ),
                                    )
                                    .child(
                                        ringed(
                                            button(
                                                "btn-dialog-confirm",
                                                "Delete lesson",
                                                hsla(t.danger),
                                                hsla(t.danger_hover),
                                                hsla(t.on_danger),
                                                None,
                                            )
                                            .track_focus(&self.dialog_confirm)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.dialog_open = false;
                                                "Deleted synthetic lesson (spike: no-op)."
                                                    .clone_into(&mut this.dialog_result);
                                                cx.notify();
                                            })),
                                            self.dialog_confirm.is_focused(window) && window.last_input_was_keyboard(),
                                            &t,
                                        ),
                                    ),
                            ),
                    ),
            );
        }

        root
    }
}

impl Focusable for Gallery {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.field.clone()
    }
}

fn main() {
    env_logger::init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut preference = ThemePreference::System;
    let mut reduced_override: Option<bool> = None;
    let mut initial_menu_open = false;
    let mut initial_dialog_open = false;
    for arg in &args {
        match arg.as_str() {
            "light" => preference = ThemePreference::Light,
            "dark" => preference = ThemePreference::Dark,
            "system" => preference = ThemePreference::System,
            "--reduced-motion" => reduced_override = Some(true),
            "--no-reduced-motion" => reduced_override = Some(false),
            // Screenshot-only initial states for evidence captures.
            "--open-menu" => initial_menu_open = true,
            "--open-dialog" => initial_dialog_open = true,
            other => eprintln!(
                "theme-gallery: ignoring unknown argument {other:?} (expected light|dark|system)"
            ),
        }
    }
    application().run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("tab", FocusNext, None),
            KeyBinding::new("shift-tab", FocusPrevious, None),
        ]);
        let system = detect_system_appearance();
        let reduced_motion = reduced_override
            .or_else(detect_reduced_motion)
            .unwrap_or(false);
        let bounds = Bounds::centered(None, size(px(1040.0), px(680.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Studia Theme Gallery (spike)".into()),
                    ..Default::default()
                }),
                app_id: Some("io.github.unyxed.studia.theme-gallery".to_owned()),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(move |cx| {
                    Gallery::new(
                        window,
                        cx,
                        preference,
                        system,
                        reduced_motion,
                        initial_menu_open,
                        initial_dialog_open,
                    )
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock_formats() {
        assert_eq!(super::fmt_clock(0), "0:00");
        assert_eq!(super::fmt_clock(252), "4:12");
        assert_eq!(super::fmt_clock(720), "12:00");
    }
}
