//! The stage: the program picture with OBS-style editing — click to select, drag to move (snaps
//! to edges / centre, Ctrl disables), drag handles to resize (corners keep the aspect ratio, Shift
//! frees it), arrows nudge, right-click for the item menu — and the transition bar under it.

use rune::{col, el, icon, row, text, Cursor, Drag, El, Key, KeyEvent, Phase, PointerEvent, Tx};
use rune_kit::{Badge, BadgeVariant, Menu, MenuItem};

use super::fields::{number, segmented, tool, Ui};
use super::theme::HEADER;
use super::{icons, screen, Context, Studio};
use crate::model::{Id, SceneItem, TransitionKind};

/// A point, in canvas pixels or stage points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pt {
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn contains(&self, p: Pt) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }

    /// The point at fractions `(fx, fy)` of it.
    fn at(&self, fx: f32, fy: f32) -> Pt {
        Pt { x: self.x + self.w * fx, y: self.y + self.h * fy }
    }
}

#[derive(Clone, Copy, Debug)]
enum DragMode {
    Move,
    /// Handle position as fractions of the rectangle (0, ½, 1).
    Resize { hx: f32, hy: f32 },
}

#[derive(Clone, Debug)]
struct ItemDrag {
    item: Id,
    mode: DragMode,
    start_mouse: Pt,
    start_pos: [f32; 2],
    start_size: [f32; 2],
    src: (u32, u32),
    /// The item as it was, to put back when the drag is cancelled.
    before: SceneItem,
}

/// What the pointer is over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hover {
    #[default]
    Nothing,
    Item(Id),
    Handle(f32, f32),
}

/// The stage's own state.
#[derive(Default)]
pub struct Stage {
    /// Size of the area the canvas is fitted in, in points.
    area: (f32, f32),
    /// The pointer is over it: arrows and Delete act on the selected layer.
    pub hovered: bool,
    hover: Hover,
    drag: Option<ItemDrag>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemAction {
    Reset,
    Fit,
    Stretch,
    Center,
    Up,
    Down,
    Top,
    Bottom,
    ToggleVisible,
    ToggleLock,
    Remove,
}

const HANDLES: [(f32, f32); 8] = [(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (1.0, 0.5), (1.0, 1.0), (0.5, 1.0), (0.0, 1.0), (0.0, 0.5)];
/// Space around the canvas.
const MARGIN: f32 = 14.0;

/// Fit the item inside the canvas keeping its aspect ratio, centred.
pub fn fit_item(item: &mut SceneItem, src: (u32, u32), canvas: (f32, f32)) {
    let w = src.0.saturating_sub(item.crop[0] + item.crop[2]).max(1) as f32;
    let h = src.1.saturating_sub(item.crop[1] + item.crop[3]).max(1) as f32;
    let s = (canvas.0 / w).min(canvas.1 / h);
    item.scale = [s, s];
    item.pos = [((canvas.0 - w * s) / 2.0).round(), ((canvas.1 - h * s) / 2.0).round()];
}

impl Studio {
    pub(crate) fn source_size(&self, source: Id) -> Option<(u32, u32)> {
        self.engine.runtime(source).and_then(|r| r.shared.video.size())
    }

    /// Canvas rectangle of an item, when its source has a picture.
    fn item_rect(&self, item: &SceneItem) -> Option<Rect> {
        let size = self.source_size(item.source)?;
        let [w, h] = item.display_size(size);
        Some(Rect { x: item.pos[0], y: item.pos[1], w, h })
    }

    fn items(&self) -> &[SceneItem] {
        self.col.scene(self.col.current_scene).map(|s| s.items.as_slice()).unwrap_or_default()
    }

    fn selected(&self) -> Option<&SceneItem> {
        self.selected_item.and_then(|id| self.items().iter().find(|i| i.id == id))
    }

    pub(crate) fn item_mut(&mut self, id: Id) -> Option<&mut SceneItem> {
        let scene = self.col.current_scene;
        self.col.scene_mut(scene)?.items.iter_mut().find(|i| i.id == id)
    }

    pub(crate) fn item_action(&mut self, item_id: Id, action: ItemAction) {
        let canvas = (self.settings.video.width as f32, self.settings.video.height as f32);
        let scene_id = self.col.current_scene;
        let size = self.item_source(item_id).and_then(|s| self.source_size(s));
        let Some(scene) = self.col.scene_mut(scene_id) else { return };
        let Some(idx) = scene.items.iter().position(|i| i.id == item_id) else { return };
        match action {
            ItemAction::Reset => {
                let it = &mut scene.items[idx];
                it.pos = [0.0, 0.0];
                it.scale = [1.0, 1.0];
                it.crop = [0; 4];
            }
            ItemAction::Fit => {
                if let Some(sz) = size {
                    fit_item(&mut scene.items[idx], sz, canvas);
                }
            }
            ItemAction::Stretch => {
                if let Some(sz) = size {
                    let it = &mut scene.items[idx];
                    let w = sz.0.saturating_sub(it.crop[0] + it.crop[2]).max(1) as f32;
                    let h = sz.1.saturating_sub(it.crop[1] + it.crop[3]).max(1) as f32;
                    it.scale = [canvas.0 / w, canvas.1 / h];
                    it.pos = [0.0, 0.0];
                }
            }
            ItemAction::Center => {
                if let Some(sz) = size {
                    let it = &mut scene.items[idx];
                    let [w, h] = it.display_size(sz);
                    it.pos = [((canvas.0 - w) / 2.0).round(), ((canvas.1 - h) / 2.0).round()];
                }
            }
            // The list is bottom → top, so "up" moves towards the end.
            ItemAction::Up => {
                if idx + 1 < scene.items.len() {
                    scene.items.swap(idx, idx + 1);
                }
            }
            ItemAction::Down => {
                if idx > 0 {
                    scene.items.swap(idx, idx - 1);
                }
            }
            ItemAction::Top => {
                let it = scene.items.remove(idx);
                scene.items.push(it);
            }
            ItemAction::Bottom => {
                let it = scene.items.remove(idx);
                scene.items.insert(0, it);
            }
            ItemAction::ToggleVisible => scene.items[idx].visible ^= true,
            ItemAction::ToggleLock => scene.items[idx].locked ^= true,
            ItemAction::Remove => {
                scene.items.remove(idx);
                if self.selected_item == Some(item_id) {
                    self.selected_item = None;
                }
                self.col.prune_orphans();
            }
        }
    }

    /// Fill `menu` with what can be done to a layer (stage and Layers list).
    pub(crate) fn layer_menu(&self, menu: Menu, item: &SceneItem) -> Menu {
        let id = item.id;
        let source = item.source;
        let has_video = self.col.source(source).is_some_and(|s| s.kind.has_video());
        let act = |i: &'static rune::Icon, label: &str, a: ItemAction| MenuItem::new(label).icon(i).on_select(move |s: &mut Studio| s.item_action(id, a));
        let mut m = menu
            .item(MenuItem::new(tr!("Properties")).icon(&icons::SLIDERS_HORIZONTAL).on_select(move |s: &mut Studio| {
                s.select_item(Some(id));
                s.open_properties(source);
            }))
            .separator();
        if has_video {
            m = m
                .item(act(&icons::MAXIMIZE, tr!("Fit to Canvas"), ItemAction::Fit))
                .item(act(&icons::MAXIMIZE_2, tr!("Stretch to Canvas"), ItemAction::Stretch))
                .item(act(&icons::MOVE, tr!("Center"), ItemAction::Center))
                .item(act(&icons::ROTATE_CCW, tr!("Reset Transform"), ItemAction::Reset))
                .separator();
        }
        let (eye, eye_label) = if item.visible { (&icons::EYE_OFF, tr!("Hide")) } else { (&icons::EYE, tr!("Show")) };
        let (lock, lock_label) = if item.locked { (&icons::LOCK_OPEN, tr!("Unlock")) } else { (&icons::LOCK, tr!("Lock")) };
        m.item(act(&icons::ARROW_UP_TO_LINE, tr!("Bring to Front"), ItemAction::Top))
            .item(act(&icons::CHEVRON_UP, tr!("Move Up"), ItemAction::Up))
            .item(act(&icons::CHEVRON_DOWN, tr!("Move Down"), ItemAction::Down))
            .item(act(&icons::ARROW_DOWN_TO_LINE, tr!("Send to Back"), ItemAction::Bottom))
            .separator()
            .item(act(eye, eye_label, ItemAction::ToggleVisible))
            .item(act(lock, lock_label, ItemAction::ToggleLock))
            .separator()
            .item(act(&icons::TRASH_2, tr!("Remove"), ItemAction::Remove).shortcut("Del").danger(true))
    }

    // -- geometry -------------------------------------------------------------------------------

    /// The canvas in the stage (points), and points per canvas pixel.
    fn canvas(&self) -> (Rect, f32) {
        let (cw, ch) = (self.settings.video.width as f32, self.settings.video.height as f32);
        let (aw, ah) = self.stage.area;
        let scale = ((aw - 2.0 * MARGIN) / cw).min((ah - 2.0 * MARGIN) / ch).max(0.01);
        let (w, h) = (cw * scale, ch * scale);
        (Rect { x: ((aw - w) / 2.0).round(), y: ((ah - h) / 2.0).round(), w, h }, scale)
    }

    fn to_canvas(&self, p: Pt) -> Pt {
        let (r, scale) = self.canvas();
        Pt { x: (p.x - r.x) / scale, y: (p.y - r.y) / scale }
    }

    fn to_stage(&self, r: Rect) -> Rect {
        let (c, scale) = self.canvas();
        Rect { x: c.x + r.x * scale, y: c.y + r.y * scale, w: r.w * scale, h: r.h * scale }
    }

    /// The topmost visible item at a point of the stage.
    fn hit_item(&self, p: Pt) -> Option<Id> {
        let c = self.to_canvas(p);
        self.items().iter().rev().find(|i| i.visible && self.item_rect(i).is_some_and(|r| r.contains(c))).map(|i| i.id)
    }

    fn hit_handle(&self, p: Pt) -> Option<(f32, f32)> {
        let s = self.selected().filter(|s| !s.locked)?;
        let r = self.to_stage(self.item_rect(s)?);
        HANDLES.iter().copied().find(|(hx, hy)| {
            let h = r.at(*hx, *hy);
            (h.x - p.x).hypot(h.y - p.y) <= 7.0
        })
    }

    // -- pointer and keys -----------------------------------------------------------------------

    fn stage_hover(&mut self, e: PointerEvent, tx: &mut Tx) {
        let p = Pt { x: e.x, y: e.y };
        let hover = match self.hit_handle(p) {
            Some((hx, hy)) => Hover::Handle(hx, hy),
            None => self.hit_item(p).map(Hover::Item).unwrap_or_default(),
        };
        if self.stage.hover == hover && self.stage.hovered {
            tx.live_only();
        }
        self.stage.hovered = true;
        self.stage.hover = hover;
    }

    fn stage_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        let mods = tx.mods();
        match d.phase {
            Phase::Down => {
                let p = Pt { x: d.x, y: d.y };
                let grab = |s: &Studio, it: &SceneItem, mode| {
                    let src = s.source_size(it.source).unwrap_or((1, 1));
                    ItemDrag { item: it.id, mode, start_mouse: s.to_canvas(p), start_pos: it.pos, start_size: it.display_size(src), src, before: it.clone() }
                };
                if let Some((hx, hy)) = self.hit_handle(p) {
                    self.stage.drag = self.selected().map(|it| grab(self, it, DragMode::Resize { hx, hy }));
                    return;
                }
                let hit = self.hit_item(p);
                self.select_item(hit);
                self.stage.drag = self.selected().filter(|it| !it.locked).map(|it| grab(self, it, DragMode::Move));
            }
            Phase::Move => {
                let Some(drag) = self.stage.drag.clone() else { return };
                // A click that shakes a little isn't a move.
                if d.dx.abs().max(d.dy.abs()) < 2.0 && self.item_mut(drag.item).is_some_and(|i| *i == drag.before) {
                    return;
                }
                let at = self.to_canvas(Pt { x: d.x, y: d.y });
                self.apply_drag(&drag, at, mods.ctrl || mods.cmd, mods.shift);
            }
            Phase::Up => {
                let Some(drag) = self.stage.drag.take() else { return };
                if d.escaped() || d.cancelled() {
                    if let Some(it) = self.item_mut(drag.item) {
                        *it = drag.before;
                    }
                }
            }
        }
    }

    fn stage_context(&mut self, e: PointerEvent) {
        if let Some(id) = self.hit_item(Pt { x: e.x, y: e.y }) {
            self.select_item(Some(id));
        }
        self.context = Some(Context::Layer(self.selected_item, e.window()));
    }

    /// Nudge or remove the selected layer.
    pub(super) fn stage_key(&mut self, e: &KeyEvent) -> bool {
        let Some(id) = self.selected_item else { return false };
        if e.mods.cmd || e.mods.alt || e.mods.ctrl {
            return false;
        }
        let step = if e.mods.shift { 10.0 } else { 1.0 };
        let (dx, dy) = match e.key {
            Key::Left => (-step, 0.0),
            Key::Right => (step, 0.0),
            Key::Up => (0.0, -step),
            Key::Down => (0.0, step),
            Key::Delete => {
                self.item_action(id, ItemAction::Remove);
                return true;
            }
            _ => return false,
        };
        if let Some(it) = self.item_mut(id).filter(|i| !i.locked) {
            it.pos[0] += dx;
            it.pos[1] += dy;
        }
        true
    }

    fn apply_drag(&mut self, d: &ItemDrag, m: Pt, no_snap: bool, free_aspect: bool) {
        let canvas = (self.settings.video.width as f32, self.settings.video.height as f32);
        let snap_dist = 10.0 / self.canvas().1.max(0.1) * 0.5 + 4.0;
        let Some(item) = self.item_mut(d.item) else { return };
        let crop_w = d.src.0.saturating_sub(item.crop[0] + item.crop[2]).max(1) as f32;
        let crop_h = d.src.1.saturating_sub(item.crop[1] + item.crop[3]).max(1) as f32;
        match d.mode {
            DragMode::Move => {
                let mut x = d.start_pos[0] + m.x - d.start_mouse.x;
                let mut y = d.start_pos[1] + m.y - d.start_mouse.y;
                if !no_snap {
                    let [w, h] = d.start_size;
                    x = snap(x, w, canvas.0, snap_dist);
                    y = snap(y, h, canvas.1, snap_dist);
                }
                item.pos = [x.round(), y.round()];
            }
            DragMode::Resize { hx, hy } => {
                let [x0, y0] = d.start_pos;
                let [w0, h0] = d.start_size;
                let (left, right) = (x0, x0 + w0);
                let (top, bottom) = (y0, y0 + h0);
                let mut w = if hx == 1.0 {
                    m.x - left
                } else if hx == 0.0 {
                    right - m.x
                } else {
                    w0
                };
                let mut h = if hy == 1.0 {
                    m.y - top
                } else if hy == 0.0 {
                    bottom - m.y
                } else {
                    h0
                };
                // Snap the moving edge to the canvas edges.
                if !no_snap {
                    if hx == 1.0 && (left + w - canvas.0).abs() < snap_dist {
                        w = canvas.0 - left;
                    }
                    if hx == 0.0 && (right - w).abs() < snap_dist {
                        w = right;
                    }
                    if hy == 1.0 && (top + h - canvas.1).abs() < snap_dist {
                        h = canvas.1 - top;
                    }
                    if hy == 0.0 && (bottom - h).abs() < snap_dist {
                        h = bottom;
                    }
                }
                let corner = hx != 0.5 && hy != 0.5;
                if corner && !free_aspect && w0 > 0.0 && h0 > 0.0 {
                    let s = (w / w0).max(h / h0);
                    w = w0 * s;
                    h = h0 * s;
                }
                let w = w.max(4.0);
                let h = h.max(4.0);
                let x = if hx == 0.0 { right - w } else { left };
                let y = if hy == 0.0 { bottom - h } else { top };
                item.scale = [w / crop_w, h / crop_h];
                item.pos = [x, y];
            }
        }
    }

    // -- view -----------------------------------------------------------------------------------

    pub(super) fn stage_view(&self, u: &mut Ui) -> El {
        col().w_full().h_full().min_w(0.0).children([self.stage_header(u), self.preview(u), self.transition_bar(u)])
    }

    /// The scene on the stage, and what can be done to the selected layer.
    fn stage_header(&self, u: &Ui) -> El {
        let k = u.k;
        let mut right = row().gap(4.0).center_y();
        if let Some(id) = self.selected_item {
            right = right
                .child(tool(&icons::MOVE, tr!("Center selected layer")).on_press(move |s: &mut Studio| s.item_action(id, ItemAction::Center)).build(k).key("center-layer"))
                .child(tool(&icons::MAXIMIZE, tr!("Fit selected layer to canvas")).on_press(move |s: &mut Studio| s.item_action(id, ItemAction::Fit)).build(k).key("fit-layer"));
        }
        row().w_full().h(HEADER).px(6.0).gap(8.0).center_y().children([self.program(u), el().grow(1.0), right])
    }

    fn preview(&self, u: &Ui) -> El {
        let c = &u.k.c;
        let cursor = match (self.stage.drag.as_ref().map(|d| d.mode), self.stage.hover) {
            (Some(DragMode::Move), _) => Cursor::Grabbing,
            (Some(DragMode::Resize { hx, hy }), _) | (None, Hover::Handle(hx, hy)) => resize_cursor(hx, hy),
            _ => Cursor::Default,
        };
        let mut stage = el()
            .key("stage")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .clip_rounded(0.0)
            .fill(c.bg_deep)
            .label(tr!("Preview"))
            .focusable(true)
            .cursor(cursor)
            .on_layout(|s: &mut Studio, [_, _, w, h]| s.stage.area = (w, h))
            .on_drag(|s: &mut Studio, d: &mut Drag, tx| s.stage_drag(d, tx))
            .on_pointer_move_local(|s: &mut Studio, e, tx| s.stage_hover(e, tx))
            .on_hover_change(|s: &mut Studio, on, _| {
                s.stage.hovered = on;
                if !on {
                    s.stage.hover = Hover::Nothing;
                }
            })
            .on_double_press(|s: &mut Studio| {
                if let Some(src) = s.selected_item.and_then(|i| s.item_source(i)) {
                    s.open_properties(src);
                }
            })
            .on_secondary_press_local(|s: &mut Studio, e, _| s.stage_context(e));
        if self.stage.area.0 < 2.0 * MARGIN || self.stage.area.1 < 2.0 * MARGIN {
            return stage;
        }
        let (canvas, _) = self.canvas();
        let at = |r: Rect| el().absolute(r.x, r.y).size(r.w.max(0.0), r.h.max(0.0));
        stage = stage
            .child(at(Rect { x: canvas.x - 1.0, y: canvas.y - 1.0, w: canvas.w + 2.0, h: canvas.h + 2.0 }).fill(rune::Color::BLACK).border(1.0, c.border_base))
            .child(at(canvas).key("program").effect(screen::SLOT));
        if self.items().is_empty() {
            let note = text(tr!("Add a layer with + in the Layers panel")).font(u.k.ty.body).color(rune::Color::WHITE.alpha(0.5));
            stage = stage.child(at(canvas).center().child(note));
        }
        if let (Hover::Item(id), None) = (self.stage.hover, &self.stage.drag) {
            let r = self.items().iter().find(|i| i.id == id && Some(id) != self.selected_item).and_then(|i| self.item_rect(i));
            if let Some(r) = r {
                stage = stage.child(at(self.to_stage(r)).border(1.0, c.info.icon.alpha(0.7)));
            }
        }
        if let Some((item, r)) = self.selected().and_then(|i| Some((i, self.item_rect(i)?))) {
            let sr = self.to_stage(r);
            let ink = if item.locked { c.warning.icon } else { c.info.icon };
            stage = stage.child(at(sr).border(1.5, ink));
            if !item.locked {
                stage = stage.children(HANDLES.map(|(hx, hy)| {
                    let p = sr.at(hx, hy);
                    at(Rect { x: p.x - 4.0, y: p.y - 4.0, w: 8.0, h: 8.0 }).radius(2.0).fill(rune::Color::WHITE).border(1.5, ink)
                }));
            }
            // Size readout while dragging.
            if let Some(d) = &self.stage.drag {
                let t = match d.mode {
                    DragMode::Move => format!("{:.0}, {:.0}", item.pos[0], item.pos[1]),
                    DragMode::Resize { .. } => format!("{:.0} × {:.0}", r.w, r.h),
                };
                let badge = Badge::new(t).variant(BadgeVariant::Neutral).build(u.k);
                stage = stage.child(el().absolute(sr.x.max(2.0), (sr.y - 26.0).max(2.0)).child(badge));
            }
        }
        stage
    }

    fn transition_bar(&self, u: &Ui) -> El {
        use TransitionKind as T;
        let k = u.k;
        let fade = self.col.transition == T::Fade;
        let ms = number(self, "transition-ms", self.col.transition_ms as f64, 50.0..=5000.0, 10.0, |s, v| s.col.transition_ms = v as u32)
            .integer()
            .suffix("ms")
            .label(tr!("Transition"))
            .width(Some(92.0))
            .disabled(!fade)
            .build(k)
            .key("transition-ms");
        let kind = segmented(u, "transition", &[(T::Cut, tr!("Cut")), (T::Fade, tr!("Fade"))], self.col.transition, |s, t| s.col.transition = t).icon(0, &icons::SCISSORS).icon(1, &icons::BLEND);
        let v = &self.settings.video;
        let size = Badge::new(format!("{}×{} · {} fps", v.width, v.height, v.fps)).variant(BadgeVariant::Neutral).icon(&icons::MONITOR).build(k);
        row().w_full().h(HEADER).pl(12.0).pr(8.0).gap(10.0).center_y().children([
            icon(&icons::BLEND, 14.0).color(k.c.text_muted),
            text(tr!("Transition")).font(k.ty.text_xsmall).color(k.c.text_muted),
            kind.build(k),
            ms,
            el().grow(1.0),
            size,
        ])
    }

    /// The right-click menu, when one is open.
    pub(super) fn context_menus(&self, u: &mut Ui) {
        let Some(context) = self.context else { return };
        let (menu, at) = match context {
            Context::Scene(id, at) => (self.scene_menu(Menu::new("context"), id), at),
            Context::Layer(item, at) => {
                let menu = Menu::new("context");
                let item = item.and_then(|id| self.items().iter().find(|i| i.id == id));
                (item.map(|i| self.layer_menu(menu.label(tr!("Layers")), i)).unwrap_or_else(|| Menu::new("context").group_label(tr!("No source selected"))), at)
            }
        };
        menu.at(at.x, at.y).open(true).on_close(|s: &mut Studio| s.context = None).build_overlay(u.k, &mut u.layer);
    }
}

fn snap(pos: f32, size: f32, canvas: f32, d: f32) -> f32 {
    let candidates = [(pos, 0.0), (pos + size, canvas), (pos + size / 2.0, canvas / 2.0)];
    for (edge, target) in candidates {
        if (edge - target).abs() < d {
            return pos + (target - edge);
        }
    }
    pos
}

fn resize_cursor(hx: f32, hy: f32) -> Cursor {
    match (hx, hy) {
        (0.5, _) => Cursor::ResizeNs,
        (_, 0.5) => Cursor::ResizeEw,
        (x, y) if x == y => Cursor::ResizeNwse,
        _ => Cursor::ResizeNesw,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_pulls_edges_and_centre() {
        assert_eq!(snap(3.0, 100.0, 1280.0, 8.0), 0.0);
        assert_eq!(snap(1176.0, 100.0, 1280.0, 8.0), 1180.0);
        assert_eq!(snap(593.0, 100.0, 1280.0, 8.0), 590.0);
        assert_eq!(snap(300.0, 100.0, 1280.0, 8.0), 300.0);
    }
}

