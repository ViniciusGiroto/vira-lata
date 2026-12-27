mod animation;
mod keyboard;
mod keys;
mod lighting;
mod macros;
mod music;

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use anyhow::Result;
use common::color::Rgb;
use gpui::{
    AnyView, App, Context, Div, Entity, PathPromptOptions, SharedString, Subscription, Task,
    Window, div, prelude::*,
};
use redragon::{
    boards::{BOARDS, Board},
    device::{self, Presence, Snapshot},
    model::{Config, Lighting, Profile, Repeat, Settings},
    music::{Effect, Player},
    protocol,
    recorder::Recorder,
    store,
};

use super::{Device, Family, Peripheral, permission_help};
use crate::{
    shell::Shell,
    ui::{
        color_picker::{ColorPicker, Picked},
        input::{Changed, TextInput},
        page::{Footer, Profiles, Status, footer, page, save_soon, sidebar, watch_devices},
        widgets::{button, heading, options, row},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Lighting,
    Keys,
    Macros,
    Animation,
    Music,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyTab {
    Key,
    Media,
    Macro,
    Extra,
}

/// Counts edits, to know whether some are not on the keyboard yet.
#[derive(Clone, Copy, Default)]
struct Changes {
    made: u64,
    applied: u64,
}

struct Redragon {
    config: Config,
    /// Keyboard being edited. Its settings always exist in `config`.
    board: &'static Board,
    /// Keyboards without saved settings, which start from what the device has.
    fresh: BTreeSet<&'static str>,
    /// Supported keyboards that are plugged in.
    connected: Vec<(&'static Board, Presence)>,
    scanned: bool,
    status: Status,
    busy: bool,
    changes: BTreeMap<&'static str, Changes>,
    save: Option<Task<()>>,
    confirm_delete: bool,

    tab: Tab,
    picker: Entity<ColorPicker>,
    profile_name: Entity<TextInput>,

    selected_key: Option<usize>,
    key_tab: KeyTab,
    mods: u8,

    selected_macro: Option<u32>,
    selected_event: Option<usize>,
    macro_name: Entity<TextInput>,
    macro_count: Entity<TextInput>,
    event_delay: Entity<TextInput>,
    fixed_delay: bool,
    recorder: Option<Recorder>,
    /// Stands in for a keyboard without settings.
    defaults: Settings,
    /// Ends the recording when the window loses the focus.
    recorder_focus: Option<Subscription>,

    music: Option<Player>,
    music_effect: Effect,
    music_color: Option<Rgb>,
    music_brightness: u8,
    music_frame: Vec<Rgb>,
    music_error: Option<String>,
    live: Option<Task<()>>,
}

impl Redragon {
    fn new(cx: &mut Context<Self>) -> Self {
        let (mut config, readable, status) = match store::load() {
            Ok(config) => (config.unwrap_or_default(), true, Status::info("Ready")),
            Err(e) => (Config::default(), false, Status::error(&e)),
        };
        let board = config.active_board();
        let mut fresh = BTreeSet::new();
        if readable && !config.keyboards.contains_key(board.id) {
            fresh.insert(board.id);
        }
        config.settings(board);
        let picker = cx.new(ColorPicker::new);
        let mut input = |placeholder| cx.new(|cx| TextInput::new(placeholder, cx));
        let mut this = Self {
            config,
            board,
            fresh,
            connected: Vec::new(),
            scanned: false,
            status,
            busy: false,
            changes: BTreeMap::new(),
            save: None,
            confirm_delete: false,
            tab: Tab::Lighting,
            picker,
            profile_name: input("Profile name"),
            selected_key: None,
            key_tab: KeyTab::Key,
            mods: 0,
            selected_macro: None,
            selected_event: None,
            macro_name: input("Macro name"),
            macro_count: input("1"),
            event_delay: input("ms"),
            fixed_delay: false,
            recorder: None,
            defaults: Settings::new(board),
            recorder_focus: None,
            music: None,
            music_effect: Effect::Bars,
            music_color: None,
            music_brightness: 4,
            music_frame: Vec::new(),
            music_error: None,
            live: None,
        };
        this.show_board(cx);

        cx.subscribe(&this.picker, |this, _, Picked(color), cx| {
            this.use_color(*color, cx);
        })
        .detach();
        cx.subscribe(&this.profile_name, |this, input, _: &Changed, cx| {
            this.profile_mut().name = input.read(cx).text().to_owned();
            this.save_soon(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(&this.macro_name, |this, input, _: &Changed, cx| {
            let name = input.read(cx).text().to_owned();
            this.edit_macro(cx, |m| m.name = name);
        })
        .detach();
        cx.subscribe(&this.macro_count, |this, _, _: &Changed, cx| {
            let count = this.typed_count(cx);
            this.edit_macro(cx, |m| m.repeat = Repeat::Times(count));
        })
        .detach();
        cx.subscribe(&this.event_delay, |this, _, _: &Changed, cx| {
            if let (Some(delay), Some(i)) = (this.typed_delay(cx), this.selected_event) {
                this.edit_macro(cx, |m| {
                    if let Some(event) = m.events.get_mut(i) {
                        event.delay_ms = delay;
                    }
                });
            }
        })
        .detach();
        cx.on_app_quit(|this, _| {
            this.flush();
            async {}
        })
        .detach();

        watch_devices(cx, device::scan, Self::set_connected);
        this
    }

    // ------------------------------------------------------------ state

    fn settings(&self) -> &Settings {
        let saved = self.config.keyboards.get(self.board.id);
        saved.unwrap_or(&self.defaults)
    }

    fn settings_mut(&mut self) -> &mut Settings {
        self.config.settings(self.board)
    }

    fn presence(&self) -> Presence {
        let found = self.connected.iter().find(|(b, _)| b.id == self.board.id);
        found.map_or(Presence::Missing, |(_, presence)| *presence)
    }

    fn changes(&mut self) -> &mut Changes {
        self.changes.entry(self.board.id).or_default()
    }

    /// Switches the window to another keyboard. Every keyboard has its own
    /// profiles, macros and animation.
    fn select_board(&mut self, board: &'static Board, cx: &mut Context<Self>) {
        if self.busy || board.id == self.board.id {
            return;
        }
        self.stop_music(cx);
        self.stop_recording(cx);
        if !self.config.keyboards.contains_key(board.id) {
            self.fresh.insert(board.id);
        }
        self.board = board;
        self.defaults = Settings::new(board);
        self.config.active = board.id.into();
        self.config.settings(board);
        self.selected_key = None;
        self.show_board(cx);
        self.queue_save(cx);
        self.read_if_fresh(cx);
        cx.notify();
    }

    /// Fills the inputs from the current keyboard's settings.
    fn show_board(&mut self, cx: &mut Context<Self>) {
        let first = self.settings().macros.first().map(|m| m.id);
        self.select_macro(first, cx);
        self.sync_profile(cx);
    }

    fn profile(&self) -> &Profile {
        let settings = self.settings();
        settings.profiles.get_or_first(settings.active)
    }

    fn profile_mut(&mut self) -> &mut Profile {
        let settings = self.settings_mut();
        settings.profiles.get_or_first_mut(settings.active)
    }

    /// Call after every change that affects what should be on the keyboard.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.changes().made += 1;
        self.save_soon(cx);
        cx.notify();
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.fresh.remove(self.board.id);
        self.queue_save(cx);
    }

    /// The configuration without settings that are only placeholders.
    fn config_to_save(&self) -> Config {
        let mut config = self.config.clone();
        config
            .keyboards
            .retain(|id, _| !self.fresh.contains(id.as_str()));
        config
    }

    fn queue_save(&mut self, cx: &mut Context<Self>) {
        self.save = Some(save_soon(cx, |this, cx| {
            this.save = None;
            if let Err(e) = store::save(&this.config_to_save()) {
                this.fail(&e, cx);
            }
        }));
    }

    /// Writes a save that is still waiting for its timer.
    fn flush(&mut self) {
        if self.save.take().is_some()
            && let Err(e) = store::save(&self.config_to_save())
        {
            eprintln!("{e:#}");
        }
    }

    fn fail(&mut self, error: &anyhow::Error, cx: &mut Context<Self>) {
        self.status = Status::error(error);
        cx.notify();
    }

    fn succeed(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Status::ok(text);
        cx.notify();
    }

    fn sync_profile(&mut self, cx: &mut Context<Self>) {
        self.confirm_delete = false;
        let name = self.profile().name.clone();
        self.profile_name.update(cx, |i, cx| i.set_text(name, cx));
        self.sync_picker(cx);
    }

    fn add_profile(&mut self, profile: Profile, cx: &mut Context<Self>) {
        self.settings_mut().profiles.push(profile);
        self.switch_profile(self.settings().profiles.last_index(), cx);
    }

    fn import_profile(&mut self, cx: &mut Context<Self>) {
        let board = self.board;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            this.update(cx, |this, cx| {
                if this.board.id != board.id {
                    return; // another keyboard was selected meanwhile
                }

                match store::import_profile(path, board, this.settings_mut()) {
                    Ok(()) => this.switch_profile(this.settings().profiles.last_index(), cx),
                    Err(e) => this.fail(&e, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn export_profile(&mut self, cx: &mut Context<Self>) {
        let board = self.board;
        let settings = self.settings().clone();
        let name = format!("{}.json", self.profile().name.replace('/', "-"));
        self.save_as(name, cx, move |path| {
            store::export_profile(path, board, &settings, settings.active)
        });
    }

    // ------------------------------------------------------------ device

    fn set_connected(
        &mut self,
        connected: Vec<(&'static Board, Presence)>,
        cx: &mut Context<Self>,
    ) {
        let same =
            |((a, x), (b, y)): (&(&Board, Presence), &(&Board, Presence))| a.id == b.id && x == y;
        let unchanged = self.connected.len() == connected.len()
            && self.connected.iter().zip(&connected).all(same);
        let first_scan = !std::mem::replace(&mut self.scanned, true);
        if unchanged {
            return;
        }
        self.connected = connected;
        // Open on a keyboard that is there, if the last one used is not.
        if first_scan
            && self.presence() == Presence::Missing
            && let Some((board, _)) = self.connected.first()
        {
            self.select_board(board, cx);
        }
        self.read_if_fresh(cx);
        cx.notify();
    }

    fn read_if_fresh(&mut self, cx: &mut Context<Self>) {
        if self.presence() == Presence::Ready && self.fresh.contains(self.board.id) {
            self.read_device(cx);
        }
    }

    /// Runs `work` off the UI thread; `done` gets its result back on it.
    fn device_task<R: Send + 'static>(
        &mut self,
        label: &'static str,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<R> + Send + 'static,
        done: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.stop_music(cx);
        self.stop_recording(cx);
        self.status = Status::info(label);
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(value) => done(this, value, cx),
                    Err(e) => this.fail(&e, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn read_device(&mut self, cx: &mut Context<Self>) {
        let board = self.board;
        let made = self.changes().made;
        self.device_task(
            "Reading the keyboard…",
            cx,
            move || store::read_with_backup(board),
            move |this, snapshot, cx| {
                // Do not overwrite an edit, or a profile selected in the meantime.
                if this.changes().made != made {
                    let text = "Not loaded, because the profile was changed meanwhile";
                    return this.fail(&anyhow::anyhow!(text), cx);
                }
                this.load_snapshot(&snapshot, cx);
                let changes = this.changes();
                changes.applied = changes.made;
                this.succeed("Loaded the keyboard's current settings", cx);
            },
        );
    }

    fn load_snapshot(&mut self, snapshot: &Snapshot, cx: &mut Context<Self>) {
        let board = self.board;
        let keys = protocol::decode_keys(board, &snapshot.keys);
        let profile = self.profile_mut();
        protocol::decode_profile(board, &snapshot.profile, &mut profile.lighting);
        profile.keys = keys;
        self.sync_profile(cx);
        self.changed(cx);
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let board = self.board;
        let made = self.changes().made;
        let profile = self.profile().clone();
        let macros = self.settings().macros.clone();
        self.device_task(
            "Writing to the keyboard…",
            cx,
            move || {
                store::read_with_backup(board)?;
                device::open(board)?.apply(&profile, &macros)
            },
            move |this, (), cx| {
                this.changes().applied = made;
                this.succeed("Saved on the keyboard", cx);
            },
        );
    }

    /// Refreshes the screen while music or a recording is running.
    fn start_live_updates(&mut self, cx: &mut Context<Self>) {
        self.live = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let running = this.update(cx, |this, cx| {
                    this.poll_music(cx);
                    this.poll_recorder(cx);
                    this.music.is_some() || this.recorder.is_some()
                });
                if !matches!(running, Ok(true)) {
                    return;
                }
            }
        }));
    }

    // ------------------------------------------------------------ view

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        sidebar(self, cx).when(self.presence() == Presence::Ready, |s| {
            s.child(div().pt_3().child(heading("Settings on the keyboard")))
                .child(
                    button("read", "Load from keyboard")
                        .on_click(cx.listener(|this, _, _, cx| this.read_device(cx))),
                )
        })
    }
}

impl Render for Redragon {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            ("Lighting", Tab::Lighting),
            ("Keys", Tab::Keys),
            ("Macros", Tab::Macros),
            ("Animations", Tab::Animation),
            ("Music", Tab::Music),
        ];
        let tabs = options(
            "tab",
            tabs,
            |tab| *tab == self.tab,
            cx,
            |this, tab, cx| {
                this.stop_recording(cx);
                this.tab = tab;
                this.sync_picker(cx);
                cx.notify();
            },
        );
        let help = (self.presence() == Presence::NoPermission).then(|| {
            permission_help(
                &FAMILY,
                cx.listener(|this, _, _, cx| this.succeed("Command copied", cx)),
            )
        });
        let keyboard = (self.tab != Tab::Macros).then(|| self.render_keyboard(cx));
        let panel = match self.tab {
            Tab::Lighting => self.render_lighting(cx),
            Tab::Keys => self.render_keys(cx),
            Tab::Macros => self.render_macros(cx),
            Tab::Animation => self.render_animation(cx),
            Tab::Music => self.render_music(cx),
        };
        let changes = self.changes.get(self.board.id).copied().unwrap_or_default();
        let footer = footer(
            Footer {
                device: "keyboard",
                presence: self.presence(),
                busy: self.busy,
                status: &self.status,
                pending: changes.made != changes.applied,
            },
            cx,
            Self::apply,
        );
        let top = help.into_iter().chain([tabs]).chain(keyboard);
        page(self.render_sidebar(cx), top, panel, footer)
    }
}

impl Profiles for Redragon {
    fn profile_names(&self) -> Vec<String> {
        let profiles = self.settings().profiles.iter();
        profiles.map(|p| p.name.clone()).collect()
    }

    fn active_profile(&self) -> usize {
        self.settings().active
    }

    fn name_input(&self) -> &Entity<TextInput> {
        &self.profile_name
    }

    fn confirm_delete(&self) -> bool {
        self.confirm_delete
    }

    fn set_confirm_delete(&mut self, confirm: bool) {
        self.confirm_delete = confirm;
    }

    fn switch_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settings_mut().active = index;
        self.sync_profile(cx);
        self.changed(cx);
    }

    fn new_profile(&mut self, name: String, cx: &mut Context<Self>) {
        self.add_profile(Profile::new(name, self.board), cx);
    }

    fn duplicate_profile(&mut self, cx: &mut Context<Self>) {
        let mut copy = self.profile().clone();
        copy.name.push_str(" copy");
        self.add_profile(copy, cx);
    }

    fn reset_profile(&mut self, cx: &mut Context<Self>) {
        let board = self.board;
        let profile = self.profile_mut();
        profile.lighting = Lighting::new(board);
        profile.keys.clear();
        self.sync_profile(cx);
        self.changed(cx);
        self.succeed("Profile reset. Apply it to change the keyboard.", cx);
    }

    fn delete_profile(&mut self, cx: &mut Context<Self>) {
        let board = self.board;
        let settings = self.settings_mut();
        settings.profiles.remove(settings.active);
        settings.sanitize(board);
        self.switch_profile(self.settings().active, cx);
    }

    fn profile_tools(&self, cx: &Context<Self>) -> Option<Div> {
        let import = button("import", "Import")
            .on_click(cx.listener(|this, _, _, cx| this.import_profile(cx)));
        let export = button("export", "Export")
            .on_click(cx.listener(|this, _, _, cx| this.export_profile(cx)));
        Some(row().child(import).child(export))
    }
}

pub const FAMILY: Family = Family {
    id: "redragon",
    udev_rule: redragon::UDEV_RULE,
    open: |cx| Box::new(cx.new(Redragon::new)),
};

impl Peripheral for Entity<Redragon> {
    fn devices(&self, cx: &App) -> Vec<Device> {
        let this = self.read(cx);
        // Those plugged in, and those with settings to look at.
        BOARDS
            .iter()
            .filter_map(|board| {
                let connected = this.connected.iter().any(|(b, _)| b.id == board.id);
                (connected || this.config.keyboards.contains_key(board.id)).then(|| Device {
                    id: board.id,
                    name: board.name,
                    connected,
                    selected: board.id == this.board.id,
                })
            })
            .collect()
    }

    fn select(&self, id: &str, cx: &mut App) {
        if let Some(board) = redragon::boards::find(id) {
            self.update(cx, |this, cx| this.select_board(board, cx));
        }
    }

    fn view(&self) -> AnyView {
        self.clone().into()
    }

    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(self, Shell::peripheral_changed)
    }

    fn hidden(&self, cx: &mut App) {
        self.update(cx, |this, cx| this.stop_recording(cx));
    }

    fn flush(&self, cx: &mut App) {
        self.update(cx, |this, _| this.flush());
    }
}
