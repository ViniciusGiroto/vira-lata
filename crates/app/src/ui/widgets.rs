//! Small building blocks shared by the peripherals.

use std::{cell::Cell, rc::Rc};

use common::color::Rgb;
use gpui::{
    Bounds, Context, Div, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    SharedString, Stateful, canvas, div, fill, point, prelude::*, px, rgb, size,
};

use super::theme;

pub fn color(c: Rgb) -> gpui::Rgba {
    rgb(u32::from_be_bytes([0, c[0], c[1], c[2]]))
}

/// gpui allows only one hover style per element, so each look sets its own.
fn styled(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    background: u32,
    border: u32,
    hover: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(background))
        .hover(move |s| s.bg(rgb(hover)))
        .cursor_pointer()
        .child(label.into())
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    styled(id, label, theme::RAISED, theme::BORDER, theme::HOVER)
}

/// A button that shows whether it is the current choice.
pub fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    if active {
        let background = theme::ACCENT_DIM;
        styled(id, label, background, theme::ACCENT, background)
    } else {
        button(id, label)
    }
}

pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    styled(id, label, theme::ACCENT, theme::ACCENT, theme::ACCENT_HOVER)
}

/// Makes a button do something, or shows that it cannot be used now.
pub fn enabled<V: 'static>(
    button: Stateful<Div>,
    enabled: bool,
    cx: &Context<V>,
    click: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    if enabled {
        button.on_click(cx.listener(move |this, _, _, cx| click(this, cx)))
    } else {
        button.opacity(0.4).cursor_not_allowed()
    }
}

/// A row of choices, such as tabs, modes or levels. `id` has to be unique in the view.
pub fn options<V: 'static, T: Clone + 'static, L: Into<SharedString>>(
    id: &'static str,
    items: impl IntoIterator<Item = (L, T)>,
    active: impl Fn(&T) -> bool,
    cx: &Context<V>,
    pick: impl Fn(&mut V, T, &mut Context<V>) + Clone + 'static,
) -> Div {
    let items = items.into_iter().enumerate();
    row().children(items.map(|(i, (label, value))| {
        let pick = pick.clone();
        choice((id, i), label, active(&value))
            .on_click(cx.listener(move |this, _, _, cx| pick(this, value.clone(), cx)))
    }))
}

/// Numbered `options` under a heading.
pub fn levels<V: 'static>(
    name: &'static str,
    levels: std::ops::RangeInclusive<u8>,
    current: u8,
    cx: &Context<V>,
    pick: impl Fn(&mut V, u8, &mut Context<V>) + Clone + 'static,
) -> Div {
    let items = levels.map(|n| (n.to_string(), n));
    column()
        .child(heading(name))
        .child(options(name, items, |n| *n == current, cx, pick))
}

/// A small dot that shows a colour.
pub fn dot(value: Rgb) -> Div {
    div()
        .size(px(14.))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(color(value))
}

/// A square of colour to click on.
pub fn swatch(id: impl Into<ElementId>, value: Rgb, side: f32) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(side))
        .rounded_md()
        .cursor_pointer()
        .bg(color(value))
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    hint(text).text_size(px(12.))
}

/// Explains something, in the background.
pub fn hint(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(theme::DIM)).child(text.into())
}

pub fn warning(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(theme::WARN)).child(text.into())
}

pub fn row() -> Div {
    div().flex().flex_row().flex_wrap().items_center().gap_2()
}

pub fn column() -> Div {
    div().flex().flex_col().gap_2()
}

/// Remembers which of a view's sliders is being dragged.
#[derive(Clone, Default)]
pub struct Drag(Rc<Cell<Option<&'static str>>>);

impl Drag {
    pub fn is_active(&self) -> bool {
        self.0.get().is_some()
    }
}

/// Horizontal slider over 0.0..=1.0.
pub fn slider<V: 'static>(
    id: &'static str,
    value: f32,
    track: Div,
    drag: &Drag,
    cx: &Context<V>,
    set: fn(&mut V, f32, &mut Context<V>),
) -> Div {
    let view = cx.entity();
    let drag = drag.0.clone();
    let handlers = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let radius = px(8.);
            let travel = bounds.size.width - radius * 2.;
            let x = bounds.left() + travel * value.clamp(0., 1.);
            let thumb = Bounds::new(
                point(x, bounds.center().y - radius),
                size(radius * 2., radius * 2.),
            );
            window.paint_quad(fill(thumb, rgb(theme::TEXT)).corner_radii(radius));

            let value_at =
                move |x: gpui::Pixels| ((x - bounds.left() - radius) / travel).clamp(0., 1.);
            window.on_mouse_event({
                let (view, drag) = (view.clone(), drag.clone());
                move |event: &MouseDownEvent, phase, _, cx| {
                    if phase.bubble()
                        && event.button == MouseButton::Left
                        && bounds.contains(&event.position)
                    {
                        drag.set(Some(id));
                        view.update(cx, |this, cx| set(this, value_at(event.position.x), cx));
                    }
                }
            });
            window.on_mouse_event({
                let drag = drag.clone();
                move |event: &MouseMoveEvent, phase, _, cx| {
                    if !phase.capture() || drag.get() != Some(id) {
                        return;
                    }
                    if event.pressed_button == Some(MouseButton::Left) {
                        view.update(cx, |this, cx| set(this, value_at(event.position.x), cx));
                    } else {
                        drag.set(None);
                    }
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                if phase.capture() && drag.get() == Some(id) {
                    drag.set(None);
                }
            });
        },
    );
    div()
        .relative()
        .w(px(240.))
        .h(px(20.))
        .cursor_pointer()
        .child(
            track
                .absolute()
                .top(px(6.))
                .w_full()
                .h(px(8.))
                .rounded_full()
                .overflow_hidden(),
        )
        .child(handlers.absolute().size_full())
}
