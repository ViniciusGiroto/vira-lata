use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use gpui::{Context, Div, PathPromptOptions, Window, div, prelude::*, px, rgb};
use redragon::{
    keycodes::{MOUSE_LEFT, MOUSE_MIDDLE, MOUSE_RIGHT, hid_name},
    mck,
    model::{Action, Macro, MacroEvent, Repeat},
    protocol::{MACRO_CAPACITY, MAX_DELAY_MS, macro_size},
    recorder::Recorder,
};

use super::Redragon;
use crate::ui::{
    theme,
    widgets::{button, choice, column, heading, hint, options, primary, row},
};

const DEFAULT_DELAY_MS: u32 = 20;

impl Redragon {
    fn current_macro(&self) -> Option<&Macro> {
        let id = self.selected_macro?;
        self.settings().macros.iter().find(|m| m.id == id)
    }

    /// Edits the selected macro, if any.
    pub fn edit_macro(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Macro)) {
        let id = self.selected_macro;
        if let Some(mac) = self
            .settings_mut()
            .macros
            .iter_mut()
            .find(|m| Some(m.id) == id)
        {
            f(mac);
            self.changed(cx);
        }
    }

    pub fn select_macro(&mut self, id: Option<u32>, cx: &mut Context<Self>) {
        self.stop_recording(cx);
        self.selected_macro = id;
        self.selected_event = None;
        let (name, count) = match self.current_macro() {
            Some(m) => (
                m.name.clone(),
                match m.repeat {
                    Repeat::Times(n) => n,
                    _ => 1,
                },
            ),
            None => (String::new(), 1),
        };
        self.macro_name.update(cx, |i, cx| i.set_text(name, cx));
        self.macro_count
            .update(cx, |i, cx| i.set_text(count.to_string(), cx));
        cx.notify();
    }

    fn add_macro(&mut self, mut mac: Macro, cx: &mut Context<Self>) {
        let id = self.settings().next_macro_id();
        mac.id = id;
        if mac.name.trim().is_empty() {
            mac.name = format!("Macro {id}");
        }
        self.settings_mut().macros.push(mac);
        self.changed(cx);
        self.select_macro(Some(id), cx);
    }

    fn delete_macro(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_macro else {
            return;
        };
        let settings = self.settings_mut();
        settings.macros.retain(|m| m.id != id);
        for profile in settings.profiles.iter_mut() {
            profile
                .keys
                .retain(|_, action| *action != Action::Macro(id));
        }
        self.changed(cx);
        let next = self.settings().macros.first().map(|m| m.id);
        self.select_macro(next, cx);
    }

    fn select_event(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.selected_event = index;
        let delay = index
            .and_then(|i| self.current_macro()?.events.get(i))
            .map(|e| e.delay_ms.to_string())
            .unwrap_or_default();
        self.event_delay.update(cx, |i, cx| i.set_text(delay, cx));
        cx.notify();
    }

    /// Adds a press and release after the selected event, or at the end.
    fn insert_key(&mut self, hid: u8, cx: &mut Context<Self>) {
        let Some(len) = self.current_macro().map(|m| m.events.len()) else {
            return;
        };
        let at = self.selected_event.map_or(len, |i| (i + 1).min(len));
        self.edit_macro(cx, |m| {
            let events = [true, false].map(|down| MacroEvent {
                hid,
                down,
                delay_ms: DEFAULT_DELAY_MS,
            });
            let after: Vec<_> = m.events.iter().skip(at).copied().collect();
            m.events.truncate(at);
            m.events.extend(events);
            m.events.extend(after);
        });
        if self.selected_event.is_some() {
            self.select_event(Some(at + 1), cx);
        }
    }

    fn move_event(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(from) = self.selected_event else {
            return;
        };
        let to = if forward {
            from + 1
        } else {
            from.wrapping_sub(1)
        };
        if self.current_macro().is_some_and(|m| to < m.events.len()) {
            self.edit_macro(cx, |m| {
                if let Ok([a, b]) = m.events.get_disjoint_mut([from, to]) {
                    std::mem::swap(a, b);
                }
            });
            self.select_event(Some(to), cx);
        }
    }

    fn start_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match Recorder::start(self.board) {
            Ok(recorder) => {
                self.recorder = Some(recorder);
                // It hears the keyboard itself, so it would also record what is
                // typed into other windows, and that ends up in a file.
                let focus = cx.observe_window_activation(window, |this, window, cx| {
                    if !window.is_window_active() {
                        this.stop_recording(cx);
                    }
                });
                self.recorder_focus = Some(focus);
                self.select_event(None, cx);
                self.start_live_updates(cx);
            }
            Err(e) => self.fail(&e, cx),
        }
    }

    pub fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if self.recorder.is_some() {
            self.poll_recorder(cx);
            self.recorder = None;
            self.recorder_focus = None;
            cx.notify();
        }
    }

    pub fn poll_recorder(&mut self, cx: &mut Context<Self>) {
        let Some(recorder) = &self.recorder else {
            return;
        };
        let events = recorder.events(self.fixed_delay.then_some(DEFAULT_DELAY_MS));
        if !events.is_empty() && self.current_macro().is_some_and(|m| m.events != events) {
            // The selection was for the events being replaced.
            self.select_event(None, cx);
            self.edit_macro(cx, |m| m.events = events);
        }
    }

    fn import_macros(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            this.update(cx, |this, cx| {
                for path in paths {
                    match read_mck(&path) {
                        Ok(mac) => this.add_macro(mac, cx),
                        Err(e) => return this.fail(&e, cx),
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn export_macro(&mut self, cx: &mut Context<Self>) {
        let Some(mac) = self.current_macro() else {
            return;
        };
        let data = match mck::encode(mac) {
            Ok(data) => data,
            Err(e) => return self.fail(&e, cx),
        };
        let name = format!("{}.mck", mac.name.replace('/', "-"));
        self.save_as(name, cx, move |path| {
            std::fs::write(path, data).with_context(|| format!("cannot write {}", path.display()))
        });
    }

    /// Asks where to save, then runs `write`.
    pub fn save_as(
        &mut self,
        name: String,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Path) -> Result<()> + 'static,
    ) {
        let home = std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from);
        let path = cx.prompt_for_new_path(&home, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let result = write(&path);
            this.update(cx, |this, cx| match result {
                Ok(()) => this.succeed(format!("Saved {}", path.display()), cx),
                Err(e) => this.fail(&e, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn render_macros(&self, cx: &mut Context<Self>) -> Div {
        let list = column()
            .flex_none()
            .w(px(190.))
            .child(
                row()
                    .child(
                        button("new-macro", "New").on_click(cx.listener(|this, _, _, cx| {
                            this.add_macro(
                                Macro {
                                    id: 0,
                                    name: String::new(),
                                    repeat: Repeat::Times(1),
                                    events: Vec::new(),
                                },
                                cx,
                            );
                        })),
                    )
                    .child(
                        button("import-macro", "Import .mck")
                            .on_click(cx.listener(|this, _, _, cx| this.import_macros(cx))),
                    ),
            )
            .child(
                options(
                    "macro-item",
                    self.settings()
                        .macros
                        .iter()
                        .map(|m| (m.name.clone(), m.id)),
                    |id| self.selected_macro == Some(*id),
                    cx,
                    |this, id, cx| this.select_macro(Some(id), cx),
                )
                .flex_col()
                .items_stretch(),
            );

        let editor = match self.current_macro() {
            None => hint("Create a macro, or import one saved by the Windows program."),
            Some(mac) => self.render_macro_editor(mac, cx),
        };
        div()
            .flex()
            .gap_6()
            .child(list)
            .child(editor.flex_1().min_w_0())
    }

    fn render_macro_editor(&self, mac: &Macro, cx: &mut Context<Self>) -> Div {
        let recording = self.recorder.is_some();
        let used = macro_size(mac) - 2;
        let capacity = MACRO_CAPACITY - 2;

        let header = row()
            .child(div().w(px(220.)).child(self.macro_name.clone()))
            .child(
                button("export-macro", "Export .mck")
                    .on_click(cx.listener(|this, _, _, cx| this.export_macro(cx))),
            )
            .child(
                button("delete-macro", "Delete")
                    .on_click(cx.listener(|this, _, _, cx| this.delete_macro(cx))),
            );

        let times = matches!(mac.repeat, Repeat::Times(_));
        let repeat = column().child(heading("When the key is pressed")).child(
            row()
                .child(
                    choice("times", "Play a number of times", times).on_click(cx.listener(
                        |this, _, _, cx| {
                            let count = this.typed_count(cx);
                            this.edit_macro(cx, |m| m.repeat = Repeat::Times(count));
                        },
                    )),
                )
                .when(times, |s| {
                    s.child(div().w(px(70.)).child(self.macro_count.clone()))
                })
                .child(
                    choice(
                        "until-release",
                        "Repeat until released",
                        mac.repeat == Repeat::UntilRelease,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.edit_macro(cx, |m| m.repeat = Repeat::UntilRelease);
                    })),
                )
                .child(
                    choice(
                        "until-any",
                        "Repeat until any key is pressed",
                        mac.repeat == Repeat::UntilAnyKey,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.edit_macro(cx, |m| m.repeat = Repeat::UntilAnyKey);
                    })),
                ),
        );

        let record = row()
            .child(if recording {
                primary("stop", "■ Stop recording")
                    .on_click(cx.listener(|this, _, _, cx| this.stop_recording(cx)))
            } else {
                button("record", "● Record").on_click(cx.listener(|this, _, window, cx| {
                    // Keep the recorded keys out of any focused text field.
                    window.blur(cx);
                    this.start_recording(window, cx);
                }))
            })
            .child(
                choice("fixed", "Ignore my timing", self.fixed_delay).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.fixed_delay = !this.fixed_delay;
                        cx.notify();
                    },
                )),
            )
            .child(
                button("clear-events", "Clear").on_click(cx.listener(|this, _, _, cx| {
                    this.stop_recording(cx);
                    this.select_event(None, cx);
                    this.edit_macro(cx, |m| m.events.clear());
                })),
            )
            .child(
                div()
                    .text_color(rgb(if used > capacity {
                        theme::WARN
                    } else {
                        theme::DIM
                    }))
                    .child(format!("{used} of {capacity} bytes used")),
            );

        let events = row()
            .gap_1()
            .children(mac.events.iter().enumerate().map(|(i, e)| {
                let arrow = if e.down { "↓" } else { "↑" };
                choice(
                    ("event", i),
                    format!("{arrow} {}  {} ms", hid_name(e.hid), e.delay_ms),
                    self.selected_event == Some(i),
                )
                .px_2()
                .text_size(px(12.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = (this.selected_event != Some(i)).then_some(i);
                    this.select_event(next, cx);
                }))
            }));

        let event_tools = self.selected_event.map(|_| {
            row()
                .child(hint("Pause after it (ms)"))
                .child(div().w(px(80.)).child(self.event_delay.clone()))
                .child(
                    button("earlier", "← Earlier")
                        .on_click(cx.listener(|this, _, _, cx| this.move_event(false, cx))),
                )
                .child(
                    button("later", "Later →")
                        .on_click(cx.listener(|this, _, _, cx| this.move_event(true, cx))),
                )
                .child(
                    button("flip", "Press / release").on_click(cx.listener(|this, _, _, cx| {
                        let Some(i) = this.selected_event else {
                            return;
                        };
                        this.edit_macro(cx, |m| {
                            if let Some(event) = m.events.get_mut(i) {
                                event.down = !event.down;
                            }
                        });
                    })),
                )
                .child(
                    button("remove", "Remove").on_click(cx.listener(|this, _, _, cx| {
                        let Some(i) = this.selected_event else {
                            return;
                        };
                        this.edit_macro(cx, |m| {
                            let mut at = 0..;
                            m.events.retain(|_| at.next() != Some(i));
                        });
                        this.select_event(None, cx);
                    })),
                )
        });

        let insert =
            column()
                .child(heading("Insert a key press"))
                .child(
                    row().gap_1().children(
                        [MOUSE_LEFT, MOUSE_RIGHT, MOUSE_MIDDLE]
                            .into_iter()
                            .map(|hid| {
                                button(("hid", usize::from(hid)), hid_name(hid)).on_click(
                                    cx.listener(move |this, _, _, cx| this.insert_key(hid, cx)),
                                )
                            }),
                    ),
                )
                .child(self.key_grid(cx, Self::insert_key));

        column()
            .gap_4()
            .child(header)
            .child(repeat)
            .child(record)
            .child(events)
            .children(event_tools)
            .when(!recording, |s| s.child(insert))
    }

    pub fn typed_count(&self, cx: &Context<Self>) -> u16 {
        let typed = self.macro_count.read(cx).text().trim().parse();
        typed.unwrap_or(1).max(1)
    }

    pub fn typed_delay(&self, cx: &Context<Self>) -> Option<u32> {
        let typed: u32 = self.event_delay.read(cx).text().trim().parse().ok()?;
        Some(typed.min(MAX_DELAY_MS))
    }
}

fn read_mck(path: &Path) -> Result<Macro> {
    let data = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut mac = mck::decode(&data).with_context(|| format!("{}", path.display()))?;
    if mac.name.is_empty()
        && let Some(stem) = path.file_stem()
    {
        mac.name = stem.to_string_lossy().into_owned();
    }
    Ok(mac)
}
