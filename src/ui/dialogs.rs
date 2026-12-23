//! About, and "You're still on air" when quitting.

use rune::{col, icon, row, text, Tx};
use rune_kit::{Button, ButtonVariant, Dialog};

use super::fields::{self, Ui};
use super::{icons, Studio};

impl Studio {
    pub(super) fn dialogs(&self, u: &mut Ui) {
        self.about(u);
        self.exit_dialog(u);
    }

    fn about(&self, u: &mut Ui) {
        let k = u.k;
        let capture = if cfg!(windows) {
            tr!("Capture: DXGI displays, windows, Media Foundation cameras, WASAPI audio")
        } else {
            tr!("Capture: media files, images, text, microphones and system playback (screen, window and camera capture need Windows)")
        };
        let lines = [
            (&icons::FILM, tr!("Decode, H.264 / AAC encode and MP4 / MOV mux: MediaKit Foundation (MKFF)")),
            (&icons::LAYOUT_DASHBOARD, tr!("Interface: Rune, with its stock components (rune-kit)")),
            (&icons::RADIO, tr!("Output: RTMP / RTMPS — YouTube, Twitch, Facebook, Kick, custom")),
            (&icons::MONITOR, capture),
            (&icons::SPARKLES, tr!("Icons: Lucide (ISC)")),
        ];
        let rows = lines.map(|(i, t)| {
            row().w_full().gap(8.0).items_start().children([
                row().h(18.0).center_y().child(icon(i, 14.0).color(k.c.text_muted)),
                text(t).font(k.ty.text_xsmall).color(k.c.text_muted).wrap().grow(1.0).min_w(0.0),
            ])
        });
        Dialog::new("about", tr!("About LiveBroadcaster"))
            .open(self.about_open)
            .description(trf!("Version {version}", version = env!("CARGO_PKG_VERSION")))
            .width(440.0)
            .fit()
            .close_label(tr!("Close"))
            .child(col().w_full().px(16.0).pb(16.0).gap(8.0).children(rows))
            .on_close(|s: &mut Studio| s.about_open = false)
            .build(k, &mut u.layer);
    }

    fn exit_dialog(&self, u: &mut Ui) {
        let k = u.k;
        let buttons = row().gap(8.0).children([
            Button::new(tr!("Keep Running")).on_press(|s: &mut Studio| s.confirm_exit = false).build(k).key("keep-running"),
            fields::button(tr!("Stop and Quit"), &icons::POWER, ButtonVariant::Danger)
                .control_size(rune_kit::ControlSize::Regular)
                .on_press(|s: &mut Studio, tx: &mut Tx| {
                    s.engine.outputs.stop_all();
                    s.confirm_exit = false;
                    tx.quit();
                })
                .build(k)
                .key("stop-and-quit"),
        ]);
        Dialog::alert("confirm-exit", tr!("You're still on air"))
            .open(self.confirm_exit)
            .description(tr!("Streaming or recording is running. Stop everything and quit?"))
            .width(400.0)
            .fit()
            .footer(buttons)
            .close_label(tr!("Close"))
            .on_close(|s: &mut Studio| s.confirm_exit = false)
            .build(k, &mut u.layer);
    }
}
