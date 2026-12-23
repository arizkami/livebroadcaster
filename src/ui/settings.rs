//! Settings: a dialog with a section list — Stream, Output, Video, Preview & GPU, Audio,
//! Appearance — over a draft that Save or Apply takes over.

use rune::{col, icon, row, text, El, FileDialogOptions, ScrollSpec, Tx};
use rune_kit::shell::SidebarRow;
use rune_kit::{Button, ButtonVariant, Dialog, IconButtonVariant};

use super::fields::{self, hint, number, pair, prop_w, section, segmented, select, slider, switch, text_input, tool, warning, whole, Ui};
use super::{icons, Studio};
use crate::i18n::Lang;
use crate::model::{Appearance, EncoderChoice, EncoderPreset, EncoderProfile, GpuBackend, RecordFormat, Settings, StreamService, FRAME_RATES, RESOLUTIONS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Stream,
    Output,
    Video,
    Preview,
    Audio,
    Appearance,
}

pub struct SettingsDialog {
    draft: Settings,
    section: Section,
    show_key: bool,
    /// Hardware encoders found when the dialog opened.
    hw: Vec<mkff_hwenc::EncoderInfo>,
    gpus: Vec<String>,
    /// Playback devices (id, name) for monitoring.
    outputs: Vec<(String, String)>,
}

const LABEL_W: f32 = 140.0;
const LIST_W: f32 = 300.0;

fn prop(u: &Ui, label: &str, control: El) -> El {
    prop_w(u, label, LABEL_W, control)
}

/// A setter on the draft.
fn draft<V>(f: impl Fn(&mut Settings, V) + Clone + 'static) -> impl Fn(&mut Studio, V) + Clone + 'static {
    move |s, v| {
        if let Some(d) = &mut s.settings_dialog {
            f(&mut d.draft, v);
        }
    }
}

/// The same for a select, whose options are the choices' places in `list`.
fn draft_pick<T: Copy + 'static>(list: &'static [T], f: impl Fn(&mut Settings, T) + Clone + 'static) -> impl Fn(&mut Studio, &str) + Clone + 'static {
    let set = draft(f);
    move |s, id: &str| {
        if let Some(v) = id.parse::<usize>().ok().and_then(|i| list.get(i)) {
            set(s, *v);
        }
    }
}

fn place<T: PartialEq>(list: &[T], v: &T) -> String {
    list.iter().position(|x| x == v).map(|i| i.to_string()).unwrap_or_default()
}

fn numbered(labels: impl IntoIterator<Item = String>) -> Vec<(String, String, bool)> {
    labels.into_iter().enumerate().map(|(i, l)| (i.to_string(), l, true)).collect()
}

impl Studio {
    pub(crate) fn open_settings(&mut self) {
        if self.settings_dialog.is_some() {
            return;
        }
        self.settings_dialog = Some(SettingsDialog {
            draft: self.settings.clone(),
            section: Section::Stream,
            show_key: false,
            hw: mkff_hwenc::h264_encoders(),
            gpus: crate::gpu::names(),
            outputs: crate::sources::list_output_devices(),
        });
    }

    /// Take the draft over (but not what is locked while live or recording).
    fn apply_draft(&mut self, tx: &mut Tx) {
        let Some(mut new) = self.settings_dialog.as_ref().map(|d| d.draft.clone()) else { return };
        // The encoders take even sizes only.
        new.video.width &= !1;
        new.video.height &= !1;
        if self.engine.outputs.active() {
            new.output = self.settings.output.clone();
            new.video = self.settings.video.clone();
        }
        self.apply_settings(new, tx);
    }

    pub(super) fn settings_view(&self, u: &mut Ui) {
        let k = u.k;
        let Some(d) = &self.settings_dialog else {
            return Dialog::new("settings", tr!("Settings")).open(false).build(k, &mut u.layer);
        };
        let locked = self.engine.outputs.active();
        let sections = [
            (Section::Stream, &icons::RADIO, tr!("Stream")),
            (Section::Output, &icons::HARD_DRIVE, tr!("Output")),
            (Section::Video, &icons::MONITOR, tr!("Video")),
            (Section::Preview, &icons::MONITOR_PLAY, tr!("Preview & GPU")),
            (Section::Audio, &icons::HEADPHONES, tr!("Audio")),
            (Section::Appearance, &icons::PALETTE, tr!("Appearance")),
        ];
        let nav = col().w(190.0).h_full().padding(10.0).gap(2.0).border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_weak).children(sections.map(|(at, i, label)| {
            SidebarRow::new(label)
                .icon(i)
                .selected(d.section == at)
                .on_select(move |s: &mut Studio, _| {
                    if let Some(d) = &mut s.settings_dialog {
                        d.section = at;
                    }
                })
                .build(k)
                .key(format!("section-{at:?}"))
        }));
        // Lists of the form open over the dialog: they go on the layer after it.
        let mut form = Ui { k, layer: Vec::new() };
        let f = &mut form;
        let mut body: Vec<El> = match d.section {
            Section::Stream => self.stream_section(f, d),
            Section::Output => self.output_section(f, d),
            Section::Video => self.video_section(f, d),
            Section::Preview => self.preview_section(f, d, locked),
            Section::Audio => self.audio_section(f, d),
            Section::Appearance => self.appearance_section(f, d),
        };
        let off = locked && matches!(d.section, Section::Output | Section::Video);
        if off {
            body = vec![rune_kit::Callout::warning().title(tr!("Locked while live or recording")).build(k), col().w_full().gap(12.0).children(body).disabled(true).inert().dim(0.5)];
        }
        let page = col().grow(1.0).min_w(0.0).h_full().min_h(0.0).scroll(ScrollSpec::default()).child(col().w_full().padding(18.0).gap(12.0).children(body));
        let footer = row().gap(8.0).children([
            Button::new(tr!("Cancel")).variant(ButtonVariant::Ghost).on_press(|s: &mut Studio| s.settings_dialog = None).build(k).key("settings-cancel"),
            Button::new(tr!("Apply")).on_press(|s: &mut Studio, tx: &mut Tx| s.apply_draft(tx)).build(k).key("settings-apply"),
            Button::new(tr!("Save")).skin_with(|s| rune_kit::ButtonSkin { sheen: None, ..s })
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut Studio, tx: &mut Tx| {
                    s.apply_draft(tx);
                    s.settings_dialog = None;
                })
                .build(k)
                .key("settings-save"),
        ]);
        Dialog::new("settings", tr!("Settings"))
            .open(true)
            .width(760.0)
            .height(580.0)
            .body_padded(false)
            .body_scrollable(false)
            .click_outside(false)
            .close_label(tr!("Close"))
            .child(row().w_full().grow(1.0).min_h(0.0).items_stretch().children([nav, page]))
            .footer(footer)
            .on_close(|s: &mut Studio| s.settings_dialog = None)
            .build(k, &mut u.layer);
        u.layer.append(&mut form.layer);
    }

    fn stream_section(&self, u: &mut Ui, dlg: &SettingsDialog) -> Vec<El> {
        let k = u.k;
        let d = &dlg.draft.stream;
        let service = select(
            u,
            self,
            "set-service",
            numbered(StreamService::ALL.map(|s| s.name().to_string())),
            &place(&StreamService::ALL, &d.service),
            "",
            Some(LIST_W),
            draft_pick(&StreamService::ALL, |d, v| d.stream.service = v),
        );
        let server = match d.service.server() {
            Some(url) => text(url).font(k.ty.text_xsmall).color(k.c.text_muted).wrap(),
            None => row().w(LIST_W).child(text_input(self, "set-server", &d.server, draft(|d, v| d.stream.server = v)).label(tr!("Server")).placeholder(tr!("rtmp://host[:port]/app")).build(k)).key("set-server"),
        };
        let (eye, label) = if dlg.show_key { (&icons::EYE_OFF, tr!("Hide key")) } else { (&icons::EYE, tr!("Show key")) };
        let toggle = tool(eye, label).variant(IconButtonVariant::Outline).side(28.0).on_press(|s: &mut Studio| {
            if let Some(d) = &mut s.settings_dialog {
                d.show_key ^= true;
            }
        });
        let key = text_input(self, "set-key", &d.key, draft(|d, v| d.stream.key = v)).label(tr!("Stream key")).secure().revealed(dlg.show_key).build(k);
        vec![
            section(u, tr!("Destination")),
            prop(u, tr!("Service"), service),
            prop(u, tr!("Server"), server),
            prop(u, tr!("Stream key"), row().w(LIST_W).gap(6.0).children([row().grow(1.0).min_w(0.0).child(key).key("set-key"), toggle.build(k).key("set-show-key")])),
            hint(u, tr!("RTMPS (TLS) is supported, e.g. Facebook and Kick. Local test server: rtmp://127.0.0.1/live")),
        ]
    }

    fn output_section(&self, u: &mut Ui, dlg: &SettingsDialog) -> Vec<El> {
        const AUDIO_KBPS: &[u32] = &[64, 96, 128, 160, 192, 256, 320];
        const FORMATS: &[RecordFormat] = &[RecordFormat::FragmentedMp4, RecordFormat::Mp4, RecordFormat::Mov];
        let k = u.k;
        let (d, hw) = (&dlg.draft.output, &dlg.hw);
        let found = |c: EncoderChoice| -> Option<&mkff_hwenc::EncoderInfo> {
            let v = match c {
                EncoderChoice::Nvenc => mkff_hwenc::Vendor::Nvidia,
                EncoderChoice::Qsv => mkff_hwenc::Vendor::Intel,
                EncoderChoice::Amf => mkff_hwenc::Vendor::Amd,
                _ => return None,
            };
            hw.iter().find(|e| e.vendor == v)
        };
        let encoders = EncoderChoice::ALL
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let there = matches!(c, EncoderChoice::Auto | EncoderChoice::Software) || found(*c).is_some();
                (i.to_string(), if there { c.name().to_string() } else { trf!("{name} — not found", name = c.name()) }, there)
            })
            .collect();
        let encoder = select(u, self, "set-encoder", encoders, &place(&EncoderChoice::ALL, &d.encoder), "", Some(LIST_W), draft_pick(&EncoderChoice::ALL, |d, v| d.output.encoder = v));
        let detail = match d.encoder {
            EncoderChoice::Auto => match hw.first() {
                Some(e) => trf!("Will use {api} ({name})", api = e.vendor.api_name(), name = e.name),
                None => tr!("No GPU encoder found: software encoding").to_string(),
            },
            EncoderChoice::Software => tr!("Encodes on the CPU (slow at 1080p / 60 fps)").to_string(),
            c => found(c).map(|e| e.name.clone()).unwrap_or_else(|| tr!("Not available on this PC").into()),
        };
        let ok = d.encoder == EncoderChoice::Software || found(d.encoder).is_some() || (d.encoder == EncoderChoice::Auto && !hw.is_empty());
        let detail = if ok { row().w_full().gap(6.0).center_y().children([icon(&icons::CPU, 13.0).color(k.c.success.icon), hint(u, detail)]) } else { warning(u, detail) };
        let video = whole(u, self, "set-vkbps", d.video_kbps, 300..=50_000, "kb/s", draft(|d, v| d.output.video_kbps = v));
        let audio = select(u, self, "set-akbps", numbered(AUDIO_KBPS.iter().map(|b| format!("{b} kb/s"))), &place(AUDIO_KBPS, &d.audio_kbps), &format!("{} kb/s", d.audio_kbps), Some(140.0), draft_pick(AUDIO_KBPS, |d, v| d.output.audio_kbps = v));
        let presets = segmented(
            u,
            "set-preset",
            &[(EncoderPreset::Speed, tr!("Speed")), (EncoderPreset::Balanced, tr!("Balanced")), (EncoderPreset::Quality, tr!("Quality"))],
            d.preset,
            draft(|d, v| d.output.preset = v),
        );
        let profiles = segmented(
            u,
            "set-profile",
            &[(EncoderProfile::Baseline, tr!("Baseline")), (EncoderProfile::Main, tr!("Main")), (EncoderProfile::High, tr!("High"))],
            d.profile,
            draft(|d, v| d.output.profile = v),
        );
        let at = d.record_path.clone();
        let browse = tool(&icons::FOLDER_OPEN, tr!("Browse…")).variant(IconButtonVariant::Outline).side(28.0).on_press(move |_: &mut Studio, tx: &mut Tx| {
            let options = FileDialogOptions { title: tr!("Folder").into(), directory: Some(at.clone().into()), ..Default::default() };
            tx.open_folder(options, |s: &mut Studio, answer, _| match answer {
                Ok(Some(p)) => draft(|d, v| d.output.record_path = v)(s, p.to_string_lossy().into_owned()),
                Ok(None) => {}
                Err(e) => s.notify(e.to_string(), true),
            });
        });
        let folder = text_input(self, "set-folder", &d.record_path, draft(|d, v| d.output.record_path = v)).label(tr!("Folder")).build(k);
        let format = select(u, self, "set-format", numbered(FORMATS.iter().map(|f| f.name().to_string())), &place(FORMATS, &d.record_format), "", Some(LIST_W), draft_pick(FORMATS, |d, v| d.output.record_format = v));
        let mut quality = col().w(LIST_W).gap(6.0).items_start().child(switch(u, "set-same", tr!("Quality"), d.record_same_as_stream, Some(tr!("Same as stream (shares the encoder)")), draft(|d, v| d.output.record_same_as_stream = v)));
        if !d.record_same_as_stream {
            let crf = slider(u, "set-crf", tr!("CRF"), d.record_crf, 14.0..=35.0, 1.0, format!("{:.0}", d.record_crf), draft(|d, v| d.output.record_crf = v));
            quality = quality.child(row().w_full().gap(8.0).center_y().children([text(tr!("CRF")).font(k.ty.text_xsmall).color(k.c.text_muted), row().grow(1.0).min_w(0.0).child(crf)]));
        }
        vec![
            section(u, tr!("Video encoder")),
            prop(u, tr!("Encoder"), col().w_full().gap(6.0).items_start().children([encoder, detail])),
            section(u, tr!("Streaming")),
            prop(u, tr!("Video bitrate"), video),
            prop(u, tr!("Audio bitrate"), audio),
            prop(u, tr!("Keyframe interval"), whole(u, self, "set-keyint", d.keyint_secs, 1..=10, "s", draft(|d, v| d.output.keyint_secs = v))),
            prop(u, tr!("Preset"), presets.build(k)),
            prop(u, tr!("Profile"), profiles.build(k)),
            section(u, tr!("Recording")),
            prop(u, tr!("Folder"), row().w(LIST_W).gap(6.0).children([row().grow(1.0).min_w(0.0).child(folder).key("set-folder"), browse.build(k).key("set-browse")])),
            prop(u, tr!("Format"), format),
            prop(u, tr!("Quality"), quality),
            hint(u, tr!("A recording started on its own uses its own quality; started while live, it shares the stream's encoder.")),
        ]
    }

    fn video_section(&self, u: &mut Ui, dlg: &SettingsDialog) -> Vec<El> {
        let k = u.k;
        let d = &dlg.draft.video;
        let resolution = select(
            u,
            self,
            "set-resolution",
            numbered(RESOLUTIONS.map(|(w, h)| format!("{w} × {h}"))),
            &place(&RESOLUTIONS, &(d.width, d.height)),
            &format!("{} × {}", d.width, d.height),
            Some(180.0),
            draft_pick(&RESOLUTIONS, |d, (w, h)| (d.video.width, d.video.height) = (w, h)),
        );
        let side = |key: &str, label: &str, value: u32, range: std::ops::RangeInclusive<f64>, set: fn(&mut Settings, u32)| {
            number(self, key, value as f64, range, 2.0, draft(move |d, v: f64| set(d, v as u32))).integer().prefix(label).label(tr!("Custom")).width(Some(100.0)).build(k).key(key)
        };
        let w = side("set-width", "W", d.width, 160.0..=7680.0, |d, v| d.video.width = v);
        let h = side("set-height", "H", d.height, 90.0..=4320.0, |d, v| d.video.height = v);
        let names = FRAME_RATES.map(|f| f.to_string());
        let rates: Vec<(u32, &str)> = FRAME_RATES.iter().zip(&names).map(|(f, n)| (*f, n.as_str())).collect();
        let rates = segmented(u, "set-fps", &rates, d.fps, draft(|d, v| d.video.fps = v)).build(k);
        vec![
            section(u, tr!("Canvas")),
            prop(u, tr!("Resolution"), resolution),
            prop(u, tr!("Custom"), pair(u, w, h)),
            prop(u, tr!("Frame rate"), rates),
            hint(u, tr!("MKFF encodes in software: 1280 × 720 @ 30 is the safe default; 1080p60 needs a fast CPU.")),
        ]
    }

    fn preview_section(&self, u: &mut Ui, dlg: &SettingsDialog, locked: bool) -> Vec<El> {
        let k = u.k;
        let d = &dlg.draft.preview;
        let mut gpus = vec![(String::new(), tr!("Auto (fastest GPU)").to_string(), true)];
        gpus.extend(dlg.gpus.iter().map(|g| (g.clone(), g.clone(), true)));
        let chosen = d.adapter.clone().unwrap_or_default();
        let gpu = select(u, self, "set-gpu", gpus, &chosen, &chosen, Some(LIST_W + 40.0), |s, v| draft(|d, v| d.preview.adapter = v)(s, (!v.is_empty()).then(|| v.to_string())));
        let apis: Vec<(GpuBackend, &str)> = GpuBackend::choices().iter().map(|b| (*b, b.name())).collect();
        let api = if d.backend == GpuBackend::Gl { GpuBackend::Auto } else { d.backend };
        let apis = segmented(u, "set-api", &apis, api, draft(|d, v| d.preview.backend = v)).build(k);
        let now = crate::gpu::in_use().unwrap_or_else(|| tr!("None (drawing on the CPU)").into());
        let mut out = vec![
            section(u, tr!("Renderer (Rune)")),
            prop(u, tr!("In use"), text(now).font(k.ty.text_xsmall).color(k.c.text_muted).wrap()),
            prop(u, tr!("Preview GPU"), col().w_full().gap(6.0).items_start().children([gpu, hint(u, tr!("Pick the GPU your monitor is plugged into: drawing on another GPU adds a copy per frame."))])),
            prop(u, tr!("Graphics API"), apis),
            prop(u, tr!("VSync"), switch(u, "set-vsync", tr!("VSync"), d.vsync, Some(tr!("Redraw on every vertical blank (smoothest)")), draft(|d, v| d.preview.vsync = v))),
        ];
        if *d != self.preview_at_start {
            let restart = fields::button(tr!("Restart now"), &icons::ROTATE_CCW, ButtonVariant::Contrast).disabled(locked).on_press(|s: &mut Studio, tx: &mut Tx| {
                // Save, close, start again.
                s.apply_draft(tx);
                s.save_collection();
                tx.relaunch();
            });
            let mut note = rune_kit::Callout::warning().title(tr!("These apply when LiveBroadcaster restarts.")).action(restart.build(k).key("set-restart"));
            if locked {
                note = note.description(tr!("Stop streaming and recording first."));
            }
            out.push(note.build(k));
        }
        out
    }

    fn audio_section(&self, u: &mut Ui, dlg: &SettingsDialog) -> Vec<El> {
        let mut options = vec![(String::new(), tr!("Default playback device").to_string(), true)];
        options.extend(dlg.outputs.iter().map(|(i, n)| (i.clone(), n.clone(), true)));
        let chosen = dlg.draft.audio.monitor_device.clone().unwrap_or_default();
        let device = select(u, self, "set-monitor", options, &chosen, &chosen, None, |s, v| draft(|d, v| d.audio.monitor_device = v)(s, (!v.is_empty()).then(|| v.to_string())));
        let mut out = vec![
            section(u, tr!("Monitoring")),
            prop(u, tr!("Device"), device),
            hint(u, tr!("Sources set to Monitor (the headphones button on an audio card) play here. Browser sources are monitored by default, so you hear alerts while live. System Sound capture leaves this out; a playback-device capture of the same device would pick it up again.")),
        ];
        if let Some(e) = self.engine.shared.monitor.error.lock().clone() {
            out.push(warning(u, e));
        }
        out
    }

    fn appearance_section(&self, u: &mut Ui, dlg: &SettingsDialog) -> Vec<El> {
        let d = &dlg.draft;
        let mut options = vec![("system".to_string(), trf!("System ({lang})", lang = Lang::system().native_name()), true)];
        options.extend(numbered(Lang::ALL.map(|l| l.native_name().to_string())));
        let current = d.language.map(|l| place(&Lang::ALL, &l)).unwrap_or_else(|| "system".into());
        let language = select(u, self, "set-language", options, &current, "", Some(LIST_W), |s, v| draft(|d, v| d.language = v)(s, v.parse::<usize>().ok().and_then(|i| Lang::ALL.get(i).copied())));
        let theme = segmented(u, "set-theme", &[(Appearance::Dark, tr!("Dark")), (Appearance::Light, tr!("Light"))], d.appearance, draft(|d, v| d.appearance = v)).icon(0, &icons::MOON).icon(1, &icons::SUN);
        vec![
            section(u, tr!("Language")),
            prop(u, tr!("Language"), language),
            hint(u, tr!("English, Thai, Simplified Chinese, Japanese and Indonesian. Applies when you save.")),
            section(u, tr!("Theme")),
            prop(u, tr!("Theme"), theme.build(u.k)),
            hint(u, tr!("Dark gray or light, in the style of JetBrains Fleet.")),
        ]
    }
}
