use common::color::to_hex;
use fortrek::{
    device::Presence,
    keys::{MEDIA, parse_chord, parse_macro},
    model::*,
    protocol::{DPI, shown},
};
use gpui::{Context, Div, SharedString, Window, div, prelude::*, px, rgb};

use super::{FAMILY, Fortrek, Tab};
use crate::{
    peripherals::permission_help,
    ui::{
        page::{Footer, Status, footer, page, sidebar},
        theme,
        widgets::{
            button, choice, column, dot, enabled, heading, levels, options, row, slider, warning,
        },
    },
};

impl Fortrek {
    /// Choices that give the selected button a function.
    fn actions<L: Into<SharedString>>(
        &self,
        id: &'static str,
        actions: impl Iterator<Item = (L, Action)>,
        cx: &Context<Self>,
    ) -> Div {
        let current = self.config.profile().buttons.get(self.button);
        options(
            id,
            actions,
            |action| Some(action) == current,
            cx,
            |this, action, cx| {
                this.assign(action, cx);
                this.sync_inputs(cx);
            },
        )
    }

    fn render_buttons(&self, cx: &mut Context<Self>) -> Div {
        let profile = self.config.profile();
        let buttons = BUTTONS.iter().zip(&profile.buttons).enumerate();
        let buttons = buttons.map(|(i, (name, action))| {
            choice(("button", i), *name, i == self.button)
                .w(px(150.))
                .child(heading(action.describe(self.macros())).truncate())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.button = i;
                    this.sync_inputs(cx);
                }))
        });
        let typed = self.keys.read(cx).text().trim().to_owned();
        let bad_keys = parse_chord(&typed).err().filter(|_| !typed.is_empty());
        let built_in = BUILT_IN
            .iter()
            .map(|(_, name, action)| (*name, action.clone()));
        let media = MEDIA
            .iter()
            .map(|(_, name, id)| (*name, Action::Media(*id)));
        let macros = self
            .macros()
            .iter()
            .map(|m| (m.name.clone(), Action::Macro(m.id)));
        let (min, max) = (f32::from(*FIRE_MS.start()), f32::from(*FIRE_MS.end()));
        let fire = (f32::from(profile.fire_ms) - min) / (max - min);
        column()
            .gap_3()
            .child(heading("Button"))
            .child(row().children(buttons))
            .child(heading("Done by the mouse"))
            .child(self.actions("built-in", built_in, cx))
            .child(heading("Done by this program, while it is open"))
            .child(self.actions("media", media, cx))
            .child(
                row()
                    .child("Keys")
                    .child(div().w(px(200.)).child(self.keys.clone()))
                    .children(bad_keys.map(|e| warning(format!("{e:#}")))),
            )
            .when(!self.macros().is_empty(), |s| {
                s.child(
                    row()
                        .child("Macro")
                        .child(self.actions("macro", macros, cx)),
                )
            })
            .child(heading("Wheel"))
            .child(options(
                "wheel",
                [("Scroll", Wheel::Scroll), ("Volume", Wheel::Volume)],
                |wheel| *wheel == profile.wheel,
                cx,
                |this, wheel, cx| this.edit(cx, |p| p.wheel = wheel),
            ))
            .child(heading("Pause between the clicks of Fire"))
            .child(
                row()
                    .child(slider(
                        "fire-pause",
                        fire,
                        div().bg(rgb(theme::RAISED)),
                        &self.drag,
                        cx,
                        Self::set_fire,
                    ))
                    .child(format!("{} ms", profile.fire_ms)),
            )
    }

    fn render_dpi(&self, cx: &mut Context<Self>) -> Div {
        let profile = self.config.profile();
        let Some(selected) = profile.stages.get(self.stage) else {
            return div();
        };
        let in_use = profile.stage == self.stage;
        let stages = profile.stages.iter().enumerate().map(|(i, stage)| {
            let state = if i == profile.stage {
                "In use"
            } else if stage.enabled {
                "On"
            } else {
                "Off"
            };
            choice(("stage", i), format!("Stage {}", i + 1), i == self.stage)
                .w(px(110.))
                .child(
                    row()
                        .child(dot(shown(stage.color)))
                        .child(stage.resolution().to_string()),
                )
                .child(heading(state))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stage = i;
                    this.sync_inputs(cx);
                }))
        });
        column()
            .gap_3()
            .child(heading("Stages"))
            .child(row().children(stages))
            .child(
                row()
                    .child(enabled(
                        choice("enabled", "On", selected.enabled),
                        !in_use,
                        cx,
                        |this, cx| {
                            this.edit_stage(cx, |s| s.enabled = !s.enabled);
                        },
                    ))
                    .child(
                        choice("in-use", "Use after applying", in_use).on_click(cx.listener(
                            |this, _, _, cx| {
                                let stage = this.stage;
                                this.edit(cx, |p| p.stage = stage);
                            },
                        )),
                    ),
            )
            .child(heading("Resolution"))
            .child(options(
                "dpi",
                DPI.iter()
                    .enumerate()
                    .map(|(i, (dpi, _))| (dpi.to_string(), i)),
                |i| *i == selected.dpi,
                cx,
                |this, i, cx| {
                    this.edit_stage(cx, |s| s.dpi = i);
                },
            ))
            .child(heading("The colours are set under Lighting."))
    }

    /// The colour of the stages, which the fixed and static lights show.
    fn render_color(&self, cx: &mut Context<Self>) -> Div {
        let profile = self.config.profile();
        let Some(selected) = profile.stages.get(self.stage).map(|s| s.color) else {
            return div();
        };
        let ready = self.presence == Presence::Ready && !self.busy;
        let scope = [
            ("Same for all DPI stages", true),
            ("One per DPI stage", false),
        ];
        let scope = options(
            "scope",
            scope,
            |all| *all == self.paint_all,
            cx,
            |this, all, cx| {
                this.paint_all = all;
                cx.notify();
            },
        );
        let stages = profile.stages.iter().enumerate().map(|(i, stage)| {
            choice(("color-stage", i), (i + 1).to_string(), i == self.stage)
                .flex()
                .items_center()
                .gap_2()
                .child(dot(shown(stage.color)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stage = i;
                    this.sync_inputs(cx);
                }))
        });
        column()
            .gap_3()
            .child(heading("Colour"))
            .child(scope)
            .when(!self.paint_all, |s| {
                s.child(row().child("Stage").children(stages))
            })
            .child(self.picker.clone())
            .child(
                row()
                    .child(enabled(
                        button("apply-colors", "Apply colours only"),
                        ready,
                        cx,
                        Self::apply_colors,
                    ))
                    .when(shown(selected) != selected, |s| {
                        s.child(heading(format!(
                            "The mouse shows {}, the closest it has",
                            to_hex(shown(selected))
                        )))
                    }),
            )
    }

    fn render_light(&self, cx: &mut Context<Self>) -> Div {
        let light = &self.config.profile().light;
        let modes = [
            ("Fixed", LightMode::Fixed),
            ("Cyclic", LightMode::Cyclic),
            ("Static", LightMode::Static),
            ("Off", LightMode::Off),
        ];
        let timed = matches!(light.mode, LightMode::Fixed | LightMode::Cyclic);
        column()
            .gap_3()
            .child(heading("Light"))
            .child(options(
                "light",
                modes,
                |mode| *mode == light.mode,
                cx,
                |this, mode, cx| this.edit(cx, |p| p.light.mode = mode),
            ))
            .when(timed, |s| {
                s.child(levels(
                    "Seconds",
                    SECONDS,
                    light.seconds,
                    cx,
                    |this, n, cx| {
                        this.edit(cx, |p| p.light.seconds = n);
                    },
                ))
            })
            .when(light.mode == LightMode::Cyclic, |s| {
                s.child(heading("Colours that take part")).child(
                    row().children(CYCLE.iter().zip(light.cycle).enumerate().map(
                        |(i, ((name, value), on))| {
                            choice(("cycle", i), *name, on)
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(dot(*value))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let last = this.config.profile().light.cycle;
                                    let others =
                                        last.iter().enumerate().any(|(j, on)| *on && j != i);
                                    if others {
                                        this.edit(cx, |p| {
                                            if let Some(on) = p.light.cycle.get_mut(i) {
                                                *on = !*on;
                                            }
                                        });
                                    }
                                }))
                        },
                    )),
                )
            })
            .when(
                matches!(light.mode, LightMode::Fixed | LightMode::Static),
                |s| s.child(self.render_color(cx)),
            )
    }

    fn render_macros(&self, cx: &mut Context<Self>) -> Div {
        let list = options(
            "macro",
            self.macros().iter().map(|m| (m.name.clone(), m.id)),
            |id| Some(*id) == self.macro_id,
            cx,
            |this, id, cx| this.select_macro(Some(id), cx),
        );
        column()
            .gap_3()
            .child(heading("Macros"))
            .child(
                list.child(
                    button("new-macro", "New")
                        .on_click(cx.listener(|this, _, _, cx| this.add_macro(cx))),
                ),
            )
            .children(self.current_macro().map(|m| self.render_macro(m, cx)))
    }

    fn render_macro(&self, m: &Macro, cx: &mut Context<Self>) -> Div {
        let times = matches!(m.repeat, Repeat::Times(_));
        let repeat = |id: &'static str, active, set: fn(&Self, &Context<Self>) -> Repeat| {
            choice(id, id, active).on_click(cx.listener(move |this, _, _, cx| {
                let repeat = set(this, cx);
                this.edit_macro(cx, |m| m.repeat = repeat);
            }))
        };
        column()
            .gap_3()
            .child(heading("Name"))
            .child(
                row()
                    .child(div().w(px(240.)).child(self.macro_name.clone()))
                    .child(
                        button("delete-macro", "Delete")
                            .on_click(cx.listener(|this, _, _, cx| this.delete_macro(cx))),
                    ),
            )
            .child(heading("Steps"))
            .child(self.macro_steps.clone())
            .children(
                parse_macro(&m.steps)
                    .err()
                    .map(|e| warning(format!("{e:#}"))),
            )
            .child(heading(
                "Separated by spaces. ctrl+c presses and releases, +shift only presses, \
                 -shift releases, 50ms waits. Mouse buttons are lclick, rclick and mclick.",
            ))
            .child(heading("Repeat"))
            .child(
                row()
                    .child(repeat("Times", times, |this, cx| this.typed_times(cx)))
                    .when(times, |s| {
                        s.child(div().w(px(60.)).child(self.macro_times.clone()))
                    })
                    .child(repeat(
                        "While held",
                        m.repeat == Repeat::WhileHeld,
                        |_, _| Repeat::WhileHeld,
                    ))
                    .child(repeat(
                        "Until pressed again",
                        m.repeat == Repeat::Toggle,
                        |_, _| Repeat::Toggle,
                    )),
            )
    }
}

impl Render for Fortrek {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            ("Buttons", Tab::Buttons),
            ("DPI", Tab::Dpi),
            ("Lighting", Tab::Light),
            ("Macros", Tab::Macros),
        ];
        let tabs = options(
            "tab",
            tabs,
            |tab| *tab == self.tab,
            cx,
            |this, tab, cx| {
                this.tab = tab;
                cx.notify();
            },
        );
        let help = (self.presence == Presence::NoPermission).then(|| {
            permission_help(
                &FAMILY,
                cx.listener(|this, _, _, cx| this.say(Status::ok("Command copied"), cx)),
            )
        });
        let panel = match self.tab {
            Tab::Buttons => self.render_buttons(cx),
            Tab::Dpi => self.render_dpi(cx),
            Tab::Light => self.render_light(cx),
            Tab::Macros => self.render_macros(cx),
        };
        let footer = footer(
            Footer {
                device: "mouse",
                presence: self.presence,
                busy: self.busy,
                status: &self.status,
                pending: self.edited,
            },
            cx,
            Self::apply,
        );
        page(
            sidebar(self, cx),
            help.into_iter().chain([tabs]),
            panel,
            footer,
        )
    }
}
