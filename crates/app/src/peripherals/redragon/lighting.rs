use common::color::Rgb;
use gpui::{Context, Div, div, prelude::*, px, rgb};
use redragon::{boards::EffectKind, model::*};

use super::{Redragon, Tab};
use crate::ui::{
    theme,
    widgets::{button, choice, column, heading, hint, levels, options, row, swatch},
};

impl Redragon {
    pub fn picked(&self, cx: &Context<Self>) -> Rgb {
        self.picker.read(cx).color()
    }

    /// Loads the picker with the colour being edited on the current tab.
    pub fn sync_picker(&mut self, cx: &mut Context<Self>) {
        let light = &self.profile().lighting;
        let color = match self.tab {
            Tab::Music => self.music_color,
            Tab::Animation => self.settings().animation.color,
            _ if self.board.kind(light.mode) == EffectKind::BuiltIn => {
                light.current().map(ModeSettings::slot)
            }
            _ => None,
        };
        if let Some(color) = color {
            self.picker.update(cx, |p, cx| p.set_color(color, cx));
        }
    }

    /// Applies a colour to whatever the current tab edits. In custom mode the
    /// picker is only the brush, so nothing changes until a key is painted.
    pub fn use_color(&mut self, picked: Rgb, cx: &mut Context<Self>) {
        if self.tab == Tab::Animation {
            self.edit_animation(cx, |s| s.color = Some(picked));
        } else if self.tab == Tab::Music {
            self.music_color = Some(picked);
            self.push_music_options();
        } else if self.board.kind(self.profile().lighting.mode) == EffectKind::BuiltIn {
            self.edit_mode(cx, |mode| {
                if let Some(slot) = mode.slot_mut() {
                    *slot = picked;
                }
                mode.random = false;
            });
        }
        cx.notify();
    }

    fn edit_mode(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut ModeSettings)) {
        let light = &mut self.profile_mut().lighting;
        if let Some(mode) = light.current_mut() {
            f(mode);
            self.changed(cx);
        }
    }

    pub fn paint_key(&mut self, index: usize, cx: &mut Context<Self>) {
        let brush = self.picked(cx);
        let light = &mut self.profile_mut().lighting;
        let slot = light.layout_mut().and_then(|keys| keys.get_mut(index));
        if let Some(slot) = slot
            && *slot != brush
        {
            *slot = brush;
            self.changed(cx);
        }
    }

    fn fill_group(&mut self, value: Rgb, cx: &mut Context<Self>) {
        let count = self.board.keys.len();
        let light = &mut self.profile_mut().lighting;
        if let Some(layout) = light.layout_mut() {
            *layout = vec![value; count];
            self.changed(cx);
        }
    }

    pub fn render_picker(&self) -> Div {
        column().child(heading("Colour")).child(self.picker.clone())
    }

    /// Rainbow or one colour, for what the computer draws.
    pub fn render_color_choice(
        &self,
        color: Option<Rgb>,
        cx: &mut Context<Self>,
        rainbow: fn(&mut Self, &mut Context<Self>),
    ) -> Div {
        let choices = [("Rainbow", false), ("One colour", true)];
        column()
            .gap_4()
            .child(options(
                "coloring",
                choices,
                |single| *single == color.is_some(),
                cx,
                move |this, single, cx| {
                    if single {
                        this.use_color(this.picked(cx), cx);
                    } else {
                        rainbow(this, cx);
                    }
                },
            ))
            .when(color.is_some(), |s| s.child(self.render_picker()))
    }

    pub fn render_lighting(&self, cx: &mut Context<Self>) -> Div {
        let light = &self.profile().lighting;
        let Some(mode) = light.current() else {
            return div();
        };
        let caps = self.board.effect(light.mode);

        let effects = self.board.effects.iter().enumerate();
        let modes = column().child(heading("Effect")).child(options(
            "mode",
            effects.map(|(i, effect)| (effect.name, i)),
            |i| *i == light.mode,
            cx,
            |this, i, cx| {
                this.profile_mut().lighting.mode = i;
                this.sync_picker(cx);
                this.changed(cx);
            },
        ));

        let settings = column()
            .flex_none()
            .w(px(360.))
            .gap_4()
            .when(caps.speed, |s| {
                let speed = mode.speed + 1;
                s.child(levels(
                    "Speed",
                    1..=SPEED_LEVELS,
                    speed,
                    cx,
                    |this, v, cx| {
                        this.edit_mode(cx, |m| m.speed = v - 1);
                    },
                ))
            })
            .when(caps.brightness, |s| {
                let brightness = mode.brightness;
                s.child(levels(
                    "Brightness",
                    1..=MAX_BRIGHTNESS,
                    brightness,
                    cx,
                    |this, v, cx| {
                        this.edit_mode(cx, |m| m.brightness = v);
                    },
                ))
            })
            .when(caps.color, |s| {
                s.child(
                    column().child(heading("Effect colour")).child(
                        row()
                            .child(choice("random", "Multicolour", mode.random).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.edit_mode(cx, |m| m.random = true);
                                }),
                            ))
                            .children(mode.palette.iter().enumerate().map(|(i, value)| {
                                let active = !mode.random && usize::from(mode.color) == i;
                                let border = if active { theme::TEXT } else { theme::BORDER };
                                swatch(("swatch", i), *value, 28.)
                                    .border_2()
                                    .border_color(rgb(border))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.edit_mode(cx, |m| {
                                            m.color = i as u8;
                                            m.random = false;
                                        });
                                        this.sync_picker(cx);
                                    }))
                            })),
                    ),
                )
            })
            .when(caps.kind == EffectKind::Custom, |s| {
                s.child(
                    column()
                        .child(heading("Custom layout"))
                        .child(options(
                            "group",
                            (0..GROUP_COUNT).map(|i| ((i + 1).to_string(), i)),
                            |i| *i == light.group,
                            cx,
                            |this, i, cx| {
                                this.profile_mut().lighting.group = i;
                                this.changed(cx);
                            },
                        ))
                        .child(hint("Click or drag over the keyboard to paint."))
                        .child(
                            row()
                                .child(button("fill", "Fill all keys").on_click(cx.listener(
                                    |this, _, _, cx| this.fill_group(this.picked(cx), cx),
                                )))
                                .child(button("clear", "Clear all keys").on_click(
                                    cx.listener(|this, _, _, cx| this.fill_group([0; 3], cx)),
                                )),
                        ),
                )
            });

        column().gap_4().child(modes).child(
            div()
                .flex()
                .flex_wrap()
                .gap_8()
                .child(settings)
                .when(caps.color || caps.kind == EffectKind::Custom, |s| {
                    s.child(self.render_picker())
                }),
        )
    }
}
