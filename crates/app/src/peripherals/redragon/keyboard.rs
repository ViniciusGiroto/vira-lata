//! The on-screen keyboard. What a click does depends on the current tab.

use common::color::{Rgb, hsv};
use gpui::{Context, Div, rgb};
use redragon::{
    boards::{Board, EffectKind, KeyDef},
    model::{Action, MAX_BRIGHTNESS},
};

use super::{Redragon, Tab};
use crate::ui::{
    keyboard::{Keycap, keyboard},
    theme,
    widgets::color,
};

/// Distance between keys in the vendor's picture, and the gap in it.
const PITCH: f32 = 42.2;
const VENDOR_GAP: f32 = 11.0;

/// Where a key is, counted in normal keys. The vendor's positions are a pixel or two
/// off here and there, and real keys come in quarters.
fn edges(board: &Board, key: &KeyDef) -> [f32; 4] {
    let half = VENDOR_GAP / 2.0;
    let (x, y) = (|x| across(board, x), |y| down(board, y));
    [
        x(key.x1 - half),
        y(key.y1 - half),
        x(key.x2 + half),
        y(key.y2 + half),
    ]
}

fn quarters(distance: f32) -> f32 {
    (distance / PITCH * 4.0).round() / 4.0
}

fn across(board: &Board, x: f32) -> f32 {
    let first = board.keys.iter().map(|k| k.x1).fold(f32::MAX, f32::min);
    quarters(x - first + VENDOR_GAP / 2.0)
}

fn down(board: &Board, y: f32) -> f32 {
    let first = board.keys.iter().map(|k| k.y1).fold(f32::MAX, f32::min);
    quarters(y - first + VENDOR_GAP / 2.0)
}

/// Shortens shortcuts so they fit on a keycap: "Left Ctrl + C" is "Ctrl+C".
fn keycap_label(label: &str) -> String {
    label
        .replace(" + ", "+")
        .replace("Left Ctrl", "Ctrl")
        .replace("Left Shift", "Shift")
        .replace("Left Alt", "Alt")
        .replace("Left Win", "Win")
}

impl Redragon {
    /// Approximate static preview of the current lighting.
    fn key_color(&self, key: &KeyDef) -> Rgb {
        if self.music.is_some() && matches!(self.tab, Tab::Music | Tab::Animation) {
            return self.music_frame.get(key.index).copied().unwrap_or([0; 3]);
        }
        let light = &self.profile().lighting;
        let effect = self.board.effect(light.mode);
        if effect.kind == EffectKind::Custom {
            return light.layout().get(key.index).copied().unwrap_or_default();
        }
        if effect.kind == EffectKind::Off {
            return [0; 3];
        }
        let Some(mode) = light.current() else {
            return [0; 3];
        };
        let level = f32::from(mode.brightness) / f32::from(MAX_BRIGHTNESS);
        if mode.random || !effect.color {
            hsv(key.center().0 / self.board.width, 1.0, level)
        } else {
            mode.slot().map(|c| (f32::from(c) * level) as u8)
        }
    }

    fn click_key(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(key) = self.board.keys.get(index) else {
            return;
        };
        match self.tab {
            Tab::Lighting
                if self.board.kind(self.profile().lighting.mode) == EffectKind::Custom =>
            {
                self.paint_key(key.index, cx);
            }
            Tab::Keys if !key.is_fn() => {
                self.selected_key = Some(key.index);
                cx.notify();
            }
            _ => {}
        }
    }

    pub fn key_label(&self, action: &Action) -> String {
        match action {
            Action::Macro(id) => self
                .settings()
                .macros
                .iter()
                .find(|m| m.id == *id)
                .map_or("Missing macro".into(), |m| m.name.clone()),
            _ => action.describe(),
        }
    }

    /// Dragging across keys paints them, unless it started on the colour picker.
    fn drag_over_key(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.tab == Tab::Lighting && !self.picker.read(cx).is_dragging() {
            self.click_key(index, cx);
        }
    }

    pub fn render_keyboard(&self, cx: &mut Context<Self>) -> Div {
        let show_keys = self.tab == Tab::Keys;
        let keys = self.board.keys.iter().map(|key| {
            let light = self.key_color(key);
            let selected = show_keys && self.selected_key == Some(key.index);
            let action = self.profile().keys.get(&key.index).filter(|_| show_keys);
            let dimmed = light.map(|c| (f32::from(c) * 0.38) as u8 + 0x18);
            let (background, border) = if selected {
                (rgb(theme::ACCENT_DIM), rgb(theme::ACCENT))
            } else if show_keys && key.is_fn() {
                (rgb(theme::BG), rgb(theme::BORDER))
            } else if show_keys {
                (rgb(theme::RAISED), rgb(theme::BORDER))
            } else {
                (color(dimmed), color(light.map(|c| c.max(0x36))))
            };
            let step = self.board.enter_step.filter(|_| key.is_enter());
            Keycap {
                index: key.index,
                label: key.label,
                edges: edges(self.board, key),
                step: step.map(|(x, y)| {
                    let half = VENDOR_GAP / 2.0;
                    (across(self.board, x - half), down(self.board, y + half))
                }),
                background,
                border,
                detail: action.map(|action| keycap_label(&self.key_label(action))),
                enabled: !(show_keys && key.is_fn()),
            }
        });
        keyboard(keys, cx, Self::click_key, Self::drag_over_key)
    }
}

#[cfg(test)]
mod tests {
    use redragon::boards::BOARDS;

    use super::*;

    /// Every row is filled from edge to edge, without holes or overlaps.
    #[test]
    fn keys_fit_together() {
        for board in BOARDS {
            let keys: Vec<_> = board.keys.iter().map(|k| (k, edges(board, k))).collect();
            let width = keys.iter().map(|(_, e)| e[2]).fold(0.0, f32::max);
            let rows = keys.iter().map(|(_, e)| e[3]).fold(0.0, f32::max);
            assert_eq!(rows.fract(), 0.0, "{}", board.id);
            for row in 0..rows as usize {
                let row = row as f32;
                let mut spans: Vec<(f32, f32)> = Vec::new();
                for (key, [left, top, right, bottom]) in &keys {
                    if *top > row || *bottom < row + 1.0 {
                        continue;
                    }
                    let step = board.enter_step.filter(|_| key.is_enter() && row > *top);
                    let left = step.map_or(*left, |(x, _)| across(board, x - VENDOR_GAP / 2.0));
                    spans.push((left, *right));
                }
                spans.sort_by(|a, b| a.0.total_cmp(&b.0));
                assert_eq!(spans[0].0, 0.0, "{} row {row}", board.id);
                assert_eq!(spans[spans.len() - 1].1, width, "{} row {row}", board.id);
                for pair in spans.windows(2) {
                    assert_eq!(pair[0].1, pair[1].0, "{} row {row}", board.id);
                }
            }
        }
    }
}
