use gpui::{Context, Div, prelude::*};
use redragon::music::{EFFECTS, Options, Player};

use super::Redragon;
use crate::ui::widgets::{button, column, heading, hint, levels, options, primary, row, warning};

impl Redragon {
    fn music_options(&self) -> Options {
        Options {
            effect: self.music_effect,
            color: self.music_color,
            brightness: f32::from(self.music_brightness) / 4.0,
        }
    }

    pub fn push_music_options(&self) {
        if let Some(player) = &self.music {
            player.set_options(self.music_options());
        }
    }

    fn start_music(&mut self, cx: &mut Context<Self>) {
        match Player::music(self.board, self.music_options()) {
            Ok(player) => {
                self.music = Some(player);
                self.start_live_updates(cx);
            }
            Err(e) => self.fail(&e, cx),
        }
        cx.notify();
    }

    pub fn stop_music(&mut self, cx: &mut Context<Self>) {
        self.music = None;
        self.music_frame.clear();
        self.music_error = None;
        cx.notify();
    }

    pub fn poll_music(&mut self, cx: &mut Context<Self>) {
        let Some(player) = &self.music else {
            return;
        };
        let (frame, error, ended) = player.state();
        self.music_frame = frame;
        self.music_error = error;
        if ended {
            self.stop_music(cx);
            self.fail(&anyhow::anyhow!("audio capture ended unexpectedly"), cx);
        }
        cx.notify();
    }

    /// Starts and stops what the computer draws, and explains it.
    pub fn render_player(
        &self,
        running: bool,
        about: String,
        cx: &mut Context<Self>,
        start: fn(&mut Self, &mut Context<Self>),
    ) -> Div {
        let toggle = if running {
            button("stop", "■ Stop").on_click(cx.listener(|this, _, _, cx| this.stop_music(cx)))
        } else {
            primary("start", "▶ Start").on_click(cx.listener(move |this, _, _, cx| start(this, cx)))
        };
        let error = self.music_error.as_ref().filter(|_| running);
        column()
            .gap_4()
            .child(row().child(toggle).child(hint(format!(
                "{about}, while this window is open. Your saved lighting is not changed."
            ))))
            .children(error.map(|e| warning(format!("Showing on screen only: {e}"))))
    }

    pub fn render_music(&self, cx: &mut Context<Self>) -> Div {
        let running = self.music.as_ref().is_some_and(|p| !p.is_animation());
        let about = "Lights the keys to whatever the computer is playing".into();
        self.render_player(running, about, cx, Self::start_music)
            .child(column().child(heading("Effect")).child(options(
                "music",
                EFFECTS.iter().map(|(effect, name)| (*name, *effect)),
                |effect| *effect == self.music_effect,
                cx,
                |this, effect, cx| {
                    this.music_effect = effect;
                    this.push_music_options();
                    cx.notify();
                },
            )))
            .child(levels(
                "Brightness",
                1..=4,
                self.music_brightness,
                cx,
                |this, level, cx| {
                    this.music_brightness = level;
                    this.push_music_options();
                    cx.notify();
                },
            ))
            .child(self.render_color_choice(self.music_color, cx, |this, cx| {
                this.music_color = None;
                this.push_music_options();
                cx.notify();
            }))
    }
}
