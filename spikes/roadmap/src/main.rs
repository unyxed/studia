//! Native GPUI 0.3 roadmap canvas + synchronized outline spike.
//!
//! Synthetic data only. Disposable interaction prototype for Phase 01; it is
//! intentionally outside the production crate and is not a general whiteboard.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, Context, FontWeight, Hsla, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, PinchEvent, Pixels, Point, Render,
    ScrollEvent, Stateful, TextAlign, TextRun, TitlebarOptions, Window, WindowBounds,
    WindowOptions, canvas, div, fill, font as gpui_font, point, prelude::*, px, quad, relative,
    rgb, size,
};
use gpui_platform::application;
use studia_roadmap_spike::{
    CourseCatalog, CourseId, CourseSummary, NodeDraft, NodeId, NodeKind, NodeState, Progress,
    RoadmapDraft, RoadmapId, RoadmapSnapshot, RoadmapWorkspace, SnapshotNode, WorldPoint,
};

const FONT: &str = "Liberation Sans";
const TOOLBAR_H: f32 = 56.0;
const FOOTER_H: f32 = 36.0;
const OUTLINE_W: f32 = 368.0;
const NODE_W: f32 = 224.0;
const NODE_H: f32 = 100.0;
const MIN_ZOOM: f32 = 0.55;
const MAX_ZOOM: f32 = 1.6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// Spike-local semantic pair for visual inspection. Final resolution and
/// contrast verification belong to the theme/component spike.
#[derive(Clone, Copy)]
struct Palette {
    canvas: Hsla,
    surface: Hsla,
    ink: Hsla,
    secondary: Hsla,
    accent: Hsla,
    danger: Hsla,
    on_accent: Hsla,
    focus: Hsla,
}

impl Palette {
    fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self {
                canvas: rgb(0x00FA_FAFA).into(),
                surface: rgb(0x00FF_FFFF).into(),
                ink: rgb(0x000A_0A0A).into(),
                secondary: rgb(0x0073_7373).into(),
                accent: rgb(0x0017_1717).into(),
                danger: rgb(0x00E7_000B).into(),
                on_accent: rgb(0x00FF_FFFF).into(),
                focus: rgb(0x001D_4ED8).into(),
            },
            ThemeMode::Dark => Self {
                canvas: rgb(0x001C_1C1C).into(),
                surface: rgb(0x0026_2626).into(),
                ink: rgb(0x00FA_FAFA).into(),
                secondary: rgb(0x00A1_A1A1).into(),
                accent: rgb(0x00E5_E5E5).into(),
                danger: rgb(0x00FF_6467).into(),
                on_accent: rgb(0x0017_1717).into(),
                focus: rgb(0x0093_C5FD).into(),
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PortKind {
    Input,
    Output,
}

#[derive(Clone)]
enum DragState {
    Node {
        node_id: NodeId,
        start_local: (f32, f32),
        start_world: WorldPoint,
        current_world: WorldPoint,
        moved: bool,
    },
    Pan {
        start_local: (f32, f32),
        start_pan: (f32, f32),
        moved: bool,
    },
    Connect {
        anchor: NodeId,
        port: PortKind,
        pointer: (f32, f32),
        target: Option<NodeId>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerKind {
    AddPredecessor,
    RemovePredecessor,
}

#[derive(Clone)]
struct Picker {
    kind: PickerKind,
    cursor: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FeedbackKind {
    Info,
    Error,
}

#[derive(Clone)]
struct Feedback {
    kind: FeedbackKind,
    text: String,
}

#[derive(Clone)]
struct CanvasViewState {
    snapshot: RoadmapSnapshot,
    selected: Option<NodeId>,
    keyboard_selection: bool,
    zoom: f32,
    pan: (f32, f32),
    drag: Option<DragState>,
    hover_node: Option<NodeId>,
    hover_port: Option<(NodeId, PortKind)>,
}

impl CanvasViewState {
    fn node_position(&self, node: &SnapshotNode) -> WorldPoint {
        match &self.drag {
            Some(DragState::Node {
                node_id,
                current_world,
                ..
            }) if *node_id == node.node.id => *current_world,
            _ => node.node.layout,
        }
    }

    fn local_of(&self, world: WorldPoint) -> (f32, f32) {
        (
            world.x * self.zoom + self.pan.0,
            world.y * self.zoom + self.pan.1,
        )
    }
}

struct RoadmapSpike {
    workspace: RoadmapWorkspace,
    roadmap_id: RoadmapId,
    snapshot: RoadmapSnapshot,
    selected: Option<NodeId>,
    keyboard_selection: bool,
    zoom: f32,
    pan: (f32, f32),
    drag: Option<DragState>,
    hover_node: Option<NodeId>,
    hover_port: Option<(NodeId, PortKind)>,
    picker: Option<Picker>,
    theme: ThemeMode,
    feedback: Option<Feedback>,
    focus_handle: gpui::FocusHandle,
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    initial_fit_done: bool,
    view_user_adjusted: bool,
    last_fit_size: Option<(f32, f32)>,
}

impl RoadmapSpike {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let workspace = RoadmapWorkspace::new(synthetic_catalog(), [synthetic_roadmap()])
            .expect("synthetic roadmap seed must be valid");
        let roadmap_id = RoadmapId::from("web-foundations");
        let snapshot = workspace
            .snapshot(&roadmap_id)
            .expect("synthetic roadmap exists");
        let selected = snapshot
            .continue_node
            .clone()
            .or_else(|| snapshot.nodes.first().map(|node| node.node.id.clone()));
        let viewport = window.viewport_size();
        let width = if viewport.width.as_f32() > OUTLINE_W + 80.0 {
            viewport.width.as_f32() - OUTLINE_W
        } else {
            896.0
        };
        let height = if viewport.height.as_f32() > TOOLBAR_H + FOOTER_H + 80.0 {
            viewport.height.as_f32() - TOOLBAR_H - FOOTER_H
        } else {
            728.0
        };
        let (zoom, pan) = fit_view(&snapshot, width, height);
        Self {
            workspace,
            roadmap_id,
            snapshot,
            selected,
            keyboard_selection: false,
            zoom,
            pan,
            drag: None,
            hover_node: None,
            hover_port: None,
            picker: None,
            theme: ThemeMode::Light,
            feedback: None,
            focus_handle,
            canvas_bounds: Rc::new(Cell::new(None)),
            // The compositor may resize the window before the first frame; refit
            // against the real canvas bounds after the first paint.
            initial_fit_done: false,
            view_user_adjusted: false,
            last_fit_size: None,
        }
    }

    fn palette(&self) -> Palette {
        Palette::for_mode(self.theme)
    }

    fn canvas_size(&self, window: &Window) -> (f32, f32) {
        if let Some(bounds) = self.canvas_bounds.get() {
            return (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        }
        let viewport = window.viewport_size();
        (
            (viewport.width.as_f32() - OUTLINE_W).max(1.0),
            (viewport.height.as_f32() - TOOLBAR_H - FOOTER_H).max(1.0),
        )
    }

    fn fit_current(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (width, height) = self.canvas_size(window);
        let (zoom, pan) = fit_view(&self.snapshot, width, height);
        self.zoom = zoom;
        self.pan = pan;
        self.view_user_adjusted = false;
        self.last_fit_size = Some((width, height));
        cx.notify();
    }

    fn zoom_by(&mut self, window: &Window, factor: f32, cx: &mut Context<Self>) {
        let (width, height) = self.canvas_size(window);
        self.zoom_at((width * 0.5, height * 0.5), self.zoom * factor);
        self.view_user_adjusted = true;
        cx.notify();
    }

    fn zoom_at(&mut self, local: (f32, f32), new_zoom: f32) {
        let new_zoom = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let world_x = (local.0 - self.pan.0) / self.zoom;
        let world_y = (local.1 - self.pan.1) / self.zoom;
        self.zoom = new_zoom;
        self.pan = (local.0 - world_x * new_zoom, local.1 - world_y * new_zoom);
    }

    fn local_of(&self, world: WorldPoint) -> (f32, f32) {
        (
            world.x * self.zoom + self.pan.0,
            world.y * self.zoom + self.pan.1,
        )
    }

    fn node_world_position(&self, node: &SnapshotNode) -> WorldPoint {
        match &self.drag {
            Some(DragState::Node {
                node_id,
                current_world,
                ..
            }) if *node_id == node.node.id => *current_world,
            _ => node.node.layout,
        }
    }

    fn hit_port(&self, local: (f32, f32)) -> Option<(NodeId, PortKind)> {
        let width = NODE_W * self.zoom;
        let height = NODE_H * self.zoom;
        let radius = (11.0 * self.zoom).max(12.0);
        for node in self.snapshot.nodes.iter().rev() {
            let (lx, ly) = self.local_of(self.node_world_position(node));
            let output = (lx + width, ly + height * 0.5);
            if distance(local, output) <= radius {
                return Some((node.node.id.clone(), PortKind::Output));
            }
            let input = (lx, ly + height * 0.5);
            if distance(local, input) <= radius {
                return Some((node.node.id.clone(), PortKind::Input));
            }
        }
        None
    }

    fn hit_node_body(&self, local: (f32, f32)) -> Option<NodeId> {
        let width = NODE_W * self.zoom;
        let height = NODE_H * self.zoom;
        for node in self.snapshot.nodes.iter().rev() {
            let (lx, ly) = self.local_of(self.node_world_position(node));
            if local.0 >= lx && local.0 <= lx + width && local.1 >= ly && local.1 <= ly + height {
                return Some(node.node.id.clone());
            }
        }
        None
    }

    fn select_node(&mut self, node_id: NodeId, keyboard: bool, cx: &mut Context<Self>) {
        self.selected = Some(node_id);
        self.keyboard_selection = keyboard;
        self.picker = None;
        self.feedback = None;
        cx.notify();
    }

    fn move_selection(&mut self, delta: i32, cx: &mut Context<Self>) {
        let order: Vec<NodeId> = self
            .snapshot
            .nodes
            .iter()
            .map(|node| node.node.id.clone())
            .collect();
        if order.is_empty() {
            return;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|id| order.iter().position(|entry| entry == id));
        let next = if delta.is_negative() {
            current.map_or(order.len() - 1, |index| index.saturating_sub(1))
        } else {
            current.map_or(0, |index| (index + 1).min(order.len() - 1))
        };
        self.selected = Some(order[next].clone());
        self.keyboard_selection = true;
        self.picker = None;
        self.feedback = None;
        cx.notify();
    }

    fn continue_action(&mut self, keyboard: bool, cx: &mut Context<Self>) {
        let Some(node_id) = self.snapshot.continue_node.clone() else {
            self.feedback = Some(Feedback {
                kind: FeedbackKind::Info,
                text: "Nothing is ready to continue yet.".to_owned(),
            });
            cx.notify();
            return;
        };
        let title = self
            .snapshot
            .node(&node_id)
            .map_or_default(|node| node.node.title.clone());
        self.selected = Some(node_id);
        self.keyboard_selection = keyboard;
        self.picker = None;
        self.feedback = Some(Feedback {
            kind: FeedbackKind::Info,
            text: format!("Continue: {title}"),
        });
        cx.notify();
    }

    fn connect_nodes(&mut self, from: &NodeId, to: &NodeId, cx: &mut Context<Self>) {
        let from_title = self
            .snapshot
            .node(from)
            .map_or_else(|| from.to_string(), |node| node.node.title.clone());
        let to_title = self
            .snapshot
            .node(to)
            .map_or_else(|| to.to_string(), |node| node.node.title.clone());
        let expected = self.snapshot.revision;
        match self.workspace.connect(&self.roadmap_id, from, to, expected) {
            Ok(snapshot) => {
                self.snapshot = snapshot;
                self.selected = Some(to.clone());
                self.keyboard_selection = false;
                self.picker = None;
                self.feedback = Some(Feedback {
                    kind: FeedbackKind::Info,
                    text: format!("Added dependency: {from_title} → {to_title}"),
                });
            }
            Err(error) => {
                self.picker = None;
                self.feedback = Some(Feedback {
                    kind: FeedbackKind::Error,
                    text: error.to_string(),
                });
            }
        }
        cx.notify();
    }

    fn disconnect_nodes(&mut self, from: &NodeId, to: &NodeId, cx: &mut Context<Self>) {
        let from_title = self
            .snapshot
            .node(from)
            .map_or_else(|| from.to_string(), |node| node.node.title.clone());
        let to_title = self
            .snapshot
            .node(to)
            .map_or_else(|| to.to_string(), |node| node.node.title.clone());
        let expected = self.snapshot.revision;
        match self
            .workspace
            .disconnect(&self.roadmap_id, from, to, expected)
        {
            Ok(snapshot) => {
                self.snapshot = snapshot;
                self.picker = None;
                self.feedback = Some(Feedback {
                    kind: FeedbackKind::Info,
                    text: format!("Removed dependency: {from_title} → {to_title}"),
                });
            }
            Err(error) => {
                self.picker = None;
                self.feedback = Some(Feedback {
                    kind: FeedbackKind::Error,
                    text: error.to_string(),
                });
            }
        }
        cx.notify();
    }

    fn commit_move(&mut self, node_id: &NodeId, position: WorldPoint, cx: &mut Context<Self>) {
        let expected = self.snapshot.revision;
        match self
            .workspace
            .move_node(&self.roadmap_id, node_id, position, expected)
        {
            Ok(snapshot) => {
                self.snapshot = snapshot;
                self.feedback = None;
            }
            Err(error) => {
                self.feedback = Some(Feedback {
                    kind: FeedbackKind::Error,
                    text: error.to_string(),
                });
            }
        }
        cx.notify();
    }

    fn picker_candidates(&self) -> Vec<NodeId> {
        let Some(selected) = self.selected.as_ref() else {
            return Vec::new();
        };
        let Some(picker) = self.picker.as_ref() else {
            return Vec::new();
        };
        let Some(selected_node) = self.snapshot.node(selected) else {
            return Vec::new();
        };
        match picker.kind {
            PickerKind::AddPredecessor => self
                .snapshot
                .nodes
                .iter()
                .filter(|node| {
                    node.node.id != *selected && !selected_node.predecessors.contains(&node.node.id)
                })
                .map(|node| node.node.id.clone())
                .collect(),
            PickerKind::RemovePredecessor => selected_node.predecessors.clone(),
        }
    }

    fn open_picker(&mut self, kind: PickerKind, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return;
        }
        self.picker = Some(Picker { kind, cursor: 0 });
        self.feedback = None;
        cx.notify();
    }

    fn apply_picker(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.clone() else {
            return;
        };
        let Some(selected) = self.selected.clone() else {
            self.picker = None;
            return;
        };
        let candidates = self.picker_candidates();
        let Some(candidate) = candidates.get(picker.cursor).cloned() else {
            self.picker = None;
            cx.notify();
            return;
        };
        self.picker = None;
        match picker.kind {
            PickerKind::AddPredecessor => self.connect_nodes(&candidate, &selected, cx),
            PickerKind::RemovePredecessor => self.disconnect_nodes(&candidate, &selected, cx),
        }
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme = self.theme.toggled();
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.control
            || event.keystroke.modifiers.alt
            || event.keystroke.modifiers.platform
        {
            return;
        }
        let key = event.keystroke.key.to_ascii_lowercase();
        if key == "escape" {
            if self.picker.is_some() {
                self.picker = None;
            } else if self.drag.is_some() {
                self.drag = None;
            } else {
                self.selected = None;
                self.keyboard_selection = false;
            }
            cx.notify();
            return;
        }
        if self.picker.is_some() {
            match key.as_str() {
                "up" => {
                    if let Some(picker) = self.picker.as_mut() {
                        picker.cursor = picker.cursor.saturating_sub(1);
                    }
                    cx.notify();
                }
                "down" => {
                    let count = self.picker_candidates().len();
                    if let Some(picker) = self.picker.as_mut()
                        && picker.cursor + 1 < count
                    {
                        picker.cursor += 1;
                    }
                    cx.notify();
                }
                "enter" => self.apply_picker(cx),
                _ => {}
            }
            return;
        }
        match key.as_str() {
            "up" => self.move_selection(-1, cx),
            "down" => self.move_selection(1, cx),
            "c" => self.continue_action(true, cx),
            "p" => self.open_picker(PickerKind::AddPredecessor, cx),
            "x" => self.open_picker(PickerKind::RemovePredecessor, cx),
            "t" => self.toggle_theme(cx),
            "0" => self.fit_current(window, cx),
            "=" | "+" | "add" => self.zoom_by(window, 1.16, cx),
            "-" | "_" | "subtract" => self.zoom_by(window, 1.0 / 1.16, cx),
            _ => {}
        }
    }

    fn on_canvas_mouse_down(&mut self, local: (f32, f32), cx: &mut Context<Self>) {
        if let Some((node_id, port)) = self.hit_port(local) {
            self.selected = Some(node_id.clone());
            self.keyboard_selection = false;
            self.picker = None;
            self.feedback = None;
            self.drag = Some(DragState::Connect {
                anchor: node_id,
                port,
                pointer: local,
                target: None,
            });
            cx.notify();
            return;
        }
        if let Some(node_id) = self.hit_node_body(local) {
            let start_world = self
                .snapshot
                .node(&node_id)
                .map_or_default(|node| node.node.layout);
            self.selected = Some(node_id.clone());
            self.keyboard_selection = false;
            self.picker = None;
            self.feedback = None;
            self.drag = Some(DragState::Node {
                node_id,
                start_local: local,
                start_world,
                current_world: start_world,
                moved: false,
            });
            cx.notify();
            return;
        }
        self.picker = None;
        self.feedback = None;
        self.drag = Some(DragState::Pan {
            start_local: local,
            start_pan: self.pan,
            moved: false,
        });
        cx.notify();
    }

    fn on_canvas_mouse_move(&mut self, local: (f32, f32), inside: bool, cx: &mut Context<Self>) {
        let mut drag = self.drag.take();
        match &mut drag {
            Some(DragState::Node {
                start_local,
                start_world,
                current_world,
                moved,
                ..
            }) => {
                let delta_x = (local.0 - start_local.0) / self.zoom;
                let delta_y = (local.1 - start_local.1) / self.zoom;
                *current_world = WorldPoint::new(start_world.x + delta_x, start_world.y + delta_y);
                if delta_x.abs() > 0.01 || delta_y.abs() > 0.01 {
                    *moved = true;
                }
                self.drag = drag;
                cx.notify();
            }
            Some(DragState::Pan {
                start_local,
                start_pan,
                moved,
            }) => {
                let delta_x = local.0 - start_local.0;
                let delta_y = local.1 - start_local.1;
                if delta_x.abs() > 2.0 || delta_y.abs() > 2.0 {
                    *moved = true;
                    self.view_user_adjusted = true;
                }
                self.pan = (start_pan.0 + delta_x, start_pan.1 + delta_y);
                self.drag = drag;
                cx.notify();
            }
            Some(DragState::Connect {
                anchor,
                pointer,
                target,
                ..
            }) => {
                *pointer = local;
                let hit = self
                    .hit_node_body(local)
                    .or_else(|| self.hit_port(local).map(|(id, _)| id));
                *target = hit.filter(|id| id != anchor);
                self.drag = drag;
                cx.notify();
            }
            None => {
                if inside {
                    let port = self.hit_port(local);
                    let node = port
                        .as_ref()
                        .map(|(id, _)| id.clone())
                        .or_else(|| self.hit_node_body(local));
                    if port != self.hover_port || node != self.hover_node {
                        self.hover_port = port;
                        self.hover_node = node;
                        cx.notify();
                    }
                } else if self.hover_node.is_some() || self.hover_port.is_some() {
                    self.hover_node = None;
                    self.hover_port = None;
                    cx.notify();
                }
            }
        }
    }

    fn on_canvas_mouse_up(&mut self, local: (f32, f32), cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        match drag {
            DragState::Node {
                node_id,
                start_world,
                current_world,
                moved,
                ..
            } => {
                if moved
                    && ((current_world.x - start_world.x).abs() > 0.05
                        || (current_world.y - start_world.y).abs() > 0.05)
                {
                    self.commit_move(&node_id, current_world, cx);
                }
            }
            DragState::Pan { moved, .. } => {
                if !moved {
                    self.selected = None;
                    self.keyboard_selection = false;
                }
            }
            DragState::Connect {
                anchor,
                port,
                target,
                ..
            } => {
                let target = target
                    .or_else(|| self.hit_node_body(local))
                    .filter(|id| *id != anchor);
                if let Some(target) = target {
                    let (from, to) = match port {
                        PortKind::Output => (anchor, target),
                        PortKind::Input => (target, anchor),
                    };
                    self.connect_nodes(&from, &to, cx);
                }
            }
        }
        cx.notify();
    }

    fn on_canvas_scroll(
        &mut self,
        local: (f32, f32),
        delta_x: f32,
        delta_y: f32,
        zoom_modifier: bool,
        cx: &mut Context<Self>,
    ) {
        if zoom_modifier {
            let factor = (delta_y * 0.0025).exp();
            self.zoom_at(local, self.zoom * factor);
        } else {
            self.pan = (self.pan.0 + delta_x, self.pan.1 + delta_y);
        }
        self.view_user_adjusted = true;
        cx.notify();
    }

    fn on_canvas_pinch(&mut self, local: (f32, f32), delta: f32, cx: &mut Context<Self>) {
        let factor = (1.0 + delta).clamp(0.5, 2.0);
        self.zoom_at(local, self.zoom * factor);
        self.view_user_adjusted = true;
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let continue_label = match self
            .snapshot
            .continue_node
            .as_ref()
            .and_then(|id| self.snapshot.node(id))
        {
            Some(node) => format!("Continue · {}", node.node.title),
            None => "Continue · none ready".to_owned(),
        };
        let continue_enabled = self.snapshot.continue_node.is_some();
        let primary = div()
            .id("continue-button")
            .h(px(32.))
            .px_3()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .bg(if continue_enabled {
                p.accent
            } else {
                p.ink.opacity(0.12)
            })
            .text_color(if continue_enabled {
                p.on_accent
            } else {
                p.secondary
            })
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .cursor(if continue_enabled {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::OperationNotAllowed
            })
            .when(continue_enabled, |element| {
                element
                    .hover(|style| style.bg(p.accent.opacity(0.88)))
                    .active(|style| style.bg(p.accent.opacity(0.78)))
                    .on_click(cx.listener(|this, _, _, cx| this.continue_action(false, cx)))
            })
            .child(continue_label);

        let zoom_cluster = div()
            .h(px(28.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .border_1()
            .border_color(p.ink.opacity(0.14))
            .bg(p.surface)
            .child(
                div()
                    .id("zoom-out")
                    .h_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_l(px(7.))
                    .text_size(px(14.))
                    .text_color(p.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(p.ink.opacity(0.07)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.zoom_by(window, 1.0 / 1.16, cx);
                    }))
                    .child("−"),
            )
            .child(
                div()
                    .w(px(46.))
                    .flex()
                    .justify_center()
                    .text_size(px(11.5))
                    .text_color(p.secondary)
                    .child(format!("{:.0}%", self.zoom * 100.0)),
            )
            .child(
                div()
                    .id("zoom-in")
                    .h_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(p.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(p.ink.opacity(0.07)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.zoom_by(window, 1.16, cx);
                    }))
                    .child("+"),
            )
            .child(div().w(px(1.)).h(px(16.)).bg(p.ink.opacity(0.12)))
            .child(
                div()
                    .id("fit-button")
                    .h_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_r(px(7.))
                    .text_size(px(12.))
                    .text_color(p.ink)
                    .cursor_pointer()
                    .hover(|style| style.bg(p.ink.opacity(0.07)))
                    .on_click(cx.listener(|this, _, window, cx| this.fit_current(window, cx)))
                    .child("Fit"),
            );

        let theme_button = Self::toolbar_button(
            "theme-button",
            format!("Theme: {}", self.theme.label()),
            p,
            cx,
            RoadmapSpike::toggle_theme,
        );

        div()
            .h(px(TOOLBAR_H))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .bg(p.canvas)
            .border_b_1()
            .border_color(p.ink.opacity(0.08))
            .child(
                div()
                    .w(px(OUTLINE_W - 32.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child("Roadmap"),
                    )
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.ink.opacity(0.16))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.secondary)
                            .child("Synthetic Phase 01 spike"),
                    ),
            )
            .child(primary)
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.secondary)
                    .child(format!("rev {}", self.snapshot.revision)),
            )
            .child(zoom_cluster)
            .child(theme_button)
            .into_any_element()
    }

    fn toolbar_button(
        id: &'static str,
        label: impl Into<String>,
        p: Palette,
        cx: &mut Context<Self>,
        handler: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<gpui::Div> {
        let label: String = label.into();
        div()
            .id(id)
            .h(px(28.))
            .px_3()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(p.ink.opacity(0.14))
            .bg(p.surface)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .cursor_pointer()
            .hover(|style| style.bg(p.ink.opacity(0.07)))
            .on_click(cx.listener(move |this, _, _, cx| handler(this, cx)))
            .child(label)
    }

    fn render_outline(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let progress = &self.snapshot.progress;
        let progress_label = aggregate_progress_label(progress);
        let progress_fraction = progress.fraction();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, node) in self.snapshot.nodes.iter().enumerate() {
            let selected = self.selected.as_ref() == Some(&node.node.id);
            let node_id = node.node.id.clone();
            let title = node.node.title.clone();
            let kind_label = kind_tag(&node.node.kind);
            let status = node_status_label(node);
            let status_color = node_status_color(node, &p);
            let missing = matches!(node.state, NodeState::Missing);
            let bar_color = if missing { p.danger } else { p.accent };
            let bar_fraction = if missing {
                0.0
            } else {
                node.progress.fraction()
            };

            let mut deps: Vec<AnyElement> = Vec::new();
            if node.predecessors.is_empty() {
                deps.push(
                    div()
                        .text_size(px(11.))
                        .text_color(p.secondary)
                        .child("No prerequisites")
                        .into_any_element(),
                );
            } else {
                deps.push(
                    div()
                        .text_size(px(11.))
                        .text_color(p.secondary)
                        .child("After")
                        .into_any_element(),
                );
                for (pred_index, pred_id) in node.predecessors.iter().enumerate() {
                    let pred_title = self
                        .snapshot
                        .node(pred_id)
                        .map_or_else(|| pred_id.to_string(), |entry| entry.node.title.clone());
                    let from = pred_id.clone();
                    let to = node_id.clone();
                    deps.push(
                        div()
                            .id(format!("pred-chip-{index}-{pred_index}"))
                            .h(px(22.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.ink.opacity(0.14))
                            .bg(p.surface)
                            .text_size(px(11.))
                            .text_color(p.ink)
                            .cursor_pointer()
                            .hover(|style| style.bg(p.danger.opacity(0.10)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.disconnect_nodes(&from, &to, cx);
                            }))
                            .child(format!("{pred_title} ×"))
                            .into_any_element(),
                    );
                }
            }
            if selected {
                deps.push(
                    div()
                        .id(("add-pred", index))
                        .h(px(22.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(p.ink.opacity(0.30))
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .cursor_pointer()
                        .hover(|style| style.bg(p.ink.opacity(0.07)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_picker(PickerKind::AddPredecessor, cx);
                        }))
                        .child("+ Predecessor")
                        .into_any_element(),
                );
            }

            let row = div()
                .id(("outline-row", index))
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .px_4()
                .py_2()
                .border_l_2()
                .border_color(if selected {
                    if self.keyboard_selection {
                        p.focus
                    } else {
                        p.accent
                    }
                } else {
                    p.ink.opacity(0.0)
                })
                .bg(if selected {
                    p.ink.opacity(0.055)
                } else {
                    p.ink.opacity(0.0)
                })
                .hover(|style| style.bg(p.ink.opacity(0.035)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_node(node_id.clone(), false, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(if missing {
                                    p.danger.opacity(0.6)
                                } else {
                                    p.ink.opacity(0.18)
                                })
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if missing { p.danger } else { p.secondary })
                                .child(kind_label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(if selected {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(p.ink)
                                .child(title),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .font_weight(if node.available {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(status_color)
                                .child(status),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .h(px(4.))
                                .flex_1()
                                .rounded(px(2.))
                                .bg(if missing {
                                    p.danger.opacity(0.25)
                                } else {
                                    p.ink.opacity(0.10)
                                })
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(bar_fraction))
                                        .rounded(px(2.))
                                        .bg(bar_color),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(if missing || !node.progress.resolved {
                                    p.danger
                                } else {
                                    p.secondary
                                })
                                .child(outline_progress_label(node)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .children(deps),
                );
            rows.push(row.into_any_element());

            if selected && self.picker.is_some() {
                rows.push(self.render_picker(index, cx));
            }
        }

        let list = div()
            .id("outline-list")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .children(rows);

        div()
            .w(px(OUTLINE_W))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .border_r_1()
            .border_color(p.ink.opacity(0.08))
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .pt_4()
                    .pb_3()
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
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .child("Outline"),
                            )
                            .child(div().text_size(px(11.)).text_color(p.secondary).child(
                                format!(
                                    "{} nodes · {} links",
                                    self.snapshot.nodes.len(),
                                    self.snapshot.edges.len()
                                ),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.ink)
                            .child(self.snapshot.title.clone()),
                    )
                    .child(
                        div()
                            .mt_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .h(px(6.))
                                    .flex_1()
                                    .rounded(px(3.))
                                    .bg(p.ink.opacity(0.10))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(progress_fraction))
                                            .rounded(px(3.))
                                            .bg(if progress.resolved {
                                                p.accent
                                            } else {
                                                p.ink.opacity(0.55)
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if progress.resolved { p.ink } else { p.danger })
                                    .child(progress_label),
                            ),
                    ),
            )
            .child(list)
            .into_any_element()
    }

    fn render_picker(&self, row_index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let picker = self.picker.clone().unwrap_or(Picker {
            kind: PickerKind::AddPredecessor,
            cursor: 0,
        });
        let selected_title = self
            .selected
            .as_ref()
            .and_then(|id| self.snapshot.node(id))
            .map_or_default(|node| node.node.title.clone());
        let candidates = self.picker_candidates();
        let heading = match picker.kind {
            PickerKind::AddPredecessor => format!("Add predecessor · {selected_title}"),
            PickerKind::RemovePredecessor => format!("Remove predecessor · {selected_title}"),
        };
        let mut items: Vec<AnyElement> = Vec::new();
        if candidates.is_empty() {
            let empty_text = match picker.kind {
                PickerKind::AddPredecessor => "No other nodes available.",
                PickerKind::RemovePredecessor => "No prerequisites to remove.",
            };
            items.push(
                div()
                    .text_size(px(12.))
                    .text_color(p.secondary)
                    .child(empty_text)
                    .into_any_element(),
            );
        }
        for (item_index, candidate_id) in candidates.iter().enumerate() {
            let Some(candidate) = self.snapshot.node(candidate_id) else {
                continue;
            };
            let cursor_here = picker.cursor == item_index;
            let title = candidate.node.title.clone();
            let kind = kind_tag(&candidate.node.kind);
            let status = node_status_label(candidate);
            let status_color = node_status_color(candidate, &p);
            let index_for_click = item_index;
            items.push(
                div()
                    .id(format!("picker-item-{row_index}-{item_index}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .border_l_2()
                    .border_color(if cursor_here {
                        p.accent
                    } else {
                        p.ink.opacity(0.0)
                    })
                    .bg(if cursor_here {
                        p.ink.opacity(0.07)
                    } else {
                        p.ink.opacity(0.0)
                    })
                    .hover(|style| style.bg(p.ink.opacity(0.06)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(picker) = this.picker.as_mut() {
                            picker.cursor = index_for_click;
                        }
                        this.apply_picker(cx);
                    }))
                    .child(
                        div()
                            .text_size(px(9.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.secondary)
                            .child(kind),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(p.ink)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(10.5))
                            .text_color(status_color)
                            .child(status),
                    )
                    .into_any_element(),
            );
        }

        div()
            .id(("picker-panel", row_index))
            .mx_4()
            .mb_3()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(10.))
            .border_1()
            .border_color(p.ink.opacity(0.18))
            .bg(p.surface)
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child(heading),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(p.secondary)
                    .child("↑↓ choose · Enter apply · Esc cancel"),
            )
            .children(items)
            .into_any_element()
    }

    fn render_canvas(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let state = CanvasViewState {
            snapshot: self.snapshot.clone(),
            selected: self.selected.clone(),
            keyboard_selection: self.keyboard_selection,
            zoom: self.zoom,
            pan: self.pan,
            drag: self.drag.clone(),
            hover_node: self.hover_node.clone(),
            hover_port: self.hover_port.clone(),
        };
        let bounds_cell = Rc::clone(&self.canvas_bounds);
        let entity = cx.entity();
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .relative()
            .overflow_hidden()
            .bg(p.canvas)
            .child(
                canvas(
                    move |_, _, _| {},
                    move |bounds, (), window, cx| {
                        bounds_cell.set(Some(bounds));
                        paint_canvas(bounds, &state, &p, window, cx);
                        let events_entity = entity.clone();
                        register_canvas_events(window, bounds, events_entity);
                        let fit_entity = entity;
                        cx.defer(move |cx| {
                            fit_entity.update(cx, |this, cx| {
                                let Some(measured) = this.canvas_bounds.get() else {
                                    return;
                                };
                                let size =
                                    (measured.size.width.as_f32(), measured.size.height.as_f32());
                                let should_fit = !this.initial_fit_done
                                    || (!this.view_user_adjusted
                                        && this.last_fit_size != Some(size));
                                if !should_fit {
                                    return;
                                }
                                let (zoom, pan) = fit_view(&this.snapshot, size.0, size.1);
                                this.zoom = zoom;
                                this.pan = pan;
                                this.initial_fit_done = true;
                                this.last_fit_size = Some(size);
                                cx.notify();
                            });
                        });
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }

    fn render_footer(&self) -> AnyElement {
        let p = self.palette();
        let (message, message_color, message_weight) = match &self.feedback {
            Some(feedback) => (
                feedback.text.clone(),
                match feedback.kind {
                    FeedbackKind::Info => p.ink,
                    FeedbackKind::Error => p.danger,
                },
                FontWeight::MEDIUM,
            ),
            None => (
                "Drag a port to connect · Drag empty canvas to pan · Ctrl+wheel zoom · Outline links edit the same graph".to_owned(),
                p.secondary,
                FontWeight::NORMAL,
            ),
        };
        div()
            .h(px(FOOTER_H))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .px_4()
            .bg(p.canvas)
            .border_t_1()
            .border_color(p.ink.opacity(0.08))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_size(px(11.5))
                    .font_weight(message_weight)
                    .text_color(message_color)
                    .child(message),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(p.secondary)
                    .child("↑↓ select · P add link · X remove link · C continue · 0 fit · T theme"),
            )
            .into_any_element()
    }
}

impl Render for RoadmapSpike {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        div()
            .id("roadmap-spike-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .font_family(FONT)
            .text_color(p.ink)
            .child(self.render_toolbar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .flex()
                    .child(self.render_outline(cx))
                    .child(self.render_canvas(cx)),
            )
            .child(self.render_footer())
    }
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn fit_view(snapshot: &RoadmapSnapshot, width: f32, height: f32) -> (f32, (f32, f32)) {
    if snapshot.nodes.is_empty() {
        return (1.0, (0.0, 0.0));
    }
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for node in &snapshot.nodes {
        let position = node.node.layout;
        min_x = min_x.min(position.x);
        min_y = min_y.min(position.y);
        max_x = max_x.max(position.x + NODE_W);
        max_y = max_y.max(position.y + NODE_H);
    }
    let graph_width = (max_x - min_x).max(1.0);
    let graph_height = (max_y - min_y).max(1.0);
    let padding = 36.0;
    let zoom = (((width - padding * 2.0).max(1.0) / graph_width)
        .min((height - padding * 2.0).max(1.0) / graph_height))
    .clamp(MIN_ZOOM, MAX_ZOOM);
    let pan_x = (width - graph_width * zoom) * 0.5 - min_x * zoom;
    let pan_y = (height - graph_height * zoom) * 0.5 - min_y * zoom;
    (zoom, (pan_x, pan_y))
}

fn kind_tag(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Stage => "STAGE",
        NodeKind::Course { .. } => "COURSE",
        NodeKind::Milestone { .. } => "MILESTONE",
    }
}

fn node_status_label(node: &SnapshotNode) -> &'static str {
    if matches!(node.state, NodeState::Missing) {
        "Unresolved"
    } else if node.progress.complete {
        "Complete"
    } else if node.available {
        "Continue"
    } else if node.is_blocked() {
        "Blocked"
    } else if matches!(node.node.kind, NodeKind::Stage) {
        "Stage"
    } else {
        "Unavailable"
    }
}

fn node_status_color(node: &SnapshotNode, p: &Palette) -> Hsla {
    if matches!(node.state, NodeState::Missing) {
        p.danger
    } else if node.available {
        p.ink
    } else {
        p.secondary
    }
}

fn outline_progress_label(node: &SnapshotNode) -> String {
    let missing_content = matches!(node.state, NodeState::Missing);
    if missing_content {
        return "Missing content".to_owned();
    }
    let progress = &node.progress;
    if progress.unresolved_refs > 0 {
        format!(
            "{} / {} · {} unresolved",
            progress.completed_units, progress.total_units, progress.unresolved_refs
        )
    } else {
        format!(
            "{} / {} units",
            progress.completed_units, progress.total_units
        )
    }
}

fn aggregate_progress_label(progress: &Progress) -> String {
    if progress.unresolved_refs > 0 {
        format!(
            "{} / {} · {} unresolved",
            progress.completed_units, progress.total_units, progress.unresolved_refs
        )
    } else {
        format!(
            "{:.0}% · {} / {} units",
            progress.fraction() * 100.0,
            progress.completed_units,
            progress.total_units
        )
    }
}

fn canvas_progress_label(node: &SnapshotNode) -> String {
    let missing_content = matches!(node.state, NodeState::Missing);
    if missing_content {
        return "Missing content".to_owned();
    }
    let progress = &node.progress;
    if progress.unresolved_refs > 0 {
        format!(
            "{} / {} · {} unresolved",
            progress.completed_units, progress.total_units, progress.unresolved_refs
        )
    } else {
        format!(
            "{} / {} units",
            progress.completed_units, progress.total_units
        )
    }
}

fn measure_text(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let mut font = gpui_font(FONT);
    font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None);
    line.width().as_f32()
}

fn truncate_text(
    window: &Window,
    text: &str,
    size: f32,
    weight: FontWeight,
    max_width: f32,
) -> String {
    if max_width <= 0.0 || text.is_empty() {
        return String::new();
    }
    if measure_text(window, text, size, weight) <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if measure_text(window, &candidate, size, weight) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut truncated: String = chars[..low].iter().collect();
    truncated.push('…');
    truncated
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    window: &mut Window,
    cx: &mut App,
    origin: Point<Pixels>,
    text: &str,
    x: f32,
    y: f32,
    size: f32,
    color: Hsla,
    weight: FontWeight,
    max_width: f32,
    align_right: bool,
) -> f32 {
    let fitted = truncate_text(window, text, size, weight, max_width);
    if fitted.is_empty() {
        return 0.0;
    }
    let mut font = gpui_font(FONT);
    font.weight = weight;
    let run = TextRun {
        len: fitted.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(fitted.into(), px(size), &[run], None);
    let width = line.width().as_f32();
    let origin_x = if align_right {
        x + (max_width - width).max(0.0)
    } else {
        x
    };
    let line_height = px(size * 1.3);
    let paint_origin = origin_point(origin, origin_x, y);
    let _ = line.paint(paint_origin, line_height, TextAlign::Left, None, window, cx);
    width
}

fn origin_point(origin: Point<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    point(origin.x + px(x), origin.y + px(y))
}

fn paint_curve(
    window: &mut Window,
    origin: Point<Pixels>,
    start: (f32, f32),
    end: (f32, f32),
    color: Hsla,
    width: f32,
    dashed: bool,
) {
    let handle = ((end.0 - start.0).abs() * 0.5).max(44.0);
    let ctrl_a = (start.0 + handle, start.1);
    let ctrl_b = (end.0 - handle, end.1);
    let mut builder = PathBuilder::stroke(px(width));
    if dashed {
        builder = builder.dash_array(&[px(6.), px(4.)]);
    }
    builder.move_to(origin_point(origin, start.0, start.1));
    builder.cubic_bezier_to(
        origin_point(origin, end.0, end.1),
        origin_point(origin, ctrl_a.0, ctrl_a.1),
        origin_point(origin, ctrl_b.0, ctrl_b.1),
    );
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_arrow(window: &mut Window, origin: Point<Pixels>, end: (f32, f32), color: Hsla) {
    let mut builder = PathBuilder::fill();
    builder.move_to(origin_point(origin, end.0, end.1));
    builder.line_to(origin_point(origin, end.0 - 9.0, end.1 - 4.2));
    builder.line_to(origin_point(origin, end.0 - 9.0, end.1 + 4.2));
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_icon(
    window: &mut Window,
    origin: Point<Pixels>,
    kind: &NodeKind,
    cx: f32,
    cy: f32,
    icon_size: f32,
    color: Hsla,
) {
    let half = icon_size * 0.5;
    match kind {
        NodeKind::Course { .. } => {
            let bounds = Bounds::new(
                origin_point(origin, cx - half, cy - half),
                size(px(icon_size), px(icon_size)),
            );
            window.paint_quad(quad(
                bounds,
                px(1.5),
                color,
                px(0.),
                gpui::transparent_black(),
                BorderStyle::default(),
            ));
        }
        NodeKind::Stage => {
            let mut builder = PathBuilder::stroke(px(1.4));
            builder.move_to(origin_point(origin, cx, cy - half));
            builder.line_to(origin_point(origin, cx + half, cy));
            builder.line_to(origin_point(origin, cx, cy + half));
            builder.line_to(origin_point(origin, cx - half, cy));
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        NodeKind::Milestone { .. } => {
            let mut builder = PathBuilder::fill();
            builder.move_to(origin_point(origin, cx, cy - half));
            builder.line_to(origin_point(origin, cx + half, cy));
            builder.line_to(origin_point(origin, cx, cy + half));
            builder.line_to(origin_point(origin, cx - half, cy));
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
    }
}

fn paint_node(
    window: &mut Window,
    cx: &mut App,
    origin: Point<Pixels>,
    state: &CanvasViewState,
    palette: &Palette,
    node: &SnapshotNode,
) {
    let width = NODE_W * state.zoom;
    let height = NODE_H * state.zoom;
    let (lx, ly) = state.local_of(state.node_position(node));
    let selected = state.selected.as_ref() == Some(&node.node.id);
    let dragging = matches!(
        &state.drag,
        Some(DragState::Node { node_id, .. }) if *node_id == node.node.id
    );
    let hovered_node = state.hover_node.as_ref() == Some(&node.node.id);
    let hovered_port = state
        .hover_port
        .as_ref()
        .is_some_and(|(id, _)| *id == node.node.id);
    let connect_target = matches!(
        &state.drag,
        Some(DragState::Connect { target: Some(target), .. }) if *target == node.node.id
    );
    let missing = matches!(node.state, NodeState::Missing);
    let radius = (10.0 * state.zoom).clamp(6.0, 12.0);

    if dragging {
        let shadow = Bounds::new(
            origin_point(origin, lx, ly + 4.0),
            size(px(width), px(height)),
        );
        window.paint_quad(quad(
            shadow,
            px(radius),
            palette.ink.opacity(0.10),
            px(0.),
            gpui::transparent_black(),
            BorderStyle::default(),
        ));
    }
    if selected && state.keyboard_selection {
        let ring = Bounds::new(
            origin_point(origin, lx - 4.0, ly - 4.0),
            size(px(width + 8.0), px(height + 8.0)),
        );
        window.paint_quad(quad(
            ring,
            px(radius + 3.0),
            gpui::transparent_black(),
            px(1.5),
            palette.focus,
            BorderStyle::default(),
        ));
    }
    let border_color = if missing {
        palette.danger
    } else if selected || connect_target {
        palette.accent
    } else if hovered_node || hovered_port {
        palette.ink.opacity(0.38)
    } else {
        palette.ink.opacity(0.16)
    };
    let border_width = if missing {
        1.5
    } else if selected || connect_target {
        2.0
    } else {
        1.0
    };
    let card = Bounds::new(origin_point(origin, lx, ly), size(px(width), px(height)));
    window.paint_quad(quad(
        card,
        px(radius),
        palette.surface,
        px(border_width),
        border_color,
        BorderStyle::default(),
    ));

    let padding = 14.0 * state.zoom;
    let content_x = lx + padding;
    let content_width = width - padding * 2.0;
    let kind_size = (10.0 * state.zoom).clamp(8.0, 10.5);
    let title_size = (14.0 * state.zoom).clamp(10.5, 14.5);
    let foot_size = (10.0 * state.zoom).clamp(8.0, 10.5);

    let top_y = ly + 10.0 * state.zoom;
    let icon_size = (7.0 * state.zoom).clamp(5.0, 8.0);
    let icon_x = content_x + icon_size * 0.5;
    let icon_y = top_y + kind_size * 0.65;
    let icon_color = if missing {
        palette.danger
    } else if selected {
        palette.accent
    } else {
        palette.secondary
    };
    paint_icon(
        window,
        origin,
        &node.node.kind,
        icon_x,
        icon_y,
        icon_size,
        icon_color,
    );
    let kind_color = if missing {
        palette.danger
    } else {
        palette.secondary
    };
    let kind_label = if missing {
        "MISSING CONTENT"
    } else {
        kind_tag(&node.node.kind)
    };
    draw_text(
        window,
        cx,
        origin,
        kind_label,
        content_x + icon_size + 6.0 * state.zoom,
        top_y,
        kind_size,
        kind_color,
        FontWeight::SEMIBOLD,
        content_width - icon_size - 6.0 * state.zoom,
        false,
    );

    let title_y = ly + 26.0 * state.zoom;
    draw_text(
        window,
        cx,
        origin,
        &node.node.title,
        content_x,
        title_y,
        title_size,
        palette.ink,
        if selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        },
        content_width,
        false,
    );

    let bar_y = ly + 58.0 * state.zoom;
    let bar_height = (4.0 * state.zoom).clamp(3.0, 4.5);
    let track = Bounds::new(
        origin_point(origin, content_x, bar_y),
        size(px(content_width), px(bar_height)),
    );
    window.paint_quad(quad(
        track,
        px(bar_height * 0.5),
        if missing {
            palette.danger.opacity(0.25)
        } else {
            palette.ink.opacity(0.10)
        },
        px(0.),
        gpui::transparent_black(),
        BorderStyle::default(),
    ));
    let fraction = if missing {
        0.0
    } else {
        node.progress.fraction()
    };
    if fraction > 0.0 {
        let fill_bar = Bounds::new(
            track.origin,
            size(px(content_width * fraction), px(bar_height)),
        );
        window.paint_quad(quad(
            fill_bar,
            px(bar_height * 0.5),
            if missing {
                palette.danger
            } else {
                palette.accent
            },
            px(0.),
            gpui::transparent_black(),
            BorderStyle::default(),
        ));
    }

    let foot_y = ly + 69.0 * state.zoom;
    let progress_label = canvas_progress_label(node);
    let progress_color = if missing || !node.progress.resolved {
        palette.danger
    } else if node.available {
        palette.ink
    } else {
        palette.secondary
    };
    draw_text(
        window,
        cx,
        origin,
        &progress_label,
        content_x,
        foot_y,
        foot_size,
        progress_color,
        if node.available {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        },
        content_width * 0.62,
        false,
    );
    draw_text(
        window,
        cx,
        origin,
        node_status_label(node),
        content_x,
        foot_y,
        foot_size,
        node_status_color(node, palette),
        FontWeight::MEDIUM,
        content_width,
        true,
    );

    let port_radius = (5.5 * state.zoom).clamp(4.0, 6.5);
    for (kind, center_x, center_y) in [
        (PortKind::Input, lx, ly + height * 0.5),
        (PortKind::Output, lx + width, ly + height * 0.5),
    ] {
        let hovered = state
            .hover_port
            .as_ref()
            .is_some_and(|(id, port)| *id == node.node.id && *port == kind);
        let port_bounds = Bounds::new(
            origin_point(origin, center_x - port_radius, center_y - port_radius),
            size(px(port_radius * 2.0), px(port_radius * 2.0)),
        );
        window.paint_quad(quad(
            port_bounds,
            px(port_radius),
            if hovered {
                palette.accent
            } else {
                palette.surface
            },
            px(1.5),
            if hovered || selected {
                palette.accent
            } else {
                palette.secondary.opacity(0.75)
            },
            BorderStyle::default(),
        ));
    }
}

fn paint_canvas(
    bounds: Bounds<Pixels>,
    state: &CanvasViewState,
    palette: &Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = bounds.origin;
    let width = bounds.size.width.as_f32();
    let height = bounds.size.height.as_f32();
    window.paint_quad(fill(bounds, palette.canvas));

    // World-aligned dot matrix so pan and zoom are visible.
    let step = 32.0 * state.zoom;
    if step >= 10.0 {
        let start_x = state.pan.0.rem_euclid(step);
        let start_y = state.pan.1.rem_euclid(step);
        let mut x = start_x;
        while x < width {
            let mut y = start_y;
            while y < height {
                let dot = Bounds::new(origin_point(origin, x, y), size(px(2.0), px(2.0)));
                window.paint_quad(fill(dot, palette.ink.opacity(0.10)));
                y += step;
            }
            x += step;
        }
    }

    let node_width = NODE_W * state.zoom;
    let node_height = NODE_H * state.zoom;
    for edge in &state.snapshot.edges {
        let Some(from) = state.snapshot.node(&edge.from_node_id) else {
            continue;
        };
        let Some(to) = state.snapshot.node(&edge.to_node_id) else {
            continue;
        };
        let (fx, fy) = state.local_of(state.node_position(from));
        let (tx, ty) = state.local_of(state.node_position(to));
        let start = (fx + node_width, fy + node_height * 0.5);
        let end = (tx, ty + node_height * 0.5);
        let active = state
            .selected
            .as_ref()
            .is_some_and(|id| *id == edge.from_node_id || *id == edge.to_node_id);
        let color = if active {
            palette.accent
        } else {
            palette.secondary.opacity(0.62)
        };
        let line_width = if active { 2.0 } else { 1.5 };
        paint_curve(window, origin, start, end, color, line_width, false);
        paint_arrow(window, origin, end, color);
    }

    if let Some(DragState::Connect {
        anchor,
        port,
        pointer,
        target,
    }) = &state.drag
        && let Some(anchor_node) = state.snapshot.node(anchor)
    {
        let (ax, ay) = state.local_of(state.node_position(anchor_node));
        let anchor_point = match port {
            PortKind::Output => (ax + node_width, ay + node_height * 0.5),
            PortKind::Input => (ax, ay + node_height * 0.5),
        };
        let target_node = target
            .as_ref()
            .and_then(|id| state.snapshot.node(id))
            .map(|node| {
                let (tx, ty) = state.local_of(state.node_position(node));
                match port {
                    PortKind::Output => (tx, ty + node_height * 0.5),
                    PortKind::Input => (tx + node_width, ty + node_height * 0.5),
                }
            });
        let (start, end) = match port {
            PortKind::Output => (anchor_point, target_node.unwrap_or(*pointer)),
            PortKind::Input => (target_node.unwrap_or(*pointer), anchor_point),
        };
        paint_curve(window, origin, start, end, palette.accent, 2.0, true);
        paint_arrow(window, origin, end, palette.accent);
    }

    let mut ordered: Vec<&SnapshotNode> = state.snapshot.nodes.iter().collect();
    ordered.sort_by_key(|node| state.selected.as_ref() != Some(&node.node.id));
    for node in ordered {
        paint_node(window, cx, origin, state, palette, node);
    }
}

fn register_canvas_events(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    entity: gpui::Entity<RoadmapSpike>,
) {
    let down_entity = entity.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, _phase, _window, cx| {
        if event.button != MouseButton::Left || !bounds.contains(&event.position) {
            return;
        }
        let local = (
            (event.position.x - bounds.origin.x).as_f32(),
            (event.position.y - bounds.origin.y).as_f32(),
        );
        down_entity.update(cx, |this, cx| this.on_canvas_mouse_down(local, cx));
    });

    let move_entity = entity.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, _phase, _window, cx| {
        let inside = bounds.contains(&event.position);
        let local = (
            (event.position.x - bounds.origin.x).as_f32(),
            (event.position.y - bounds.origin.y).as_f32(),
        );
        move_entity.update(cx, |this, cx| this.on_canvas_mouse_move(local, inside, cx));
    });

    let up_entity = entity.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, _phase, _window, cx| {
        if event.button != MouseButton::Left {
            return;
        }
        let local = (
            (event.position.x - bounds.origin.x).as_f32(),
            (event.position.y - bounds.origin.y).as_f32(),
        );
        up_entity.update(cx, |this, cx| this.on_canvas_mouse_up(local, cx));
    });

    let scroll_entity = entity.clone();
    window.on_mouse_event(move |event: &ScrollEvent, _phase, _window, cx| {
        if !bounds.contains(&event.position) {
            return;
        }
        let local = (
            (event.position.x - bounds.origin.x).as_f32(),
            (event.position.y - bounds.origin.y).as_f32(),
        );
        let delta = event.delta.pixel_delta(px(24.0));
        let delta_x = delta.x.as_f32();
        let delta_y = delta.y.as_f32();
        let zoom_modifier = event.modifiers.control || event.modifiers.platform;
        scroll_entity.update(cx, |this, cx| {
            this.on_canvas_scroll(local, delta_x, delta_y, zoom_modifier, cx);
        });
    });

    let pinch_entity = entity;
    window.on_mouse_event(move |event: &PinchEvent, _phase, _window, cx| {
        if !bounds.contains(&event.position) {
            return;
        }
        let local = (
            (event.position.x - bounds.origin.x).as_f32(),
            (event.position.y - bounds.origin.y).as_f32(),
        );
        let delta = event.delta;
        pinch_entity.update(cx, |this, cx| this.on_canvas_pinch(local, delta, cx));
    });
}

fn synthetic_catalog() -> CourseCatalog {
    let mut catalog = CourseCatalog::new();
    catalog.insert(
        CourseId::from("html"),
        CourseSummary::new("HTML & Semantics", 6, 6),
    );
    catalog.insert(
        CourseId::from("css"),
        CourseSummary::new("CSS Layout", 4, 8),
    );
    catalog.insert(
        CourseId::from("js"),
        CourseSummary::new("JavaScript Core", 0, 10),
    );
    catalog
}

fn synthetic_roadmap() -> RoadmapDraft {
    let nodes = vec![
        NodeDraft::new(
            "html",
            NodeKind::Course {
                course_id: CourseId::from("html"),
            },
            "HTML & Semantics",
            0,
            WorldPoint::new(24.0, 48.0),
        ),
        NodeDraft::new(
            "css",
            NodeKind::Course {
                course_id: CourseId::from("css"),
            },
            "CSS Layout",
            1,
            WorldPoint::new(24.0, 184.0),
        ),
        NodeDraft::new(
            "js",
            NodeKind::Course {
                course_id: CourseId::from("js"),
            },
            "JavaScript Core",
            2,
            WorldPoint::new(24.0, 320.0),
        ),
        NodeDraft::new(
            "legacy",
            NodeKind::Course {
                course_id: CourseId::from("legacy-php"),
            },
            "Legacy PHP Extension",
            3,
            WorldPoint::new(320.0, 48.0),
        ),
        NodeDraft::new(
            "gate",
            NodeKind::Stage,
            "Foundations gate",
            4,
            WorldPoint::new(320.0, 200.0),
        ),
        NodeDraft::new(
            "portfolio",
            NodeKind::Milestone { done: false },
            "Portfolio build",
            5,
            WorldPoint::new(616.0, 200.0),
        ),
    ];
    let edges = vec![
        (NodeId::from("html"), NodeId::from("legacy")),
        (NodeId::from("html"), NodeId::from("gate")),
        (NodeId::from("css"), NodeId::from("gate")),
        (NodeId::from("js"), NodeId::from("gate")),
        (NodeId::from("gate"), NodeId::from("portfolio")),
    ];
    RoadmapDraft::new("web-foundations", "Web foundations", nodes, edges)
}

fn main() {
    env_logger::init();
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Studia · Roadmap spike".into()),
                    ..Default::default()
                }),
                app_id: Some("io.github.unyxed.studia.roadmap-spike".to_owned()),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| RoadmapSpike::new(window, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
