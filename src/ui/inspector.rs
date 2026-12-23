//! The Properties tab: the inspected source's settings (edits apply live — the engine
//! restarts a source whenever its settings change), media transport, and the selected layer's
//! transform.

use std::sync::atomic::Ordering;

use rune::{col, icon, row, text, El, Tx};
use rune_kit::{Badge, BadgeVariant, ButtonVariant, Divider, IconButtonVariant, Slider};

use super::fields::{self, color, exts, hint, number, pair, path_field, prop, section, segmented, select, slider, switch, text_area, text_input, tool, warning, whole, Ui};
use super::stage::ItemAction;
use super::{icons, Studio};
use crate::model::{BrowserSettings, Id, MonitorMode, SceneItem, SourceConfig, SourceKind, TextAlign, TextSettings};
use crate::sources::media::{MediaCommand, MediaControl};

/// Device lists, read when a capture source is inspected (Refresh re-reads them).
#[derive(Default)]
struct Devices {
    #[cfg(windows)]
    monitors: Vec<crate::sources::display::MonitorInfo>,
    #[cfg(windows)]
    windows: Vec<crate::sources::window::WindowInfo>,
    #[cfg(windows)]
    cameras: Vec<crate::sources::camera::CameraInfo>,
    inputs: Vec<(String, String)>,
    outputs: Vec<(String, String)>,
    #[cfg(windows)]
    apps: Vec<crate::sources::app_audio::AppInfo>,
}

impl Devices {
    fn load(kind: &SourceKind) -> Devices {
        let mut d = Devices::default();
        match kind {
            #[cfg(windows)]
            SourceKind::Display { .. } => d.monitors = crate::sources::display::list_monitors(),
            #[cfg(windows)]
            SourceKind::Window { .. } => d.windows = crate::sources::window::list_windows(),
            #[cfg(windows)]
            SourceKind::Camera { .. } => d.cameras = crate::sources::camera::list_cameras(),
            SourceKind::AudioInput { .. } => d.inputs = crate::sources::list_input_devices(),
            SourceKind::AudioOutput { .. } => d.outputs = crate::sources::list_output_devices(),
            #[cfg(windows)]
            SourceKind::AppAudio { .. } => d.apps = crate::sources::app_audio::list_apps(),
            _ => {}
        }
        d
    }
}

/// A browser source being edited: which, what it was, and what it will be. (A browser restarts
/// on every change, so its edits wait for Apply.)
struct BrowserDraft {
    id: Id,
    base: BrowserSettings,
    draft: BrowserSettings,
}

#[derive(Default)]
pub struct InspectorState {
    devices: Devices,
    /// The source `devices` was loaded for (None: reload).
    devices_for: Option<Id>,
    /// Where the playback slider is being dragged to, in seconds.
    seek: Option<f32>,
    browser: Option<BrowserDraft>,
}

/// A setter for one kind of source: `set!(id, SourceKind::Image { path } => |v| *path = v)`.
macro_rules! set {
    ($id:expr, $pat:pat => |$v:ident| $body:expr) => {{
        let id = $id;
        move |s: &mut Studio, $v| {
            if let Some($pat) = s.col.source_mut(id).map(|s| &mut s.kind) {
                $body;
            }
        }
    }};
}

fn mmss(s: f32) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

impl Studio {
    /// Show a source in Properties, with fresh device lists.
    pub(super) fn inspect_source(&mut self, id: Id) {
        self.inspect = Some(id);
        self.inspector.devices_for = None;
        self.inspector.seek = None;
    }

    /// Read the device lists the inspected source needs, once.
    pub(super) fn poll_devices(&mut self) {
        let Some(id) = self.inspect.filter(|id| self.inspector.devices_for != Some(*id)) else { return };
        if let Some(src) = self.col.source(id) {
            self.inspector.devices = Devices::load(&src.kind);
            self.inspector.devices_for = Some(id);
        }
    }

    pub(super) fn properties_tab(&self, u: &mut Ui) -> El {
        let Some(src) = self.inspect.and_then(|id| self.col.source(id)) else {
            return fields::empty(u, &icons::SLIDERS_HORIZONTAL, tr!("Nothing selected"), tr!("Select a layer, or the slider icon on an audio channel"));
        };
        let k = u.k;
        let id = src.id;
        let rt = self.engine.runtime(id);
        let mut out: Vec<El> = Vec::new();

        // Header: icon, editable name, type.
        let name = text_input(self, &format!("name-{id}"), &src.name, move |s, v| {
            if let Some(src) = s.col.source_mut(id) {
                src.name = v;
            }
        });
        out.push(row().w_full().gap(10.0).center_y().children([
            row().size(32.0, 32.0).center().radius(k.radius.md).fill(k.c.layer_01).child(icon(src.kind.icon(), 16.0).color(k.c.text_base)),
            row().grow(1.0).min_w(0.0).child(name.label(src.kind.type_name()).build(k)),
        ]));
        let mut facts = row().w_full().gap(6.0).center_y().child(text(src.kind.type_name()).font(k.ty.text_xsmall).color(k.c.text_muted).grow(1.0).min_w(0.0).truncate());
        if let Some((w, h)) = rt.as_ref().and_then(|r| r.shared.video.size()) {
            facts = facts.child(Badge::new(format!("{w} × {h}")).variant(BadgeVariant::Neutral).build(k));
            if rt.as_ref().is_some_and(|r| r.shared.is_active()) {
                facts = facts.child(Badge::new(tr!("ON AIR")).variant(BadgeVariant::Success).build(k));
            }
        }
        out.push(facts);
        if let Some(e) = rt.as_ref().and_then(|r| r.shared.error()) {
            out.push(rune_kit::Callout::warning().description(e).build(k));
        }

        out.push(section(u, tr!("Source")));
        self.source_section(u, src, &mut out);

        if src.kind.has_audio() {
            out.push(Divider::horizontal().build(k));
            out.push(section(u, tr!("Audio")));
            self.monitor_section(u, src, &mut out);
        }
        if let (SourceKind::Media(_), Some(ctl)) = (&src.kind, rt.as_ref().and_then(|r| r.shared.media.as_ref())) {
            out.push(Divider::horizontal().build(k));
            out.push(section(u, tr!("Playback")));
            self.playback_section(u, id, ctl, rt.as_ref().is_some_and(|r| r.shared.is_active()), &mut out);
        }
        // Transform of the selected layer.
        let item = self.selected_item.and_then(|i| self.col.scene(self.col.current_scene)?.items.iter().find(|it| it.id == i && it.source == id));
        if let Some(item) = item.filter(|_| src.kind.has_video()) {
            out.push(Divider::horizontal().build(k));
            out.push(section(u, tr!("Transform")));
            self.transform_section(u, item, &mut out);
        }

        out.push(Divider::horizontal().build(k));
        out.push(section(u, tr!("Source actions")));
        let mut actions = row().gap(8.0);
        if matches!(
            src.kind,
            SourceKind::Display { .. } | SourceKind::Window { .. } | SourceKind::Camera { .. } | SourceKind::AudioInput { .. } | SourceKind::AudioOutput { .. } | SourceKind::AppAudio { .. }
        ) {
            actions = actions.child(fields::button(tr!("Refresh"), &icons::REFRESH_CW, ButtonVariant::Neutral).on_press(|s: &mut Studio| s.inspector.devices_for = None).build(k).key("refresh"));
        }
        out.push(actions.child(fields::button(tr!("Restart"), &icons::ROTATE_CCW, ButtonVariant::Neutral).on_press(move |s: &mut Studio| s.engine.restart_source(id)).build(k).key("restart")));
        col().key(format!("source-{id}")).w_full().gap(10.0).children(out)
    }

    fn source_section(&self, u: &mut Ui, src: &SourceConfig, out: &mut Vec<El>) {
        let id = src.id;
        let key = |name: &str| format!("{name}-{id}");
        match &src.kind {
            SourceKind::Color { color: c, width, height } => {
                let well = color(u, self, &key("color"), tr!("Color"), *c, set!(id, SourceKind::Color { color, .. } => |v| *color = v));
                out.push(prop(u, tr!("Color"), well));
                let w = whole(u, self, &key("w"), *width, 1..=8192, "px", set!(id, SourceKind::Color { width, .. } => |v| *width = v));
                let h = whole(u, self, &key("h"), *height, 1..=8192, "px", set!(id, SourceKind::Color { height, .. } => |v| *height = v));
                out.push(prop(u, tr!("Size"), pair(u, w, h)));
            }
            SourceKind::Image { path } => {
                let f = path_field(
                    u,
                    &key("image"),
                    path,
                    tr!("Select image"),
                    || vec![(tr!("Images").into(), exts(&["png", "jpg", "jpeg", "bmp", "gif", "webp"]))],
                    set!(id, SourceKind::Image { path } => |v| *path = v),
                );
                out.push(prop(u, tr!("Image"), f));
            }
            SourceKind::Text(t) => self.text_section(u, id, t, out),
            SourceKind::Browser(b) => self.browser_section(u, id, b, out),
            SourceKind::Media(m) => {
                let f = path_field(
                    u,
                    &key("media"),
                    &m.path,
                    tr!("Select media"),
                    || vec![("Media (MKFF)".into(), mkff_codecs::supported_extensions().map(str::to_string).collect()), (tr!("All files").into(), exts(&["*"]))],
                    set!(id, SourceKind::Media(m) => |v| m.path = v),
                );
                out.push(prop(u, tr!("File"), f));
                out.push(prop(u, tr!("Loop"), switch(u, &key("loop"), tr!("Loop"), m.looping, None, set!(id, SourceKind::Media(m) => |v| m.looping = v))));
                out.push(prop(u, tr!("Restart"), switch(u, &key("restart"), tr!("Restart"), m.restart_on_activate, Some(tr!("when shown on air")), set!(id, SourceKind::Media(m) => |v| m.restart_on_activate = v))));
                out.push(prop(u, tr!("At end"), switch(u, &key("hold"), tr!("At end"), m.hold_last_frame, Some(tr!("keep last frame")), set!(id, SourceKind::Media(m) => |v| m.hold_last_frame = v))));
                out.push(prop(u, tr!("Audio"), switch(u, &key("audio"), tr!("Audio"), m.audio, Some(tr!("play through the mixer")), set!(id, SourceKind::Media(m) => |v| m.audio = v))));
                let speed = slider(u, &key("speed"), tr!("Speed"), m.speed_percent as f32, 25.0..=200.0, 1.0, format!("{} %", m.speed_percent), set!(id, SourceKind::Media(m) => |v| m.speed_percent = v.round() as u32));
                out.push(prop(u, tr!("Speed"), speed));
            }
            #[cfg(windows)]
            SourceKind::Display { monitor, cursor } => {
                let label = |i: usize, d: &crate::sources::display::MonitorInfo| trf!("{n}: {w}×{h} at {x},{y}{primary}", n = i + 1, w = d.width, h = d.height, x = d.x, y = d.y, primary = if d.primary { tr!(" · Primary") } else { "" });
                let options = self.inspector.devices.monitors.iter().enumerate().map(|(i, d)| (i.to_string(), label(i, d), true)).collect();
                let shown = trf!("Display {n}", n = *monitor + 1);
                let list = select(u, self, &key("monitor"), options, &monitor.to_string(), &shown, None, set!(id, SourceKind::Display { monitor, .. } => |v| *monitor = v.parse().unwrap_or(0)));
                out.push(prop(u, tr!("Display"), list));
                out.push(prop(u, tr!("Cursor"), switch(u, &key("cursor"), tr!("Cursor"), *cursor, None, set!(id, SourceKind::Display { cursor, .. } => |v| *cursor = v))));
            }
            #[cfg(windows)]
            SourceKind::Window { target, cursor, method } => {
                use crate::model::CaptureMethod as M;
                // The windows have no id of their own that lasts: the list's order is.
                let windows: Vec<_> = self.inspector.devices.windows.iter().map(|w| w.target.clone()).collect();
                let options = self.inspector.devices.windows.iter().enumerate().map(|(i, w)| (i.to_string(), w.label(), true)).collect();
                let current = windows.iter().position(|w| w == target).map(|i| i.to_string()).unwrap_or_default();
                let shown = if target.title.is_empty() { tr!("Select a window").to_string() } else { format!("[{}] {}", target.exe, target.title) };
                let list = select(
                    u,
                    self,
                    &key("window"),
                    options,
                    &current,
                    &shown,
                    None,
                    set!(id, SourceKind::Window { target, .. } => |v| if let Some(w) = v.parse::<usize>().ok().and_then(|i| windows.get(i)) {
                        *target = w.clone();
                    }),
                );
                out.push(prop(u, tr!("Window"), list));
                out.push(prop(u, tr!("Cursor"), switch(u, &key("cursor"), tr!("Cursor"), *cursor, None, set!(id, SourceKind::Window { cursor, .. } => |v| *cursor = v))));
                let methods = segmented(u, &key("method"), &[(M::Auto, tr!("Auto")), (M::Wgc, tr!("Graphics Capture")), (M::Gdi, tr!("GDI"))], *method, set!(id, SourceKind::Window { method, .. } => |v| *method = v));
                out.push(prop(u, tr!("Method"), methods.build(u.k)));
                if *method == M::Gdi {
                    out.push(hint(u, tr!("GDI makes the window redraw for every frame: slow, and GPU-heavy windows may lag.")));
                }
            }
            #[cfg(windows)]
            SourceKind::Camera { device, device_name, format } => {
                let cameras: Vec<(String, String)> = self.inspector.devices.cameras.iter().map(|c| (c.link.clone(), c.name.clone())).collect();
                let options = cameras.iter().map(|(l, n)| (l.clone(), n.clone(), true)).collect();
                let shown = if device_name.is_empty() { tr!("Select a device").to_string() } else { device_name.clone() };
                let none = cameras.is_empty();
                let list = select(
                    u,
                    self,
                    &key("camera"),
                    options,
                    device,
                    &shown,
                    None,
                    set!(id, SourceKind::Camera { device, device_name, format } => |v| if let Some((l, n)) = cameras.iter().find(|c| c.0 == v && v != device.as_str()) {
                        *device = l.clone();
                        *device_name = n.clone();
                        *format = None;
                    }),
                );
                out.push(prop(u, tr!("Device"), list));
                if none {
                    out.push(hint(u, tr!("No video capture devices found")));
                }
                let formats = crate::sources::camera::cached_formats(device).unwrap_or_default();
                let fmt = |f: &crate::model::CameraFormat| format!("{}×{} @ {:.2} fps", f.width, f.height, f.fps_num as f64 / f.fps_den.max(1) as f64);
                let mut options = vec![("best".to_string(), tr!("Best up to 1080p").to_string(), true)];
                options.extend(formats.iter().enumerate().map(|(i, f)| (i.to_string(), fmt(f), true)));
                let current = match format {
                    None => "best".to_string(),
                    Some(f) => formats.iter().position(|x| x == f).map(|i| i.to_string()).unwrap_or_default(),
                };
                let shown = format.as_ref().map(fmt).unwrap_or_default();
                let list = select(u, self, &key("format"), options, &current, &shown, None, set!(id, SourceKind::Camera { format, .. } => |v| *format = v.parse::<usize>().ok().and_then(|i| formats.get(i).copied())));
                out.push(prop(u, tr!("Format"), list));
            }
            SourceKind::AudioInput { device } => {
                let list = self.device_select(u, &key("input"), device, &self.inspector.devices.inputs, set!(id, SourceKind::AudioInput { device } => |v| *device = v));
                out.push(prop(u, tr!("Device"), list));
            }
            SourceKind::AudioOutput { device } => {
                let list = self.device_select(u, &key("output"), device, &self.inspector.devices.outputs, set!(id, SourceKind::AudioOutput { device } => |v| *device = v));
                out.push(prop(u, tr!("Device"), list));
                out.push(hint(u, tr!("Captures what this playback device plays (WASAPI loopback).")));
            }
            #[cfg(windows)]
            SourceKind::AppAudio { mode, exe, .. } => {
                use crate::model::AppAudioMode as M;
                let modes = segmented(u, &key("mode"), &[(M::System, tr!("All apps")), (M::Only, tr!("One app")), (M::AllExcept, tr!("All except"))], *mode, set!(id, SourceKind::AppAudio { mode, .. } => |v| *mode = v));
                out.push(prop(u, tr!("Capture"), modes.build(u.k)));
                if *mode != M::System {
                    let apps: Vec<(String, String)> = self.inspector.devices.apps.iter().map(|a| (a.exe.clone(), a.title.clone())).collect();
                    let options = apps.iter().map(|(e, t)| (e.to_ascii_lowercase(), format!("{e} — {t}"), true)).collect();
                    let shown = if exe.is_empty() { tr!("Select an application").to_string() } else { exe.clone() };
                    let list = select(
                        u,
                        self,
                        &key("app"),
                        options,
                        &exe.to_ascii_lowercase(),
                        &shown,
                        None,
                        set!(id, SourceKind::AppAudio { exe, title, .. } => |v| if let Some((e, t)) = apps.iter().find(|a| a.0.eq_ignore_ascii_case(v)) {
                            *exe = e.clone();
                            *title = t.clone();
                        }),
                    );
                    out.push(prop(u, tr!("Application"), list));
                }
                out.push(hint(
                    u,
                    match mode {
                        M::System => tr!("Everything the system plays except LiveBroadcaster itself, whichever device it goes to."),
                        M::Only => tr!("Only this application's sound (with its helper processes); picks it up again when it restarts."),
                        M::AllExcept => tr!("Everything except this application (and LiveBroadcaster)."),
                    },
                ));
            }
            #[cfg(not(windows))]
            _ => out.push(hint(u, tr!("Not available on this platform"))),
        }
    }

    fn device_select(&self, u: &mut Ui, key: &str, device: &Option<String>, list: &[(String, String)], set: impl Fn(&mut Studio, Option<String>) + Clone + 'static) -> El {
        // Ids are never empty, so an empty one can stand for the default.
        let mut options = vec![(String::new(), tr!("System default").to_string(), true)];
        options.extend(list.iter().map(|(i, n)| (i.clone(), n.clone(), true)));
        select(u, self, key, options, device.as_deref().unwrap_or(""), tr!("Unavailable device"), None, move |s, v| set(s, (!v.is_empty()).then(|| v.to_string())))
    }

    fn text_section(&self, u: &mut Ui, id: Id, t: &TextSettings, out: &mut Vec<El>) {
        let k = u.k;
        let key = |name: &str| format!("{name}-{id}");
        let area = text_area(self, &key("text"), &t.text, set!(id, SourceKind::Text(t) => |v| t.text = v)).label(tr!("Text")).disabled(t.from_file.is_some()).build(k).key(key("text"));
        out.push(prop(u, tr!("Text"), area));
        let mut from = col().w_full().gap(6.0).items_start().child(switch(u, &key("from-file"), tr!("From file"), t.from_file.is_some(), None, set!(id, SourceKind::Text(t) => |v| t.from_file = v.then(String::new))));
        if let Some(f) = &t.from_file {
            from = from.child(path_field(u, &key("text-file"), f, tr!("Text file"), || vec![(tr!("Text").into(), exts(&["txt"]))], set!(id, SourceKind::Text(t) => |v| t.from_file = Some(v))));
        }
        out.push(prop(u, tr!("From file"), from));
        let mut font = col().w_full().gap(6.0).items_start().child(path_field(
            u,
            &key("font"),
            &t.font_path,
            tr!("Font"),
            || vec![(tr!("Fonts").into(), exts(&["ttf", "otf", "ttc"]))],
            set!(id, SourceKind::Text(t) => |v| t.font_path = v),
        ));
        if !t.font_path.is_empty() {
            let clear = set!(id, SourceKind::Text(t) => |v| t.font_path = v);
            font = font.child(fields::button(tr!("Use system font"), &icons::ROTATE_CCW, ButtonVariant::Ghost).on_press(move |s: &mut Studio| clear(s, String::new())).build(k).key(key("font-clear")));
        }
        out.push(prop(u, tr!("Font"), font));
        out.push(prop(u, tr!("Size"), slider(u, &key("size"), tr!("Size"), t.size, 8.0..=300.0, 1.0, format!("{:.0} px", t.size), set!(id, SourceKind::Text(t) => |v| t.size = v))));
        let well = color(u, self, &key("ink"), tr!("Color"), t.color, set!(id, SourceKind::Text(t) => |v| t.color = v));
        out.push(prop(u, tr!("Color"), well));
        let align = segmented(u, &key("align"), &[(TextAlign::Left, tr!("Left")), (TextAlign::Center, tr!("Center")), (TextAlign::Right, tr!("Right"))], t.align, set!(id, SourceKind::Text(t) => |v| t.align = v));
        out.push(prop(u, tr!("Align"), align.build(k)));
        let mut outline = col().gap(6.0).items_start().child(switch(u, &key("outline"), tr!("Outline"), t.outline, None, set!(id, SourceKind::Text(t) => |v| t.outline = v)));
        if t.outline {
            let size = number(self, &key("outline-size"), t.outline_size as f64, 0.5..=24.0, 0.5, set!(id, SourceKind::Text(t) => |v| t.outline_size = v as f32)).decimals(1).suffix("px").label(tr!("Outline")).width(Some(96.0)).build(k);
            let ink = color(u, self, &key("outline-ink"), tr!("Outline"), t.outline_color, set!(id, SourceKind::Text(t) => |v| t.outline_color = v));
            outline = outline.child(row().gap(6.0).center_y().children([size.key(key("outline-size")), ink]));
        }
        out.push(prop(u, tr!("Outline"), outline));
        let back = color(u, self, &key("back"), tr!("Background"), t.background, set!(id, SourceKind::Text(t) => |v| t.background = v));
        out.push(prop(u, tr!("Background"), back));
        out.push(prop(u, tr!("Padding"), whole(u, self, &key("padding"), t.padding, 0..=200, "px", set!(id, SourceKind::Text(t) => |v| t.padding = v))));
        out.push(prop(u, tr!("Wrap"), whole(u, self, &key("wrap"), t.wrap_width, 0..=8192, "px", set!(id, SourceKind::Text(t) => |v| t.wrap_width = v))));
    }

    /// Change the draft of the browser source `id`.
    fn edit_browser(&mut self, id: Id, f: impl FnOnce(&mut BrowserSettings)) {
        let Some(SourceKind::Browser(b)) = self.col.source(id).map(|s| &s.kind) else { return };
        let mut d = match self.inspector.browser.take() {
            Some(d) if d.id == id && d.base == *b => d,
            _ => BrowserDraft { id, base: b.clone(), draft: b.clone() },
        };
        f(&mut d.draft);
        self.inspector.browser = Some(d);
    }

    fn apply_browser(&mut self, id: Id) {
        let Some(d) = self.inspector.browser.take().filter(|d| d.id == id) else { return };
        if let Some(SourceKind::Browser(b)) = self.col.source_mut(id).map(|s| &mut s.kind) {
            *b = d.draft;
        }
    }

    fn browser_section(&self, u: &mut Ui, id: Id, b: &BrowserSettings, out: &mut Vec<El>) {
        let k = u.k;
        let key = |name: &str| format!("{name}-{id}");
        let d = self.inspector.browser.as_ref().filter(|d| d.id == id && d.base == *b).map(|d| &d.draft).unwrap_or(b);
        let url = text_input(self, &key("url"), &d.url, move |s, v| s.edit_browser(id, |d| d.url = v))
            .label(tr!("Address"))
            .placeholder(tr!("https://… or a local .html file"))
            .on_submit(move |s: &mut Studio, _: &mut Tx| s.apply_browser(id))
            .build(k);
        let local = tool(&icons::FOLDER_OPEN, tr!("Choose a local page")).variant(IconButtonVariant::Outline).side(28.0).on_press(move |_: &mut Studio, tx: &mut Tx| {
            fields::pick_file(tx, tr!("Select a page"), vec![(tr!("Web pages").into(), exts(&["html", "htm"])), (tr!("All files").into(), exts(&["*"]))], move |s, p| {
                s.edit_browser(id, |d| d.url = p);
                s.apply_browser(id);
            });
        });
        out.push(prop(u, tr!("Address"), row().w_full().gap(6.0).children([row().grow(1.0).min_w(0.0).child(url).key(key("url")), local.build(k).key(key("local"))])));
        let w = whole(u, self, &key("bw"), d.width, 16..=7680, "px", move |s, v| s.edit_browser(id, |d| d.width = v));
        let h = whole(u, self, &key("bh"), d.height, 16..=4320, "px", move |s, v| s.edit_browser(id, |d| d.height = v));
        out.push(prop(u, tr!("Size"), pair(u, w, h)));
        out.push(prop(u, tr!("Frame rate"), whole(u, self, &key("bfps"), d.fps, 1..=60, "fps", move |s, v| s.edit_browser(id, |d| d.fps = v))));
        out.push(prop(u, tr!("Audio"), switch(u, &key("baudio"), tr!("Audio"), d.audio, Some(tr!("play through the mixer")), move |s, v| s.edit_browser(id, |d| d.audio = v))));
        out.push(prop(u, tr!("Off air"), switch(u, &key("bpause"), tr!("Off air"), d.pause_when_hidden, Some(tr!("pause rendering")), move |s, v| s.edit_browser(id, |d| d.pause_when_hidden = v))));
        let css = text_area(self, &key("css"), &d.css, move |s, v| s.edit_browser(id, |d| d.css = v)).label(tr!("Custom CSS")).build(k).key(key("css"));
        out.push(prop(u, tr!("Custom CSS"), css));
        let dirty = d != b;
        out.push(row().gap(8.0).children([
            fields::button(tr!("Apply"), &icons::CHECK, ButtonVariant::Contrast).disabled(!dirty).on_press(move |s: &mut Studio| s.apply_browser(id)).build(k).key(key("apply")),
            fields::button(tr!("Revert"), &icons::ROTATE_CCW, ButtonVariant::Neutral).disabled(!dirty).on_press(|s: &mut Studio| s.inspector.browser = None).build(k).key(key("revert")),
        ]));
    }

    fn monitor_section(&self, u: &mut Ui, src: &SourceConfig, out: &mut Vec<El>) {
        let id = src.id;
        let mode = src.monitor_mode();
        let options = MonitorMode::ALL.iter().enumerate().map(|(i, m)| (i.to_string(), m.name().to_string(), true)).collect();
        let current = MonitorMode::ALL.iter().position(|m| *m == mode).unwrap_or(0).to_string();
        let pick = select(u, self, &format!("monitor-mode-{id}"), options, &current, "", None, move |s, v| {
            if let (Some(src), Some(m)) = (s.col.source_mut(id), v.parse::<usize>().ok().and_then(|i| MonitorMode::ALL.get(i).copied())) {
                src.monitor = Some(m);
            }
        });
        out.push(prop(u, tr!("Monitor"), pick));
        out.push(hint(
            u,
            match mode {
                MonitorMode::Off => tr!("Goes to the stream / recording only; you don't hear it here."),
                MonitorMode::MonitorOnly => tr!("You hear it on the monitoring device (Settings → Audio); it is left out of the stream / recording."),
                MonitorMode::MonitorAndOutput => tr!("You hear it on the monitoring device (Settings → Audio), and it goes to the stream / recording."),
            },
        ));
        if matches!(src.kind, SourceKind::AudioOutput { .. }) && mode.heard() {
            out.push(warning(u, tr!("Monitoring a playback-device capture on that same device feeds it back into itself.")));
        }
    }

    fn with_media(&self, id: Id, f: impl FnOnce(&MediaControl)) {
        if let Some(ctl) = self.engine.runtime(id).as_ref().and_then(|r| r.shared.media.as_ref()) {
            f(ctl);
        }
    }

    fn playback_section(&self, u: &Ui, id: Id, ctl: &MediaControl, active: bool, out: &mut Vec<El>) {
        let k = u.k;
        let info = ctl.info.lock().clone();
        if !info.is_empty() {
            out.push(hint(u, info));
        }
        let dur = ctl.duration_ms.load(Ordering::Relaxed) as f32 / 1000.0;
        let at = self.inspector.seek.unwrap_or(ctl.position_ms.load(Ordering::Relaxed) as f32 / 1000.0);
        let seek = Slider::new(format!("seek-{id}"), if dur > 0.0 { (at / dur).clamp(0.0, 1.0) } else { 0.0 })
            .range(0.0..=1.0)
            .step(0.001)
            .keyboard_step(0.02)
            .label(tr!("Playback"))
            .hide_label()
            .fill()
            .control_size(rune_kit::ControlSize::Mini)
            .value_text(mmss(at))
            .disabled(dur <= 0.0)
            .on_change(move |s: &mut Studio, v, done| {
                s.inspector.seek = (!done).then_some(v * dur);
                if done {
                    s.with_media(id, |ctl| ctl.seek((v * dur) as f64));
                }
            });
        out.push(seek.build(k));
        let paused = ctl.paused.load(Ordering::Relaxed);
        let send = |i: &'static rune::Icon, label: &str, c: MediaCommand, key: &str| {
            tool(i, label).variant(IconButtonVariant::Outline).side(28.0).on_press(move |s: &mut Studio| s.with_media(id, |ctl| ctl.send(c))).build(k).key(format!("{key}-{id}"))
        };
        let play = if paused { send(&icons::PLAY, tr!("Play"), MediaCommand::Play, "play") } else { send(&icons::PAUSE, tr!("Pause"), MediaCommand::Pause, "play") };
        out.push(row().w_full().gap(6.0).center_y().children([
            play,
            send(&icons::SQUARE, tr!("Stop"), MediaCommand::Stop, "stop"),
            send(&icons::ROTATE_CCW, tr!("Restart"), MediaCommand::Restart, "again"),
            row().grow(1.0).justify_end().child(text(format!("{} / {}", mmss(at), mmss(dur))).font(k.ty.text_xsmall).color(k.c.text_muted)),
        ]));
        if !active {
            out.push(hint(u, tr!("Plays while the layer is visible in the program scene.")));
        }
    }

    fn transform_section(&self, u: &Ui, item: &SceneItem, out: &mut Vec<El>) {
        let k = u.k;
        let id = item.id;
        let key = |name: &str| format!("{name}-{id}");
        let field = |name: &str, prefix: &str, label: &str, value: f64, range: std::ops::RangeInclusive<f64>, set: Box<dyn Fn(&mut SceneItem, f64)>| {
            number(self, &key(name), value, range, 1.0, move |s, v| {
                if let Some(it) = s.item_mut(id) {
                    set(it, v);
                }
            })
            .decimals(0)
            .prefix(prefix)
            .label(label)
            .width(Some(96.0))
            .build(k)
            .key(key(name))
        };
        let far = -100_000.0..=100_000.0;
        out.push(prop(
            u,
            tr!("Position"),
            row().gap(6.0).children([
                field("x", "X", tr!("Position"), item.pos[0] as f64, far.clone(), Box::new(|i, v| i.pos[0] = v as f32)),
                field("y", "Y", tr!("Position"), item.pos[1] as f64, far, Box::new(|i, v| i.pos[1] = v as f32)),
            ]),
        ));
        if let Some(sz) = self.source_size(item.source) {
            let [w, h] = item.display_size(sz);
            let cw = sz.0.saturating_sub(item.crop[0] + item.crop[2]).max(1) as f64;
            let ch = sz.1.saturating_sub(item.crop[1] + item.crop[3]).max(1) as f64;
            out.push(prop(
                u,
                tr!("Size"),
                row().gap(6.0).children([
                    field("sw", "W", tr!("Size"), w as f64, 1.0..=16384.0, Box::new(move |i, v| i.scale[0] = (v / cw) as f32)),
                    field("sh", "H", tr!("Size"), h as f64, 1.0..=16384.0, Box::new(move |i, v| i.scale[1] = (v / ch) as f32)),
                ]),
            ));
        }
        let crop = |i: usize, name: &str, prefix: &str| field(name, prefix, tr!("Crop"), item.crop[i] as f64, 0.0..=8192.0, Box::new(move |it, v| it.crop[i] = v as u32));
        out.push(prop(
            u,
            tr!("Crop"),
            col().gap(6.0).children([row().gap(6.0).children([crop(0, "cl", "L"), crop(1, "ct", "T")]), row().gap(6.0).children([crop(2, "cr", "R"), crop(3, "cb", "B")])]),
        ));
        let opacity = slider(u, &key("opacity"), tr!("Opacity"), item.opacity as f32, 0.0..=100.0, 1.0, format!("{} %", item.opacity), move |s, v| {
            if let Some(it) = s.item_mut(id) {
                it.opacity = v.round() as u8;
            }
        });
        out.push(prop(u, tr!("Opacity"), opacity));
        let act = |i: &'static rune::Icon, label: &str, a: ItemAction, name: &str| {
            tool(i, label).variant(IconButtonVariant::Outline).side(28.0).on_press(move |s: &mut Studio| s.item_action(id, a)).build(k).key(key(name))
        };
        out.push(prop(
            u,
            "",
            row().gap(6.0).children([
                act(&icons::MAXIMIZE, tr!("Fit"), ItemAction::Fit, "fit"),
                act(&icons::MAXIMIZE_2, tr!("Stretch"), ItemAction::Stretch, "stretch"),
                act(&icons::MOVE, tr!("Center"), ItemAction::Center, "center"),
                act(&icons::ROTATE_CCW, tr!("Reset"), ItemAction::Reset, "reset"),
            ]),
        ));
    }
}
