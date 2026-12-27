//! The window: title bar, device bar, and the view of the selected peripheral.

use gpui::{
    App, Bounds, Context, CursorStyle, Decorations, Div, MouseButton, PathBuilder, Pixels, Point,
    ResizeEdge, Size, Subscription, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, canvas, div, fill, point, prelude::*, px, rgb,
    size, transparent_black,
};

use crate::{
    peripherals::{FAMILIES, Peripheral},
    ui::{
        input, theme,
        widgets::{choice, row},
    },
};

const RESIZE_BORDER: Pixels = px(8.);

pub struct Shell {
    /// One per entry of `FAMILIES`.
    peripherals: Vec<Box<dyn Peripheral>>,
    active: usize,
    /// Set once the window has landed on something, so that plugging in or
    /// removing a device later does not change what is on screen.
    settled: bool,
    _watches: Vec<Subscription>,
}

/// The peripheral to open on: the current one, unless only another is connected.
fn landing(connected: &[bool], active: usize) -> Option<usize> {
    if connected.get(active) == Some(&true) {
        return Some(active);
    }
    connected.iter().position(|c| *c)
}

impl Shell {
    fn new(cx: &mut Context<Self>) -> Self {
        let peripherals: Vec<_> = FAMILIES.iter().map(|f| (f.open)(cx)).collect();
        let watches = peripherals.iter().map(|p| p.watch(cx)).collect();
        Self {
            peripherals,
            active: 0,
            settled: false,
            _watches: watches,
        }
    }

    pub fn peripheral_changed<T>(&mut self, _: gpui::Entity<T>, cx: &mut Context<Self>) {
        if !self.settled {
            let connected: Vec<_> = self
                .peripherals
                .iter()
                .map(|p| p.devices(cx).iter().any(|d| d.connected))
                .collect();
            if let Some(index) = landing(&connected, self.active) {
                self.show(index, cx);
            }
        }
        cx.notify();
    }

    fn show(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settled = true;
        if index != self.active {
            if let Some(peripheral) = self.peripherals.get(self.active) {
                peripheral.hidden(cx);
            }
            self.active = index;
        }
        cx.notify();
    }

    fn flush(&self, cx: &mut App) {
        for peripheral in &self.peripherals {
            peripheral.flush(cx);
        }
    }

    fn render_devices(&self, cx: &mut Context<Self>) -> Div {
        let mut bar = row()
            .flex_none()
            .px_3()
            .py_2()
            .bg(rgb(theme::PANEL))
            .border_b_1()
            .border_color(rgb(theme::BORDER));
        for (index, (peripheral, family)) in self.peripherals.iter().zip(FAMILIES).enumerate() {
            for device in peripheral.devices(cx) {
                let current = index == self.active && device.selected;
                let id = format!("{}/{}", family.id, device.id);
                let (state, color) = if device.connected {
                    ("Connected", theme::OK)
                } else {
                    ("Not connected", theme::DIM)
                };
                bar = bar.child(
                    choice(gpui::SharedString::from(id), device.name, current)
                        .child(div().text_size(px(11.)).text_color(rgb(color)).child(state))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show(index, cx);
                            if let Some(peripheral) = this.peripherals.get(index) {
                                peripheral.select(device.id, cx);
                            }
                        })),
                );
            }
        }
        bar
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> Div {
        let control = |id: &'static str, icon: fn(Bounds<Pixels>, &mut Window)| {
            div()
                .id(id)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .hover(|s| s.bg(rgb(theme::HOVER)))
                .cursor_pointer()
                // Do not let the title bar turn this click into a drag.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(canvas(|_, _, _| (), move |b, (), window, _| icon(b, window)).size(px(10.)))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(40.))
            .px_3()
            .rounded_t_lg()
            .bg(rgb(theme::PANEL))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
            .child("Vira-lata")
            .child(
                row()
                    .child(
                        control("minimize", paint_minimize)
                            .on_click(|_, window, _| window.minimize_window()),
                    )
                    .child(control("close", paint_close).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.flush(cx);
                            window.remove_window();
                        },
                    ))),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let maximized = window.is_maximized() || window.is_fullscreen();
        let border = if client && !maximized {
            RESIZE_BORDER
        } else {
            px(0.)
        };
        window.set_client_inset(border);

        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .cursor(CursorStyle::Arrow)
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::TEXT))
            .text_size(px(13.))
            .when(client && !maximized, |s| {
                s.rounded_lg().border_1().border_color(rgb(theme::BORDER))
            })
            // Clicks inside the window must not reach the resize border.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(client, |s| s.child(self.render_titlebar(cx)))
            .child(self.render_devices(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .children(self.peripherals.get(self.active).map(|p| p.view())),
            );

        div()
            .id("frame")
            .size_full()
            .bg(transparent_black())
            .p(border)
            .on_mouse_down(MouseButton::Left, move |event, window, _| {
                let size = window.window_bounds().get_bounds().size;
                if let Some(edge) = resize_edge(event.position, border, size) {
                    window.start_window_resize(edge);
                }
            })
            .child(body)
    }
}

// The window buttons are drawn, because not every font has symbols for them.

fn paint_minimize(bounds: Bounds<Pixels>, window: &mut Window) {
    let line = Bounds::new(
        point(bounds.left(), bounds.center().y),
        size(bounds.size.width, px(1.5)),
    );
    window.paint_quad(fill(line, rgb(theme::TEXT)));
}

fn paint_close(bounds: Bounds<Pixels>, window: &mut Window) {
    let mut cross = PathBuilder::stroke(px(1.5));
    cross.move_to(bounds.origin);
    cross.line_to(bounds.bottom_right());
    cross.move_to(bounds.top_right());
    cross.line_to(bounds.bottom_left());
    if let Ok(path) = cross.build() {
        window.paint_path(path, rgb(theme::TEXT));
    }
}

fn resize_edge(at: Point<Pixels>, border: Pixels, size: Size<Pixels>) -> Option<ResizeEdge> {
    let (left, right) = (at.x < border, at.x > size.width - border);
    let (top, bottom) = (at.y < border, at.y > size.height - border);
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => ResizeEdge::TopLeft,
        (true, _, _, true) => ResizeEdge::BottomLeft,
        (_, true, true, _) => ResizeEdge::TopRight,
        (_, true, _, true) => ResizeEdge::BottomRight,
        (true, ..) => ResizeEdge::Left,
        (_, true, ..) => ResizeEdge::Right,
        (_, _, true, _) => ResizeEdge::Top,
        (_, _, _, true) => ResizeEdge::Bottom,
        _ => return None,
    })
}

pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        input::bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1080.), px(910.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1060.), px(670.))),
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(WindowDecorations::Server),
                titlebar: Some(TitlebarOptions {
                    title: Some("Vira-lata".into()),
                    ..Default::default()
                }),
                app_id: Some("viralata".into()),
                ..Default::default()
            },
            |_, cx| cx.new(Shell::new),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_on_a_connected_peripheral() {
        assert_eq!(landing(&[true, true], 0), Some(0));
        assert_eq!(landing(&[false, true], 0), Some(1));
        assert_eq!(landing(&[false, false], 0), None);
    }
}
