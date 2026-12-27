mod view;

use anyhow::Result;
use fortrek::{
    device::{self, Presence},
    keys::parse_chord,
    model::{Action, Config, FIRE_MS, Macro, Profile, Repeat, Rgb, Stage},
    protocol,
    service::Service,
    store,
};
use gpui::{AnyView, App, Context, Entity, Subscription, Task, prelude::*};

use super::{Device, Family, Peripheral};
use crate::{
    shell::Shell,
    ui::{
        color_picker::{ColorPicker, Picked},
        input::{Changed, TextInput},
        page::{Profiles, Status, save_soon, watch_devices},
        widgets::Drag,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Buttons,
    Dpi,
    Light,
    Macros,
}

struct Fortrek {
    config: Config,
    /// Whether there is a configuration file, or something to write to it.
    saved: bool,
    presence: Presence,
    status: Status,
    busy: bool,
    /// Edited since the last time it was applied.
    edited: bool,
    save: Option<Task<()>>,
    confirm_delete: bool,
    /// What is on the mouse, as far as is known.
    applied: (Profile, Vec<Macro>),
    /// Carries out shortcuts, media keys and macros.
    service: Option<Service>,
    /// Why it last could not be started, to say so only once.
    service_error: Option<String>,

    tab: Tab,
    drag: Drag,
    /// Button, stage and macro being edited.
    button: usize,
    stage: usize,
    /// Whether a picked colour goes to all stages, or just to `stage`.
    paint_all: bool,
    macro_id: Option<u32>,

    profile_name: Entity<TextInput>,
    keys: Entity<TextInput>,
    picker: Entity<ColorPicker>,
    macro_name: Entity<TextInput>,
    macro_steps: Entity<TextInput>,
    macro_times: Entity<TextInput>,
}

fn one_color(profile: &Profile) -> bool {
    let stages = &profile.stages;
    let first = stages.first().map(|s| s.color);
    stages.iter().all(|s| Some(s.color) == first)
}

impl Fortrek {
    fn new(cx: &mut Context<Self>) -> Self {
        let (config, saved, status) = match store::load() {
            Ok(Some(config)) => (config, true, Status::info("Ready")),
            Ok(None) => (Config::default(), false, Status::info("Ready")),
            Err(e) => (Config::default(), false, Status::error(&e)),
        };
        let picker = cx.new(ColorPicker::new);
        let mut input = |placeholder| cx.new(|cx| TextInput::new(placeholder, cx));
        let mut this = Self {
            applied: (config.profile().clone(), config.macros.clone()),
            saved,
            presence: Presence::Missing,
            status,
            busy: false,
            edited: false,
            save: None,
            confirm_delete: false,
            service: None,
            service_error: None,
            tab: Tab::Buttons,
            drag: Drag::default(),
            button: 0,
            stage: config.profile().stage,
            paint_all: one_color(config.profile()),
            macro_id: config.macros.first().map(|m| m.id),
            profile_name: input("Profile name"),
            keys: input("ctrl+c"),
            picker,
            macro_name: input("Macro name"),
            macro_steps: input("ctrl+c 50ms ctrl+v"),
            macro_times: input("1"),
            config,
        };
        this.sync_inputs(cx);

        cx.subscribe(&this.profile_name, |this, input, _: &Changed, cx| {
            this.config.profile_mut().name = input.read(cx).text().to_owned();
            this.save_soon(cx);
        })
        .detach();
        cx.subscribe(&this.keys, |this, input, _: &Changed, cx| {
            let keys = input.read(cx).text().trim().to_owned();
            if parse_chord(&keys).is_ok() {
                this.assign(Action::Keys(keys), cx);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&this.picker, |this, _, Picked(color), cx| {
            this.paint(*color, cx);
        })
        .detach();
        cx.subscribe(&this.macro_name, |this, input, _: &Changed, cx| {
            let name = input.read(cx).text().to_owned();
            this.edit_macro(cx, |m| m.name = name);
        })
        .detach();
        cx.subscribe(&this.macro_steps, |this, input, _: &Changed, cx| {
            let steps = input.read(cx).text().to_owned();
            this.edit_macro(cx, |m| m.steps = steps);
        })
        .detach();
        cx.subscribe(&this.macro_times, |this, _, _: &Changed, cx| {
            let repeat = this.typed_times(cx);
            this.edit_macro(cx, |m| m.repeat = repeat);
        })
        .detach();
        cx.on_app_quit(|this, _| {
            this.write_pending();
            async {}
        })
        .detach();

        watch_devices(cx, device::presence, Self::set_presence);
        this
    }

    // ------------------------------------------------------------ state

    fn macros(&self) -> &[Macro] {
        &self.config.macros
    }

    fn current_macro(&self) -> Option<&Macro> {
        self.macros().iter().find(|m| Some(m.id) == self.macro_id)
    }

    /// Changes the profile, which then is no longer what the mouse has.
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Profile)) {
        f(self.config.profile_mut());
        self.config.sanitize();
        self.edited = true;
        self.save_soon(cx);
    }

    /// Changes the stage being edited.
    fn edit_stage(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Stage)) {
        let stage = self.stage;
        self.edit(cx, |p| {
            if let Some(stage) = p.stages.get_mut(stage) {
                f(stage);
            }
        });
    }

    fn assign(&mut self, action: Action, cx: &mut Context<Self>) {
        let button = self.button;
        self.edit(cx, |p| {
            if let Some(slot) = p.buttons.get_mut(button) {
                *slot = action;
            }
        });
    }

    fn paint(&mut self, color: Rgb, cx: &mut Context<Self>) {
        let only = (!self.paint_all).then_some(self.stage);
        self.edit(cx, |p| {
            for (i, stage) in p.stages.iter_mut().enumerate() {
                if only.is_none_or(|only| only == i) {
                    stage.color = color;
                }
            }
        });
    }

    fn edit_macro(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Macro)) {
        let id = self.macro_id;
        if let Some(m) = self.config.macros.iter_mut().find(|m| Some(m.id) == id) {
            f(m);
            self.edited = true;
            self.save_soon(cx);
        }
    }

    fn typed_times(&self, cx: &Context<Self>) -> Repeat {
        let times = self.macro_times.read(cx).text().trim().parse().unwrap_or(1);
        Repeat::Times(times.max(1))
    }

    /// Fills the inputs from what is selected.
    fn sync_inputs(&mut self, cx: &mut Context<Self>) {
        self.confirm_delete = false;
        let profile = self.config.profile();
        let color = profile.stages.get(self.stage).map(|s| s.color);
        let keys = match profile.buttons.get(self.button) {
            Some(Action::Keys(keys)) => keys.clone(),
            _ => String::new(),
        };
        let (name, steps, times) = match self.current_macro() {
            Some(m) => {
                let times = match m.repeat {
                    Repeat::Times(n) => n.to_string(),
                    _ => String::new(),
                };
                (m.name.clone(), m.steps.clone(), times)
            }
            None => Default::default(),
        };
        for (input, text) in [
            (&self.profile_name, profile.name.clone()),
            (&self.keys, keys),
            (&self.macro_name, name),
            (&self.macro_steps, steps),
            (&self.macro_times, times),
        ] {
            input.update(cx, |input, cx| input.set_text(text, cx));
        }
        if let Some(color) = color {
            self.picker.update(cx, |p, cx| p.set_color(color, cx));
        }
        cx.notify();
    }

    /// Selects what the active profile starts with, and shows it.
    fn show_profile(&mut self, cx: &mut Context<Self>) {
        self.stage = self.config.profile().stage;
        self.paint_all = one_color(self.config.profile());
        self.sync_inputs(cx);
    }

    fn add_profile(&mut self, profile: Profile, cx: &mut Context<Self>) {
        self.config.profiles.push(profile);
        self.switch_profile(self.config.profiles.last_index(), cx);
    }

    fn select_macro(&mut self, id: Option<u32>, cx: &mut Context<Self>) {
        self.macro_id = id;
        self.sync_inputs(cx);
    }

    fn add_macro(&mut self, cx: &mut Context<Self>) {
        let id = self.config.next_macro_id();
        self.config.macros.push(Macro {
            id,
            name: format!("Macro {id}"),
            steps: String::new(),
            repeat: Repeat::Times(1),
        });
        self.select_macro(Some(id), cx);
        self.save_soon(cx);
    }

    /// Buttons that used the macro are turned off.
    fn delete_macro(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.macro_id else { return };
        self.config.macros.retain(|m| m.id != id);
        let buttons = self.config.profiles.iter_mut().flat_map(|p| &mut p.buttons);
        for action in buttons.filter(|a| **a == Action::Macro(id)) {
            *action = Action::Off;
            self.edited = true;
        }
        self.select_macro(self.macros().first().map(|m| m.id), cx);
        self.save_soon(cx);
    }

    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.saved = true;
        self.save = Some(save_soon(cx, |this, cx| {
            this.save = None;
            if let Err(e) = store::save(&this.config) {
                this.fail(&e, cx);
            }
        }));
        cx.notify();
    }

    /// Writes a save that is still waiting for its timer.
    fn write_pending(&mut self) {
        if self.save.take().is_some()
            && let Err(e) = store::save(&self.config)
        {
            eprintln!("{e:#}");
        }
    }

    fn say(&mut self, status: Status, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    fn fail(&mut self, error: &anyhow::Error, cx: &mut Context<Self>) {
        self.say(Status::error(error), cx);
    }

    // ------------------------------------------------------------ device

    fn set_presence(&mut self, presence: Presence, cx: &mut Context<Self>) {
        if presence != self.presence {
            self.presence = presence;
            cx.notify();
        }
        let failure = self.service.as_ref().and_then(Service::failure);
        if failure.is_some() {
            self.service = None;
        }
        if presence != Presence::Ready || self.busy || !self.saved || self.service.is_some() {
            return;
        }
        // Also after a failure: a mouse that is plugged in again quickly, or comes
        // back from suspend, may never have been seen missing.
        match (self.start_service(), failure) {
            (Ok(()), None) => self.service_error = None,
            (Ok(()), Some(error)) => {
                let text = format!("Shortcuts and macros were restarted: {error}");
                self.say(Status::info(text), cx);
            }
            (Err(e), _) => {
                let text = format!("{e:#}");
                if self.service_error.as_ref() != Some(&text) {
                    self.fail(&e, cx);
                    self.service_error = Some(text);
                }
            }
        }
    }

    /// Listens to the mouse, if what is on it needs that.
    fn start_service(&mut self) -> Result<()> {
        self.service = None;
        let (profile, macros) = &self.applied;
        if profile.needs_service() {
            self.service = Some(Service::start(profile, macros)?);
        }
        Ok(())
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (profile, macros) = (self.config.profile().clone(), self.config.macros.clone());
        if let Err(e) = profile.check(&macros) {
            return self.fail(&e, cx);
        }
        let reports = match protocol::encode(&profile) {
            Ok(reports) => reports,
            Err(e) => return self.fail(&e, cx),
        };
        self.busy = true;
        self.edited = false;
        self.service = None;
        self.say(Status::info("Writing to the mouse…"), cx);
        cx.spawn(async move |this, cx| {
            let work = async move { device::send(&device::open()?, &reports) };
            let result = cx.background_executor().spawn(work).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                if result.is_ok() {
                    this.applied = (profile, macros);
                } else {
                    this.edited = true;
                }
                match result.and_then(|()| this.start_service()) {
                    Ok(()) => this.say(Status::ok("Sent to the mouse"), cx),
                    Err(e) => this.fail(&e, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Writes the colours and nothing else.
    fn apply_colors(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.say(Status::info("Writing the colours to the mouse…"), cx);
        let stages = self.config.profile().stages;
        let reports = protocol::encode_colors(self.config.profile());
        cx.spawn(async move |this, cx| {
            let work = async move { device::send(&device::open()?, &reports) };
            let result = cx.background_executor().spawn(work).await;
            this.update(cx, |this, cx| {
                this.busy = false;
                if let Err(e) = result {
                    return this.fail(&e, cx);
                }
                let (applied, macros) = &mut this.applied;
                for (to, from) in applied.stages.iter_mut().zip(&stages) {
                    to.color = from.color;
                }
                // Other changes may still be waiting for a full apply.
                if applied == this.config.profile() && *macros == this.config.macros {
                    this.edited = false;
                }
                this.say(Status::ok("Colours sent to the mouse"), cx);
            })
            .ok();
        })
        .detach();
    }

    fn set_fire(&mut self, x: f32, cx: &mut Context<Self>) {
        let (min, max) = (f32::from(*FIRE_MS.start()), f32::from(*FIRE_MS.end()));
        self.edit(cx, |p| p.fire_ms = (min + x * (max - min)).round() as u16);
    }
}

impl Profiles for Fortrek {
    fn profile_names(&self) -> Vec<String> {
        let profiles = self.config.profiles.iter();
        profiles.map(|p| p.name.clone()).collect()
    }

    fn active_profile(&self) -> usize {
        self.config.active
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
        self.config.active = index;
        self.edited = true;
        self.show_profile(cx);
        self.save_soon(cx);
    }

    fn new_profile(&mut self, name: String, cx: &mut Context<Self>) {
        self.add_profile(Profile::new(name), cx);
    }

    fn duplicate_profile(&mut self, cx: &mut Context<Self>) {
        let mut copy = self.config.profile().clone();
        copy.name.push_str(" copy");
        self.add_profile(copy, cx);
    }

    fn reset_profile(&mut self, cx: &mut Context<Self>) {
        let name = self.config.profile().name.clone();
        self.edit(cx, |p| *p = Profile::new(name));
        self.show_profile(cx);
        self.say(
            Status::ok("Profile reset. Apply it to change the mouse."),
            cx,
        );
    }

    fn delete_profile(&mut self, cx: &mut Context<Self>) {
        self.config.profiles.remove(self.config.active);
        self.config.sanitize();
        self.switch_profile(self.config.active, cx);
    }
}

pub const FAMILY: Family = Family {
    id: "fortrek",
    udev_rule: fortrek::UDEV_RULE,
    open: |cx| Box::new(cx.new(Fortrek::new)),
};

impl Peripheral for Entity<Fortrek> {
    fn devices(&self, cx: &App) -> Vec<Device> {
        let this = self.read(cx);
        let connected = this.presence != Presence::Missing;
        let device = Device {
            id: "m5-pro",
            name: fortrek::NAME,
            connected,
            selected: true,
        };
        (connected || this.saved)
            .then_some(device)
            .into_iter()
            .collect()
    }

    fn select(&self, _: &str, _: &mut App) {}

    fn view(&self) -> AnyView {
        self.clone().into()
    }

    fn watch(&self, cx: &mut Context<Shell>) -> Subscription {
        cx.observe(self, Shell::peripheral_changed)
    }

    // Shortcuts and macros go on working while another device is on screen.
    fn hidden(&self, _: &mut App) {}

    fn flush(&self, cx: &mut App) {
        self.update(cx, |this, _| {
            this.write_pending();
            this.service = None;
        });
    }
}
