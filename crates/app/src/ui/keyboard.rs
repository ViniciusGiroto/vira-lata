//! A keyboard drawn to scale. What its keys show and do is up to the view.

use gpui::{
    Bounds, Context, Div, MouseButton, MouseMoveEvent, PathBuilder, Pixels, Point, Rgba, Window,
    canvas, div, point, prelude::*, px, rgb,
};

use super::theme;

/// Size of a normal key with its share of the gaps. Quarters of it are whole pixels,
/// so that every gap and corner comes out the same.
const KEY: f32 = 52.0;
const GAP: f32 = 4.0;
const RADIUS: f32 = 6.0;
const PADDING: f32 = 12.0;
/// Wider keyboards are drawn smaller to fit beside the sidebar.
const MAX_WIDTH: f32 = 820.0;

/// Pixels per key for a keyboard this many keys wide.
fn key_size(width: f32) -> f32 {
    let fits = (MAX_WIDTH - 2.0 * PADDING) / width;
    ((fits / 4.0).floor() * 4.0).min(KEY)
}

pub struct Keycap {
    /// Given back when the key is clicked.
    pub index: usize,
    pub label: &'static str,
    /// Left, top, right and bottom, counted in normal keys and without gaps: keys that
    /// touch have the same edge. Use multiples of 0.25.
    pub edges: [f32; 4],
    /// For an Enter key that is narrower below: where the narrow part's left edge
    /// is, and how far down the wide part reaches.
    pub step: Option<(f32, f32)>,
    pub background: Rgba,
    pub border: Rgba,
    /// A second, smaller line.
    pub detail: Option<String>,
    pub enabled: bool,
}

/// `press` is called for a click on a key, and `drag` for every key the pointer
/// passes with the button held.
pub fn keyboard<V: 'static>(
    keys: impl IntoIterator<Item = Keycap>,
    cx: &Context<V>,
    press: fn(&mut V, usize, &mut Context<V>),
    drag: fn(&mut V, usize, &mut Context<V>),
) -> Div {
    let keys: Vec<Keycap> = keys.into_iter().collect();
    let far = |edge: fn([f32; 4]) -> f32| keys.iter().map(|k| edge(k.edges)).fold(1.0, f32::max);
    let (width, height) = (far(|[_, _, right, _]| right), far(|[.., bottom]| bottom));
    let size = key_size(width);
    // Stepped keys go first, so that the key in their empty corner is on top and,
    // with `occlude`, gets the clicks there alone.
    let (stepped, others): (Vec<_>, Vec<_>) = keys.into_iter().partition(|key| key.step.is_some());
    let keys = stepped.into_iter().chain(others).map(|key| {
        let [left, top, right, bottom] = key.edges.map(|edge| edge * size);
        let step = key
            .step
            .map(|(x, y)| (x * size - left, y * size - top - GAP));
        let (index, background, border) = (key.index, key.background, key.border);
        div()
            .id(("key", index))
            .occlude()
            .absolute()
            .left(px(PADDING + left + GAP / 2.0))
            .top(px(PADDING + top + GAP / 2.0))
            .w(px(right - left - GAP))
            .h(px(bottom - top - GAP))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .line_height(px(14.))
            .map(|s| {
                if let Some(step) = step {
                    // Centre the label in the narrower lower part.
                    s.pl(px(step.0)).child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                paint_enter(step, bounds, background, border, window);
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                } else {
                    s.overflow_hidden()
                        .rounded(px(RADIUS))
                        .border_1()
                        .bg(background)
                        .border_color(border)
                }
            })
            .map(|s| {
                if key.enabled {
                    s.cursor_pointer()
                } else {
                    s.text_color(rgb(theme::DIM))
                }
            })
            .child(key.label)
            .children(key.detail.map(|detail| {
                div()
                    .max_w_full()
                    .px(px(2.))
                    .truncate()
                    .text_size(px(9.))
                    .line_height(px(11.))
                    .text_color(rgb(theme::WARN))
                    .child(detail)
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| press(this, index, cx)),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    drag(this, index, cx);
                }
            }))
    });
    div()
        .relative()
        .flex_none()
        .w(px(width * size + 2.0 * PADDING))
        .h(px(height * size + 2.0 * PADDING))
        .rounded_lg()
        .bg(rgb(theme::PANEL))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .children(keys)
}

/// Paints the Enter key: wide on top, narrower below, like the real one.
fn paint_enter(
    // Distance from the key's corner to the start of the narrow part.
    step: (f32, f32),
    bounds: Bounds<Pixels>,
    background: Rgba,
    border: Rgba,
    window: &mut Window,
) {
    // Half a pixel in, so the one-pixel outline is not clipped.
    let (left, top) = (bounds.left() + px(0.5), bounds.top() + px(0.5));
    let (right, bottom) = (bounds.right() - px(0.5), bounds.bottom() - px(0.5));
    let step_x = left + px(step.0);
    let step_y = top + px(step.1);
    let corners = [
        point(left, top),
        point(right, top),
        point(right, bottom),
        point(step_x, bottom),
        point(step_x, step_y),
        point(left, step_y),
    ];
    for (mut path, paint) in [
        (PathBuilder::fill(), background),
        (PathBuilder::stroke(px(1.)), border),
    ] {
        rounded_polygon(&mut path, &corners, RADIUS - 0.5);
        if let Ok(path) = path.build() {
            window.paint_path(path, paint);
        }
    }
}

/// Outline through `corners`, whose edges are all horizontal or vertical.
fn rounded_polygon(path: &mut PathBuilder, corners: &[Point<Pixels>], radius: f32) {
    let towards = |from: Point<Pixels>, to: Point<Pixels>| {
        let step = |a: Pixels, b: Pixels| px((f32::from(b) - f32::from(a)).clamp(-radius, radius));
        point(from.x + step(from.x, to.x), from.y + step(from.y, to.y))
    };
    let around = corners.iter().cycle();
    let before = around.clone().skip(corners.len().saturating_sub(1));
    let after = around.skip(1);
    for (i, ((corner, before), after)) in corners.iter().zip(before).zip(after).enumerate() {
        let enter = towards(*corner, *before);
        let leave = towards(*corner, *after);
        if i == 0 {
            path.move_to(enter);
        } else {
            path.line_to(enter);
        }
        // Close to a quarter of a circle, like the corners of the other keys.
        let pull = |from: Point<Pixels>| {
            let part = |a: Pixels, b: Pixels| a + (b - a) * 0.5523;
            point(part(from.x, corner.x), part(from.y, corner.y))
        };
        path.cubic_bezier_to(leave, pull(enter), pull(leave));
    }
    path.close();
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext};

    use super::*;

    #[derive(Default)]
    struct Board {
        pressed: Vec<usize>,
        dragged: Vec<usize>,
    }

    impl Render for Board {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let key = |index, edges, step| Keycap {
                index,
                label: "",
                edges,
                step,
                background: rgb(0),
                border: rgb(0),
                detail: None,
                enabled: true,
            };
            let keys = [
                key(0, [0., 1., 1.75, 2.], None),
                // Reaches over key 0 at the top only.
                key(1, [1.5, 0., 3., 2.], Some((1.75, 1.))),
            ];
            keyboard(
                keys,
                cx,
                |this, i, _| this.pressed.push(i),
                |this, i, _| this.dragged.push(i),
            )
        }
    }

    #[gpui::test]
    fn the_empty_corner_of_enter_belongs_to_the_key_there(cx: &mut TestAppContext) {
        let (board, cx) = cx.add_window_view(|_, _| Board::default());
        cx.run_until_parked();
        let at = |x: f32, y: f32| point(px(PADDING + x * KEY), px(PADDING + y * KEY));
        let none = Modifiers::default();
        cx.simulate_click(at(1.6, 1.5), none);
        cx.simulate_click(at(1.6, 0.5), none);
        cx.simulate_click(at(2.5, 1.5), none);
        assert_eq!(board.read_with(cx, |b, _| b.pressed.clone()), [0, 1, 1]);

        cx.simulate_mouse_move(at(0.5, 1.5), None, none);
        assert!(board.read_with(cx, |b, _| b.dragged.is_empty()));
        cx.simulate_mouse_move(at(2.5, 1.5), MouseButton::Left, none);
        assert_eq!(board.read_with(cx, |b, _| b.dragged.clone()), [1]);
    }
}
