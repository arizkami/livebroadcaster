//! Right sidebar: Audio (a channel card per audio source + master bus), Properties (the
//! inspector) and Health (stream / recording / performance).

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rune::{col, icon, row, text, Color, El, Live, ScrollSpec, Tx};
use rune_kit::{Badge, BadgeVariant, Card, DescriptionList, IconButtonVariant, MenuItem, Placement, Slider};

use super::fields::{empty, hint, menu, meter_bar, segmented, tool, Ui};
use super::{hms, icons, theme, RightTab, Studio};
use crate::audio::{fader_to_gain, gain_to_db, gain_to_fader};
use crate::model::{AppAudioMode, Id, MonitorMode, SourceConfig, SourceKind};
use crate::output::rtmp::StreamState;

const FLOOR_DB: f32 = -60.0;
/// Peak hold before it falls.
const HOLD: Duration = Duration::from_millis(1200);

/// A level meter: its needle, and the live values the bar on screen follows.
struct Meter {
    level: f32,
    peak: f32,
    peak_at: Instant,
    bar: Live<f32>,
    tick: Live<f32>,
    color: Live<Color>,
}

impl Meter {
    fn new() -> Meter {
        Meter { level: FLOOR_DB, peak: FLOOR_DB, peak_at: Instant::now(), bar: Live::new(0.0), tick: Live::new(0.0), color: Live::new(Color::TRANSPARENT) }
    }

    /// Ballistics: instant attack, ~25 dB/s release, peak hold.
    fn feed(&mut self, gain: f32, dt: f32) {
        let db = gain_to_db(gain).max(FLOOR_DB);
        self.level = if db > self.level { db } else { (self.level - 25.0 * dt).max(db) };
        if db >= self.peak || self.peak_at.elapsed() > HOLD {
            self.peak = if db >= self.peak { db } else { (self.peak - 15.0 * dt).max(db) };
            if db >= self.peak {
                self.peak_at = Instant::now();
            }
        }
    }

    fn show(&self, muted: bool, kit: &rune_kit::Kit) {
        let frac = |db: f32| ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0);
        self.bar.set(frac(self.level));
        self.tick.set(frac(self.peak));
        let c = &kit.c;
        self.color.set(match self.level {
            _ if muted => c.text_faint,
            l if l > -3.0 => c.danger.icon,
            l if l > -12.0 => c.warning.icon,
            _ => c.success.icon,
        });
    }
}

/// Every meter on screen.
pub struct Meters {
    channels: HashMap<Id, Meter>,
    master: [Meter; 2],
    at: Instant,
}

impl Default for Meters {
    fn default() -> Self {
        Meters { channels: HashMap::new(), master: [Meter::new(), Meter::new()], at: Instant::now() }
    }
}

fn db_text(gain: f32) -> String {
    let db = gain_to_db(gain);
    if db.is_finite() {
        format!("{db:+.1} dB")
    } else {
        "−∞ dB".into()
    }
}

impl Studio {
    /// Sources in the mixer: the always-on ones, then the scene's.
    fn channels(&self) -> Vec<Id> {
        let mut ids: Vec<Id> = self.col.global_audio.clone();
        for it in self.col.scene(self.col.current_scene).map(|s| s.items.as_slice()).unwrap_or_default() {
            if !ids.contains(&it.source) && self.col.source(it.source).is_some_and(|s| s.kind.has_audio()) {
                ids.push(it.source);
            }
        }
        ids
    }

    /// Bring every meter up to now. They are live values: the window isn't rebuilt for them.
    pub(super) fn move_meters(&mut self) {
        let dt = self.meters.at.elapsed().as_secs_f32();
        if dt < 0.005 {
            return;
        }
        self.meters.at = Instant::now();
        let dt = dt.min(0.1);
        let ids = self.channels();
        self.meters.channels.retain(|id, _| ids.contains(id));
        for id in ids {
            let rt = self.engine.runtime(id);
            let gain = rt.filter(|r| r.shared.is_active()).and_then(|r| r.shared.audio.as_ref().map(|t| t.level.get())).unwrap_or(0.0);
            let muted = self.col.source(id).is_some_and(|s| s.muted);
            let m = self.meters.channels.entry(id).or_insert_with(Meter::new);
            m.feed(gain, dt);
            m.show(muted, &self.kits[(self.settings.appearance == crate::model::Appearance::Dark) as usize]);
        }
        for ch in 0..2 {
            let gain = self.engine.shared.master_level[ch].get();
            self.meters.master[ch].feed(gain, dt);
            self.meters.master[ch].show(false, self.kit());
        }
    }

    pub(super) fn right_sidebar(&self, u: &mut Ui) -> El {
        let tabs = segmented(
            u,
            "right-tabs",
            &[(RightTab::Audio, tr!("Audio")), (RightTab::Properties, tr!("Properties")), (RightTab::Health, tr!("Health"))],
            self.right_tab,
            |s, t| s.right_tab = t,
        )
        .look(theme::tabs(u.k))
        .as_tabs()
        .build(u.k);
        let body = match self.right_tab {
            RightTab::Audio => self.audio_tab(u),
            RightTab::Properties => scrolled("properties", self.properties_tab(u)),
            RightTab::Health => scrolled("health", self.health_tab(u)),
        };
        let island = theme::island(u.k, col().w_full().h_full().min_h(0.0)).children([row().w_full().h(theme::HEADER).px(4.0).center_y().child(tabs), body]);
        col().w_full().h_full().min_h(0.0).pl(theme::GAP).pr(theme::GAP).pb(theme::GAP).child(island)
    }

    // -- Audio --------------------------------------------------------------------------------

    fn audio_tab(&self, u: &mut Ui) -> El {
        let ids = self.channels();
        let mut list = col().w_full().px(10.0).gap(4.0);
        if ids.is_empty() {
            list = list.child(empty(u, &icons::VOLUME_X, tr!("No audio"), tr!("Add a microphone or desktop audio below")));
        }
        for id in ids {
            if let Some(src) = self.col.source(id) {
                list = list.child(self.channel(u, src));
            }
        }
        let master = self.master(u);
        col().key("audio").w_full().grow(1.0).min_h(0.0).children([
            col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(list),
            row().w_full().px(10.0).py(8.0).border_sides([1.0, 0.0, 0.0, 0.0], u.k.c.border_weak).child(master),
        ])
    }

    fn channel(&self, u: &Ui, src: &SourceConfig) -> El {
        let k = u.k;
        let id = src.id;
        let err = self.engine.runtime(id).and_then(|r| r.shared.error());
        let global = self.col.global_audio.contains(&id);
        // The strip's colour: global devices (always mixed) carry the accent.
        let ink = match () {
            _ if err.is_some() => k.c.warning.icon,
            _ if src.muted => k.c.text_faint,
            _ if global => k.c.info.icon,
            _ => k.c.icon_muted,
        };
        let mode = src.monitor_mode();
        let edit = move |s: &mut Studio, f: &dyn Fn(&mut SourceConfig)| {
            if let Some(src) = s.col.source_mut(id) {
                f(src);
            }
        };
        let mut name = text(&src.name).font(k.ty.ui_medium).color(k.c.text_base).truncate().grow(1.0).min_w(0.0);
        if let Some(e) = &err {
            name = name.help(e);
        }
        let head = row().w_full().gap(6.0).center_y().children([
            icon(if err.is_some() { &icons::TRIANGLE_ALERT } else { src.kind.icon() }, 14.0).color(ink),
            name,
            tool(if src.muted { &icons::VOLUME_X } else { &icons::VOLUME_2 }, if src.muted { tr!("Unmute") } else { tr!("Mute") })
                .variant(if src.muted { IconButtonVariant::GhostDanger } else { IconButtonVariant::Ghost })
                .side(24.0)
                .on_press(move |s: &mut Studio| edit(s, &|src| src.muted ^= true))
                .build(k)
                .key(format!("mute-{id}")),
            // Monitoring: click cycles Output only → Monitor + output → Monitor only.
            tool(if mode.heard() { &icons::HEADPHONES } else { &icons::HEADPHONE_OFF }, &trf!("Monitoring: {mode} (click to change)", mode = mode.name()))
                .variant(if mode.heard() { IconButtonVariant::Ghost } else { IconButtonVariant::GhostMuted })
                .side(24.0)
                .on_press(move |s: &mut Studio| {
                    let next = match mode {
                        MonitorMode::Off => MonitorMode::MonitorAndOutput,
                        MonitorMode::MonitorAndOutput => MonitorMode::MonitorOnly,
                        MonitorMode::MonitorOnly => MonitorMode::Off,
                    };
                    edit(s, &|src| src.monitor = Some(next));
                })
                .build(k)
                .key(format!("monitor-{id}")),
            tool(&icons::SLIDERS_HORIZONTAL, tr!("Properties")).side(24.0).on_press(move |s: &mut Studio, tx: &mut Tx| {
                // The button goes away with its tab: don't let its focus land on a field.
                tx.blur();
                s.open_properties(id);
            }).build(k).key(format!("props-{id}")),
        ]);
        let mut strip = col().w_full().gap(4.0).child(head);
        if let Some(m) = self.meters.channels.get(&id) {
            strip = strip.child(meter_bar(u, &m.bar, &m.tick, &m.color));
        }
        let strip = strip.child(fader(u, &format!("volume-{id}"), &src.name, src.volume, move |s, gain| edit(s, &|src| src.volume = gain)));
        Card::new().accent(ink).child(strip).build(k).key(format!("channel-{id}"))
    }

    fn master(&self, u: &mut Ui) -> El {
        let k = u.k;
        let trigger = tool(&icons::PLUS, tr!("Add a global audio device")).side(24.0).build(k);
        let mut add = menu(self, "add-global-audio").trigger(trigger).placement(Placement::TopEnd).label(tr!("Always-on audio")).group_label(tr!("Always-on audio"));
        let app = |mode| SourceKind::AppAudio { mode, exe: String::new(), title: String::new() };
        for (i, label, name, kind) in [
            (&icons::SPEAKER, tr!("Desktop audio (output capture)"), tr!("Desktop Audio"), SourceKind::AudioOutput { device: None }),
            (&icons::AUDIO_LINES, tr!("System sound (all applications)"), tr!("System Sound"), app(AppAudioMode::System)),
            (&icons::APP_WINDOW, tr!("Application audio"), tr!("Application Audio"), app(AppAudioMode::Only)),
            (&icons::MIC, tr!("Microphone (input capture)"), tr!("Microphone"), SourceKind::AudioInput { device: None }),
        ] {
            add = add.item(MenuItem::new(label).icon(i).on_select(move |s: &mut Studio| {
                let id = s.col.add_source(name, kind.clone());
                s.col.global_audio.push(id);
                s.open_properties(id);
            }));
        }
        let head = row().w_full().gap(6.0).center_y().children([
            icon(&icons::AUDIO_LINES, 14.0).color(k.c.text_muted),
            text(tr!("Master")).font(k.ty.ui_medium).color(k.c.text_base).grow(1.0),
            add.build(k, &mut u.layer),
        ]);
        let [l, r] = &self.meters.master;
        let bars = col().w_full().gap(3.0).children([meter_bar(u, &l.bar, &l.tick, &l.color), meter_bar(u, &r.bar, &r.tick, &r.color)]);
        let fader = fader(u, "volume-master", tr!("Master"), self.col.master_volume, |s, gain| s.col.master_volume = gain);
        Card::new().child(col().w_full().gap(4.0).children([head, bars, fader])).build(k)
    }

    // -- Health -------------------------------------------------------------------------------

    fn health_tab(&self, u: &Ui) -> El {
        let k = u.k;
        let out = &self.engine.outputs.state;
        let stats = &self.engine.shared.stats;
        // Stream.
        let stream = out.stream.lock().clone();
        let mut live = Card::new().title(tr!("Stream"), Some(&icons::RADIO));
        live = match &stream {
            Some(s) => {
                let (label, variant) = match &*s.state.lock() {
                    StreamState::Live => (tr!("Live").to_string(), BadgeVariant::Danger),
                    StreamState::Connecting => (tr!("Connecting").to_string(), BadgeVariant::Warning),
                    StreamState::Reconnecting { attempt } => (trf!("Reconnecting #{attempt}", attempt), BadgeVariant::Warning),
                    StreamState::Failed(e) => (trf!("Failed: {e}", e), BadgeVariant::Danger),
                    StreamState::Stopped => (tr!("Stopped").to_string(), BadgeVariant::Neutral),
                };
                let sent = s.frames_sent.load(Ordering::Relaxed);
                let dropped = s.frames_dropped.load(Ordering::Relaxed);
                let pct = if sent + dropped > 0 { dropped as f32 * 100.0 / (sent + dropped) as f32 } else { 0.0 };
                live.child(row().child(Badge::new(label).variant(variant).build(k))).child(stat_list(
                    u,
                    &[
                        (tr!("Uptime"), hms(s.live_since.lock().map(|t| t.elapsed()).unwrap_or_default())),
                        (tr!("Bitrate"), format!("{:.0} kb/s", self.bitrate.2)),
                        (tr!("Data sent"), format!("{:.1} MB", s.bytes_sent.load(Ordering::Relaxed) as f64 / 1e6)),
                        (tr!("Dropped"), format!("{dropped} ({pct:.1}%)")),
                        (tr!("Server"), self.settings.stream.server_url()),
                    ],
                ))
            }
            None => live.child(hint(u, tr!("Not streaming. Set the service and key in Settings → Stream, then Go Live."))),
        };
        // Recording.
        let rec = out.recording.lock().as_ref().map(|r| (r.path.clone(), r.since.elapsed()));
        let mut recording = Card::new().title(tr!("Recording"), Some(&icons::CIRCLE_DOT));
        recording = match &rec {
            Some((path, d)) => {
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                recording.child(stat_list(
                    u,
                    &[
                        (tr!("Duration"), hms(*d)),
                        (tr!("Size"), format!("{:.1} MB", size as f64 / 1e6)),
                        (tr!("File"), path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                    ],
                ))
            }
            None => recording.child(hint(u, trf!("Not recording. Files go to {path}", path = self.settings.output.record_path))),
        };
        // Performance.
        let enc = out.encoded_frames.load(Ordering::Relaxed);
        let skipped = self.engine.shared.taps.skipped_frames.load(Ordering::Relaxed);
        let v = &self.settings.video;
        let pr = *self.report.lock();
        let gpu = crate::gpu::in_use().unwrap_or_else(|| tr!("None (drawing on the CPU)").into());
        let mut performance = Card::new().title(tr!("Performance"), Some(&icons::GAUGE)).child(stat_list(
            u,
            &[
                (tr!("CPU"), format!("{:.1} %", self.cpu)),
                (tr!("Canvas"), format!("{}×{} @ {}", v.width, v.height, v.fps)),
                (tr!("Render rate"), format!("{:.2} fps", stats.fps.get())),
                (tr!("Render time"), format!("{:.2} ms", stats.render_ms.get())),
                (tr!("Missed frames"), stats.lagged.load(Ordering::Relaxed).to_string()),
                (tr!("Encode time"), format!("{:.2} ms", out.encode_ms.get())),
                (tr!("Encoded / skipped"), format!("{enc} / {skipped}")),
                (tr!("Audio resets"), stats.mixer_underruns.load(Ordering::Relaxed).to_string()),
                (tr!("Compositor"), self.engine.shared.compositor_name.lock().clone()),
                (tr!("Preview"), format!("{:.1} fps (UI {:.1})", pr.fps, pr.ui_fps)),
                (tr!("Preview gaps"), trf!("worst {ms} ms, missed {missed}", ms = format!("{:.1}", pr.worst_gap_ms), missed = pr.missed)),
                (tr!("UI frame"), trf!("{ms} ms (+ upload {upload} ms), worst gap {gap} ms", ms = format!("{:.2}", pr.ui_ms), upload = format!("{:.2}", pr.upload_ms), gap = format!("{:.1}", pr.worst_ui_gap_ms))),
                (tr!("Preview GPU"), gpu),
            ],
        ));
        let desc = out.encoder_desc.lock().clone();
        if !desc.is_empty() {
            performance = performance.child(hint(u, desc));
        }
        col().w_full().gap(10.0).children([live.build(k), recording.build(k), performance.build(k)])
    }
}

fn scrolled(key: &str, body: El) -> El {
    col().key(key).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(col().w_full().px(12.0).py(6.0).child(body))
}

/// A volume fader and its level in dB; double-click it for 0 dB.
fn fader(u: &Ui, key: &str, name: &str, gain: f32, set: impl Fn(&mut Studio, f32) + Clone + 'static) -> El {
    let unity = set.clone();
    let slider = Slider::new(key, gain_to_fader(gain))
        .range(0.0..=1.0)
        .step(0.001)
        .keyboard_step(0.02)
        .label(name)
        .hide_label()
        .fill()
        .control_size(rune_kit::ControlSize::Mini)
        .value_text(db_text(gain))
        .on_change(move |s: &mut Studio, pos, _| set(s, fader_to_gain(pos)))
        .build(u.k);
    row().w_full().gap(8.0).center_y().children([
        row().grow(1.0).min_w(0.0).child(slider).on_double_press(move |s: &mut Studio, _: &mut Tx| unity(s, 1.0)),
        row().w(58.0).justify_end().child(text(db_text(gain)).font(theme::digits(u.k.ty.small)).color(u.k.c.text_muted)),
    ])
}

fn stat_list(u: &Ui, rows: &[(&str, String)]) -> El {
    let mut list = DescriptionList::new().label_width(104.0).row_gap(4.0);
    for (l, v) in rows {
        list = list.item(*l, v.clone());
    }
    list.build(u.k)
}
