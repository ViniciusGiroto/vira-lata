//! A colour picker: presets, sliders and a hex field.
//!
//! ```ignore
//! let picker = cx.new(ColorPicker::new);
//! cx.subscribe(&picker, |this, _, Picked(color), cx| this.paint(*color, cx)).detach();
//! ```
//!
//! Show it with `.child(self.picker.clone())`, and call `set_color` when something
//! else is being edited.

use common::color::{Hsv, Rgb, hsv, parse_hex, to_hex, to_hsv};
use gpui::{
    Context, Div, Entity, EventEmitter, Window, div, linear_color_stop, linear_gradient,
    prelude::*, px, rgb,
};

use super::{
    input::{Changed, TextInput},
    theme,
    widgets::{Drag, color, column, hint, row, slider, swatch},
};

const PRESETS: [Rgb; 12] = [
    [0xFF, 0x00, 0x00],
    [0xFF, 0x60, 0x00],
    [0xFF, 0xC0, 0x00],
    [0xA0, 0xFF, 0x00],
    [0x00, 0xFF, 0x00],
    [0x00, 0xFF, 0x90],
    [0x00, 0xFF, 0xFF],
    [0x00, 0x80, 0xFF],
    [0x00, 0x00, 0xFF],
    [0x90, 0x00, 0xFF],
    [0xFF, 0x00, 0xC0],
    [0xFF, 0xFF, 0xFF],
];

/// The user chose this colour. `set_color` does not cause it.
pub struct Picked(pub Rgb);

pub struct ColorPicker {
    hsv: Hsv,
    hex: Entity<TextInput>,
    drag: Drag,
}

impl EventEmitter<Picked> for ColorPicker {}

impl ColorPicker {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let hex = cx.new(|cx| TextInput::new("#RRGGBB", cx));
        cx.subscribe(&hex, |this, input, _: &Changed, cx| {
            if let Some(color) = parse_hex(input.read(cx).text()) {
                this.hsv = to_hsv(color);
                cx.emit(Picked(color));
                cx.notify();
            }
        })
        .detach();
        let mut this = Self {
            hsv: [0.0, 1.0, 1.0],
            hex,
            drag: Drag::default(),
        };
        this.sync_hex(cx);
        this
    }

    pub fn color(&self) -> Rgb {
        let [h, s, v] = self.hsv;
        hsv(h, s, v)
    }

    pub fn set_color(&mut self, color: Rgb, cx: &mut Context<Self>) {
        // Black and greys have no hue; keep the one the sliders are on.
        if color != self.color() {
            self.hsv = to_hsv(color);
        }
        self.sync_hex(cx);
        cx.notify();
    }

    /// Whether a slider is being dragged, also when the pointer has left it.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_active()
    }

    fn sync_hex(&mut self, cx: &mut Context<Self>) {
        let text = to_hex(self.color());
        self.hex.update(cx, |input, cx| input.set_text(text, cx));
    }

    fn pick(&mut self, value: Hsv, cx: &mut Context<Self>) {
        self.hsv = value;
        self.sync_hex(cx);
        cx.emit(Picked(self.color()));
        cx.notify();
    }
}

fn gradient(from: Rgb, to: Rgb) -> Div {
    div().bg(linear_gradient(
        90.,
        linear_color_stop(color(from), 0.),
        linear_color_stop(color(to), 1.),
    ))
}

impl Render for ColorPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [h, s, v] = self.hsv;
        let hues = div().flex().children((0..48).map(|i| {
            div()
                .flex_1()
                .h_full()
                .bg(color(hsv(i as f32 / 48.0, 1.0, 1.0)))
        }));
        let line =
            |name: &'static str, slider: Div| row().child(hint(name).w(px(80.))).child(slider);
        column()
            .child(
                row().children(PRESETS.iter().enumerate().map(|(i, preset)| {
                    swatch(("preset", i), *preset, 22.).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.pick(to_hsv(*preset), cx);
                        },
                    ))
                })),
            )
            .child(line(
                "Hue",
                slider("hue", h, hues, &self.drag, cx, |this, x, cx| {
                    let [_, s, v] = this.hsv;
                    this.pick([x.min(0.999), s, v], cx);
                }),
            ))
            .child(line(
                "Saturation",
                slider(
                    "saturation",
                    s,
                    gradient(hsv(h, 0.0, v), hsv(h, 1.0, v)),
                    &self.drag,
                    cx,
                    |this, x, cx| {
                        let [h, _, v] = this.hsv;
                        this.pick([h, x, v], cx);
                    },
                ),
            ))
            .child(line(
                "Value",
                slider(
                    "value",
                    v,
                    gradient([0; 3], hsv(h, s, 1.0)),
                    &self.drag,
                    cx,
                    |this, x, cx| {
                        let [h, s, _] = this.hsv;
                        this.pick([h, s, x], cx);
                    },
                ),
            ))
            .child(
                row()
                    .child(
                        div()
                            .size(px(28.))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .bg(color(self.color())),
                    )
                    .child(div().w(px(100.)).child(self.hex.clone())),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point};

    use super::*;

    type Seen = Rc<RefCell<Vec<Rgb>>>;

    /// A window with only a picker, and the colours it reports.
    fn open(cx: &mut TestAppContext) -> (Entity<ColorPicker>, Seen, &mut VisualTestContext) {
        let (picker, cx) = cx.add_window_view(|_, cx| ColorPicker::new(cx));
        let seen = Seen::default();
        cx.update(|_, cx| {
            let seen = seen.clone();
            cx.subscribe(&picker, move |_, Picked(color), _| {
                seen.borrow_mut().push(*color)
            })
            .detach();
        });
        cx.run_until_parked();
        (picker, seen, cx)
    }

    #[gpui::test]
    fn clicking_a_preset_reports_it(cx: &mut TestAppContext) {
        let (picker, seen, cx) = open(cx);
        // The third square: 22 wide each, 8 apart.
        cx.simulate_click(point(px(71.), px(11.)), Modifiers::default());
        assert_eq!(*seen.borrow(), [PRESETS[2]]);
        assert_eq!(picker.read_with(cx, |p, _| p.color()), PRESETS[2]);
    }

    #[gpui::test]
    fn sliders_follow_the_pointer_until_it_is_released(cx: &mut TestAppContext) {
        let (picker, seen, cx) = open(cx);
        let none = Modifiers::default();
        // The hue slider is in the second row, after an 80 wide label.
        cx.simulate_mouse_down(point(px(100.), px(40.)), MouseButton::Left, none);
        assert!(picker.read_with(cx, |p, _| p.is_dragging()));
        // Halfway along, and far below it.
        cx.simulate_mouse_move(point(px(208.), px(300.)), MouseButton::Left, none);
        assert_eq!(seen.borrow().last(), Some(&[0, 255, 255]));
        cx.simulate_mouse_up(point(px(208.), px(300.)), MouseButton::Left, none);
        assert!(!picker.read_with(cx, |p, _| p.is_dragging()));
        let count = seen.borrow().len();
        cx.simulate_mouse_move(point(px(150.), px(40.)), None, none);
        assert_eq!(seen.borrow().len(), count);
    }

    #[gpui::test]
    fn setting_a_colour_is_not_picking_it(cx: &mut TestAppContext) {
        let (picker, seen, cx) = open(cx);
        picker.update(cx, |p, cx| p.set_color([12, 200, 77], cx));
        cx.run_until_parked();
        assert_eq!(picker.read_with(cx, |p, _| p.color()), [12, 200, 77]);
        assert!(seen.borrow().is_empty());
    }
}
