use gpui::{
    App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use studia::APP_NAME;

struct Workspace;

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .justify_center()
            .items_center()
            .gap_3()
            .bg(rgb(0x00fa_fafa))
            .text_color(rgb(0x000a_0a0a))
            .child(div().text_2xl().child(APP_NAME))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0x0073_7373))
                    .child("A quiet place to learn."),
            )
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(960.0), px(640.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Workspace),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
