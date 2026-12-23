//! The studio window, built with Rune and rune-kit's components, laid out after JetBrains Fleet:
//! one top bar (menus, Go Live / Record, panel toggles) that is also the window's title bar, then
//! islands on a dark grey frame: Scenes and Layers, the stage, and Audio / Properties / Health.
//! The status bar lies on the frame below them.

mod dialogs;
mod fields;
pub mod icons;
mod inspector;
mod menus;
mod mixer;
mod screen;
mod settings;
mod sidebar;
mod stage;
mod theme;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rune::{col, icon, row, text, App, AppHandle, AppSpec, CloseResponse, ColorScheme, Cx, El, KeyEvent, PointerPress, TextEdit, Tx, Waker};
use rune_kit::shell::{PaneState, Reorder, SplitView, WindowTitlebar};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, ControlSize, IconButtonVariant, Kit, Menubar, MenubarState};

use crate::engine::Engine;
use crate::model::{Appearance, Id, SceneCollection, Settings};
use crate::output::rtmp::StreamState;
use fields::{Fields, Ui};
use screen::{PreviewReport, Screen};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RightTab {
    Audio,
    Properties,
    Health,
}

pub(crate) struct Notice {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

/// A right-click menu: where it was asked for, and what for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Context {
    /// On a layer, or on the empty stage.
    Layer(Option<Id>, PointerPress),
    Scene(Id, PointerPress),
}

/// Everything the window shows.
pub struct Studio {
    pub(crate) engine: Engine,
    pub(crate) col: SceneCollection,
    pub(crate) settings: Settings,
    pub(crate) selected_item: Option<Id>,
    /// Source shown in the Properties tab (follows the selection; a mixer gear sets it too).
    pub(crate) inspect: Option<Id>,
    pub(crate) right_tab: RightTab,
    pub(crate) fields: Fields,
    pub(crate) inspector: inspector::InspectorState,
    /// The scene being renamed, and its new name.
    pub(crate) rename: Option<(Id, TextEdit)>,
    pub(crate) scene_order: Reorder,
    pub(crate) settings_dialog: Option<settings::SettingsDialog>,
    pub(crate) about_open: bool,
    pub(crate) confirm_exit: bool,
    pub(crate) context: Option<Context>,
    pub(crate) notices: Vec<Notice>,
    pub(crate) stage: stage::Stage,
    pub(crate) meters: mixer::Meters,
    menubar: MenubarState,
    /// What the system's menu bar was last built for.
    menu_shown: Option<menus::MenuKey>,
    left: PaneState,
    right: PaneState,
    /// How much of the left side the Scenes island takes.
    pub(crate) scenes_share: f32,
    kits: [Kit; 2],
    saved_col: SceneCollection,
    changed_at: Option<Instant>,
    sys: sysinfo::System,
    pub(crate) cpu: f32,
    cpu_at: Instant,
    pub(crate) bitrate: (Instant, u64, f32),
    last_error_seen: Option<String>,
    /// When the numbers on screen were last brought up to date.
    refreshed: Instant,
    pub(crate) report: Arc<Mutex<PreviewReport>>,
    /// Preview settings the window was created with (changes apply after a restart).
    pub(crate) preview_at_start: crate::model::PreviewSettings,
    app: Arc<Mutex<Option<AppHandle<Studio>>>>,
    placement: Option<crate::config::Placement>,
    finished: bool,
}

/// Run the window until it closes.
pub fn run() {
    let settings = crate::config::load_settings();
    let preview = settings.preview.clone();
    let (studio, handle) = Studio::new(crate::config::load_collection(), settings);
    let screen = Screen::new(studio.engine.shared.clone(), studio.report.clone());
    let scheme = color_scheme(studio.settings.appearance);
    let mut spec = AppSpec::new("LiveBroadcaster", (1440.0, 900.0), || unreachable!("made by App::new_with"), view);
    spec.min_size = Some((960.0, 600.0));
    spec.fonts = &[theme::INTER];
    spec.families = theme::FAMILIES;
    spec.setup = Some(|s: &mut Studio, waker: Waker| *s.engine.shared.repaint.lock() = Some(waker));
    spec.poll = Some(Studio::poll);
    spec.on_key = Some(Studio::on_key);
    let vsync = preview.vsync;
    let mut app = App::new_with(spec, move || studio)
        .app_id("live-broadcaster")
        .titlebar(rune::Titlebar::new(theme::TOP_BAR))
        .compositor(screen)
        .gpu_adapter(move |adapters| crate::gpu::pick(&preview, adapters))
        .vsync(vsync)
        .color_scheme(scheme)
        .on_close_request(|s: &mut Studio, _| s.ask_to_close())
        .on_open_failed(|s: &mut Studio, reason, tx| s.open_failed(reason, tx))
        .on_placement(|s: &mut Studio, p, _| {
            s.placement = Some(crate::config::Placement::of(&p));
            false
        })
        .on_close(|s: &mut Studio, _| s.finish())
        .on_quit(|s: &mut Studio, _| s.finish());
    app = match crate::config::load_placement() {
        Some(p) => app.window_placement(p.into()),
        None => app.centered(),
    };
    *handle.lock() = Some(app.handle());
    if let Err(e) = rune::set_app_icon(include_bytes!("../../res/icon.png").as_slice()) {
        log::warn!("window icon: {e}");
    }
    app.run();
}

fn color_scheme(a: Appearance) -> ColorScheme {
    match a {
        Appearance::Dark => ColorScheme::Dark,
        Appearance::Light => ColorScheme::Light,
    }
}

type Handle = Arc<Mutex<Option<AppHandle<Studio>>>>;

impl Studio {
    fn new(col: SceneCollection, settings: Settings) -> (Studio, Handle) {
        let engine = Engine::start(col.clone(), settings.clone(), None);
        engine.shared.ui_paced.store(settings.preview.vsync, Ordering::Relaxed);
        let mut sys = sysinfo::System::new();
        sys.refresh_cpu_usage();
        let now = Instant::now();
        let app = Handle::default();
        crate::i18n::set_lang(language(&settings));
        let studio = Studio {
            engine,
            saved_col: col.clone(),
            col,
            preview_at_start: settings.preview.clone(),
            settings,
            selected_item: None,
            inspect: None,
            right_tab: RightTab::Audio,
            fields: Fields::default(),
            inspector: inspector::InspectorState::default(),
            rename: None,
            scene_order: Reorder::default(),
            settings_dialog: None,
            about_open: false,
            confirm_exit: false,
            context: None,
            notices: Vec::new(),
            stage: stage::Stage::default(),
            meters: mixer::Meters::default(),
            menubar: MenubarState::default(),
            menu_shown: None,
            left: PaneState::new(264.0).range(220.0, 420.0),
            right: PaneState::new(344.0).range(312.0, 520.0),
            scenes_share: 0.38,
            kits: [theme::kit(false), theme::kit(true)],
            changed_at: None,
            sys,
            cpu: 0.0,
            cpu_at: now,
            bitrate: (now, 0, 0.0),
            last_error_seen: None,
            refreshed: now,
            report: Arc::default(),
            app: app.clone(),
            placement: None,
            finished: false,
        };
        (studio, app)
    }

    pub(crate) fn notify(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if error {
            log::warn!("{text}");
        }
        self.notices.push(Notice { text, error, at: Instant::now() });
        if self.notices.len() > 4 {
            self.notices.remove(0);
        }
    }

    /// Select a scene item and show its source in Properties.
    pub(crate) fn select_item(&mut self, item: Option<Id>) {
        self.selected_item = item;
        if let Some(src) = item.and_then(|i| self.item_source(i)) {
            if self.inspect != Some(src) {
                self.inspect_source(src);
            }
        }
    }

    pub(crate) fn item_source(&self, item: Id) -> Option<Id> {
        self.col.scene(self.col.current_scene)?.items.iter().find(|i| i.id == item).map(|i| i.source)
    }

    /// Open a source's properties in the right sidebar.
    pub(crate) fn open_properties(&mut self, source: Id) {
        self.inspect_source(source);
        self.right_tab = RightTab::Properties;
    }

    fn sync_engine(&mut self) {
        // Place newly added items once their source knows its size.
        let (cw, ch) = (self.settings.video.width as f32, self.settings.video.height as f32);
        let sizes: HashMap<Id, (u32, u32)> =
            self.engine.shared.sources.read().iter().filter_map(|(id, r)| r.shared.video.size().map(|s| (*id, s))).collect();
        for scene in &mut self.col.scenes {
            for item in &mut scene.items {
                if !item.needs_layout {
                    continue;
                }
                let Some(&(w, h)) = sizes.get(&item.source) else { continue };
                if w as f32 > cw || h as f32 > ch {
                    stage::fit_item(item, (w, h), (cw, ch));
                } else {
                    item.scale = [1.0, 1.0];
                    item.pos = [((cw - w as f32) / 2.0).round(), ((ch - h as f32) / 2.0).round()];
                }
                item.needs_layout = false;
            }
        }
        if self.inspect.is_some_and(|id| self.col.source(id).is_none()) {
            self.inspect = None;
        }
        if self.col != *self.engine.shared.collection.lock() {
            self.engine.set_collection(&self.col);
        }
        if self.col != self.saved_col {
            let at = *self.changed_at.get_or_insert_with(Instant::now);
            if at.elapsed() > Duration::from_millis(1500) {
                self.save_collection();
            }
        }
    }

    pub(crate) fn save_collection(&mut self) {
        if let Err(e) = crate::config::save_collection(&self.col) {
            self.notify(trf!("Could not save scenes: {e}", e), true);
        }
        self.saved_col = self.col.clone();
        self.changed_at = None;
    }

    pub(crate) fn save_settings(&mut self) {
        self.engine.set_settings(&self.settings);
        if let Err(e) = crate::config::save_settings(&self.settings) {
            self.notify(trf!("Could not save settings: {e}", e), true);
        }
    }

    /// Take new settings: save them, and follow their language and theme.
    pub(crate) fn apply_settings(&mut self, new: Settings, tx: &mut Tx) {
        self.settings = new;
        self.save_settings();
        crate::i18n::set_lang(language(&self.settings));
        tx.set_color_scheme(color_scheme(self.settings.appearance));
    }

    pub(crate) fn toggle_theme(&mut self, tx: &mut Tx) {
        let mut new = self.settings.clone();
        new.appearance = if new.appearance == Appearance::Dark { Appearance::Light } else { Appearance::Dark };
        self.apply_settings(new, tx);
    }

    // -- outputs ------------------------------------------------------------------------------

    pub(crate) fn toggle_stream(&mut self) {
        if self.engine.outputs.is_streaming() {
            self.engine.outputs.stop_stream();
            self.notify(tr!("Stream ended"), false);
        } else {
            match self.engine.outputs.start_stream(&self.settings) {
                Ok(()) => self.notify(trf!("Connecting to {server} …", server = self.settings.stream.server_url()), false),
                Err(e) => self.notify(trf!("Can't go live: {e}", e), true),
            }
        }
    }

    pub(crate) fn toggle_recording(&mut self) {
        if self.engine.outputs.is_recording() {
            let path = self.engine.outputs.state.recording.lock().as_ref().map(|r| r.path.clone());
            self.engine.outputs.stop_recording();
            if let Some(p) = path {
                self.notify(trf!("Recording saved: {path}", path = p.display()), false);
            }
        } else {
            match self.engine.outputs.start_recording(&self.settings) {
                Ok(p) => self.notify(trf!("Recording to {path}", path = p.display()), false),
                Err(e) => self.notify(trf!("Can't start recording: {e}", e), true),
            }
        }
    }

    fn poll_outputs(&mut self) {
        self.engine.outputs.poll();
        let err = self.engine.outputs.state.last_error.lock().clone();
        if let (Some(e), true) = (&err, err != self.last_error_seen) {
            self.notify(e.clone(), true);
        }
        self.last_error_seen = err;
        let bytes = self.engine.outputs.state.stream.lock().as_ref().map(|s| s.bytes_sent.load(Ordering::Relaxed)).unwrap_or(0);
        let el = self.bitrate.0.elapsed();
        if el >= Duration::from_secs(1) {
            let kbps = bytes.saturating_sub(self.bitrate.1) as f32 * 8.0 / el.as_secs_f32() / 1000.0;
            self.bitrate = (Instant::now(), bytes, if bytes == 0 { 0.0 } else { kbps });
        }
        if self.cpu_at.elapsed() >= Duration::from_secs(1) {
            self.sys.refresh_cpu_usage();
            self.cpu = self.sys.global_cpu_usage();
            self.cpu_at = Instant::now();
        }
    }

    pub(crate) fn stream_state(&self) -> Option<StreamState> {
        self.engine.outputs.state.stream.lock().as_ref().map(|s| s.state.lock().clone())
    }

    // -- the window's own events --------------------------------------------------------------

    /// Before every frame. True when what is on screen has to be rebuilt.
    fn poll(&mut self, _seconds: f64, tx: &mut Tx) -> bool {
        self.poll_outputs();
        let before = self.notices.len();
        self.notices.retain(|n| n.at.elapsed() < Duration::from_secs(if n.error { 12 } else { 6 }));
        self.poll_devices();
        self.sync_engine();
        self.sync_menu();
        self.move_meters();
        // Numbers and timers: a few times a second is as fast as anyone reads them.
        let stale = self.refreshed.elapsed() >= Duration::from_millis(250);
        if stale {
            self.refreshed = Instant::now();
        }
        // Keep the clock going when nothing else redraws the window.
        tx.wake_after(Duration::from_millis(250));
        stale || before != self.notices.len()
    }

    /// Give the system's menu bar (where there is one) the menus as they are now.
    fn sync_menu(&mut self) {
        let key = menus::MenuKey::of(self);
        if self.menu_shown.as_ref() == Some(&key) {
            return;
        }
        if let Some(app) = self.app.lock().clone() {
            // "Unsupported" is what systems without a menu bar answer: the window has its own.
            if let Err(e) = app.set_menu(menus::items(self)) {
                log::debug!("menu bar: {e:?}");
            }
        }
        self.menu_shown = Some(key);
    }

    fn on_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        !tx.text_focused() && self.stage.hovered && self.stage_key(e)
    }

    fn ask_to_close(&mut self) -> CloseResponse {
        if self.engine.outputs.active() {
            self.confirm_exit = true;
            return CloseResponse::Defer;
        }
        CloseResponse::Close
    }

    /// The window is going, one way or another: save, and stop everything.
    fn finish(&mut self) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        self.save_collection();
        let _ = crate::config::save_settings(&self.settings);
        if let Some(p) = self.placement {
            crate::config::save_placement(&p);
        }
        self.engine.shutdown();
        // The sources (and their browsers) are gone with the engine.
        #[cfg(feature = "browser")]
        crate::sources::browser::shutdown();
    }

    /// A GPU / API that can't drive this window must not lock the user out: go back to automatic
    /// selection, save that, and start again.
    fn open_failed(&mut self, reason: &str, tx: &mut Tx) {
        let auto = crate::model::PreviewSettings { vsync: self.settings.preview.vsync, ..Default::default() };
        if self.settings.preview == auto {
            log::error!("could not open the window: {reason}");
            return;
        }
        log::error!("could not open the window with preview GPU {:?} / {:?}: {reason}; falling back to Auto", self.settings.preview.adapter, self.settings.preview.backend);
        self.settings.preview = auto;
        let _ = crate::config::save_settings(&self.settings);
        tx.relaunch();
    }

    pub(crate) fn kit(&self) -> &Kit {
        &self.kits[(self.settings.appearance == Appearance::Dark) as usize]
    }
}

/// The interface language: the one chosen, or the system's (read once).
fn language(s: &Settings) -> crate::i18n::Lang {
    static SYSTEM: std::sync::OnceLock<crate::i18n::Lang> = std::sync::OnceLock::new();
    s.language.unwrap_or_else(|| *SYSTEM.get_or_init(crate::i18n::Lang::system))
}

// -- view -----------------------------------------------------------------------------------------

fn view(s: &Studio, cx: &mut Cx<Studio>) -> El {
    let mut u = Ui { k: s.kit(), layer: Vec::new() };
    cx.caption_color(u.k.c.text_muted);
    let menu = Menubar::native("menubar", &menus::items(s), &s.menubar, |s: &mut Studio| &mut s.menubar, cx).map(|m| m.gap(0.0).build(u.k, &mut u.layer));
    let bar = s.top_bar(&u, menu, cx.chrome_insets());
    let stage = s.stage_view(&mut u);
    let left = s.left_sidebar(&mut u);
    let right = s.right_sidebar(&mut u);
    let split = SplitView::new(stage)
        .titlebar(false)
        .frame_inset(theme::GAP)
        .sidebar(&s.left, |s: &mut Studio| &mut s.left, left)
        .sidebar_padding(theme::GAP, theme::GAP)
        .inspector(&s.right, |s: &mut Studio| &mut s.right, right)
        .grip_labels(tr!("Scenes"), tr!("Properties"))
        .reduced_motion(cx.is_reduced_motion())
        .build(u.k);
    let body = col().w_full().h_full().children([bar, row().w_full().grow(1.0).min_h(0.0).child(split), s.status(&u)]);
    s.context_menus(&mut u);
    s.settings_view(&mut u);
    s.dialogs(&mut u);
    rune_kit::root(body.fill(u.k.c.bg_deep), u.layer)
}

impl Studio {
    /// The top bar: the menus, the app's name, Go Live and Record, Settings and the panel
    /// toggles. It is the window's title bar too, where the system lets the app draw one.
    fn top_bar(&self, u: &Ui, menu: Option<El>, insets: rune::ChromeInsets) -> El {
        let k = u.k;
        let state = self.stream_state();
        let live_for = self.engine.outputs.state.stream.lock().as_ref().and_then(|s| *s.live_since.lock()).map(|t| t.elapsed());
        let live = match &state {
            Some(StreamState::Live) => fields::button(&trf!("End  {time}", time = hms(live_for.unwrap_or_default())), &icons::CIRCLE_STOP, ButtonVariant::Danger),
            Some(StreamState::Connecting) => fields::button(tr!("Connecting…"), &icons::WIFI, ButtonVariant::Neutral).pressed(true),
            Some(StreamState::Reconnecting { attempt }) => fields::button(&trf!("Reconnecting #{attempt}", attempt), &icons::REFRESH_CW, ButtonVariant::Neutral).pressed(true),
            _ => fields::button(tr!("Go Live"), &icons::RADIO, ButtonVariant::Contrast),
        };
        let rec_for = self.engine.outputs.state.recording.lock().as_ref().map(|r| r.since.elapsed());
        let record: Button = match rec_for {
            Some(d) => fields::button(&trf!("Stop  {time}", time = hms(d)), &icons::SQUARE, ButtonVariant::Danger),
            None => fields::button(tr!("Record"), &icons::CIRCLE_DOT, ButtonVariant::Neutral),
        };
        let panel = |i, label: &str, open: bool| fields::tool(i, label).variant(if open { IconButtonVariant::Ghost } else { IconButtonVariant::GhostMuted });
        WindowTitlebar::from_insets(insets)
            .height(theme::TOP_BAR)
            .leading_padding(theme::GAP + 2.0)
            .trailing_padding(theme::GAP + 2.0)
            .gap(6.0)
            .leading(panel(&icons::PANEL_LEFT, tr!("Scenes and layers panel"), self.left.is_open()).on_press(|s: &mut Studio| s.left.toggle()).build(k).key("toggle-left"))
            .leading(row().children(menu))
            .center(text("LiveBroadcaster").font(k.ty.ui).color(k.c.text_faint).truncate())
            .trailing(live.control_size(ControlSize::Regular).on_press(|s: &mut Studio| s.toggle_stream()).build(k).key("go-live"))
            .trailing(record.control_size(ControlSize::Regular).on_press(|s: &mut Studio| s.toggle_recording()).build(k).key("record"))
            .trailing(fields::tool(&icons::SETTINGS, tr!("Settings")).on_press(|s: &mut Studio| s.open_settings()).build(k).key("open-settings"))
            .trailing(panel(&icons::PANEL_RIGHT, tr!("Audio and properties panel"), self.right.is_open()).on_press(|s: &mut Studio| s.right.toggle()).build(k).key("toggle-right"))
            .build(k)
    }

    /// What is on air, at the top of the stage.
    pub(crate) fn program(&self, u: &Ui) -> El {
        let k = u.k;
        let (label, variant) = match self.stream_state() {
            Some(StreamState::Live) => (tr!("ON AIR"), BadgeVariant::Danger),
            Some(StreamState::Connecting) | Some(StreamState::Reconnecting { .. }) => (tr!("CONNECTING"), BadgeVariant::Warning),
            _ => (tr!("PROGRAM"), BadgeVariant::Neutral),
        };
        let name = self.col.scene(self.col.current_scene).map(|s| s.name.clone()).unwrap_or_default();
        let tab = row().h(26.0).px(10.0).gap(6.0).center_y().min_w(0.0).radius(k.radius.md).fill(k.c.layer_02).children([
            icon(&icons::MONITOR_PLAY, 14.0).color(k.c.icon_muted),
            text(name).font(k.ty.ui_medium).color(k.c.text_base).truncate(),
        ]);
        row().min_w(0.0).gap(8.0).center_y().children([tab, Badge::new(label).variant(variant).build(k)])
    }

    fn status(&self, u: &Ui) -> El {
        let c = &u.k.c;
        let item = |i: &'static rune::Icon, t: String, tint: Option<rune::Color>| {
            let ink = tint.unwrap_or(c.text_muted);
            row().gap(5.0).center_y().children([icon(i, 12.0).color(ink), text(t).font(theme::digits(u.k.ty.small)).color(ink).truncate()])
        };
        let message = match self.notices.last() {
            Some(n) if n.error => item(&icons::TRIANGLE_ALERT, n.text.clone(), Some(c.danger.fg)),
            Some(n) => item(&icons::INFO, n.text.clone(), Some(c.text_base)),
            None => item(&icons::CHECK, tr!("Ready").into(), None),
        };
        let stats = &self.engine.shared.stats;
        let (fps, target) = (stats.fps.get(), self.settings.video.fps);
        let mut items = vec![
            item(&icons::GAUGE, format!("{fps:.1} / {target} fps"), (fps + 0.5 < target as f32).then_some(c.warning.fg)),
            item(&icons::TIMER, format!("{:.1} ms", stats.render_ms.get()), None),
            item(&icons::CPU, format!("CPU {:.0}%", self.cpu), None),
        ];
        if self.engine.outputs.active() {
            let skipped = self.engine.shared.taps.skipped_frames.load(Ordering::Relaxed);
            let ms = format!("{:.1}", self.engine.outputs.state.encode_ms.get());
            items.push(item(&icons::ACTIVITY, trf!("enc {ms} ms · lag {skipped}", ms, skipped), (skipped > 0).then_some(c.warning.fg)));
        }
        if let Some(s) = self.engine.outputs.state.stream.lock().as_ref() {
            let dropped = s.frames_dropped.load(Ordering::Relaxed);
            let kbps = format!("{:.0}", self.bitrate.2);
            items.push(item(&icons::UPLOAD, trf!("{kbps} kb/s · dropped {dropped}", kbps, dropped), Some(if dropped > 0 { c.warning.fg } else { c.success.fg })));
        }
        row().w_full().h(24.0).pb(2.0).px(14.0).gap(16.0).center_y().children([
            row().key("message").grow(1.0).min_w(0.0).live_region(rune::LiveRegion::Polite).child(message),
            row().key("numbers").gap(16.0).center_y().children(items),
        ])
    }
}

pub(crate) fn hms(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
