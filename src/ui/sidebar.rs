//! Left sidebar: Scenes (switch, rename inline, reorder) and Layers (the current scene's
//! items, top of the stack first, with visibility / lock toggles and an add menu).

use rune::{col, icon, row, El, PointerPress, ScrollSpec, TextEdit, Tx};
use rune_kit::shell::{SidebarRow, SidebarSection};
use rune_kit::{ButtonVariant, IconButtonVariant, Menu, MenuItem, Placement, SplitPane};

use super::fields::{self, empty, menu, tool, Ui};
use super::stage::ItemAction;
use super::theme::{island, GAP};
use super::{icons, Context, Studio};
use crate::model::{Id, SceneItem, SourceKind};

impl Studio {
    pub(super) fn left_sidebar(&self, u: &mut Ui) -> El {
        let scenes = self.scenes_panel(u);
        let layers = self.layers_panel(u);
        // Two islands, with the frame between them as the handle.
        let split = SplitPane::vertical(self.scenes_share, scenes, layers)
            .key("left-split")
            .min_sizes(120.0, 160.0)
            .divider_width(GAP)
            .divider_color(rune::Color::TRANSPARENT)
            .label(tr!("Layers"))
            .on_change(|s: &mut Studio, r| s.scenes_share = r)
            .on_double_press(|s: &mut Studio| s.scenes_share = 0.38)
            .build(u.k);
        col().w_full().h_full().min_h(0.0).pb(GAP).child(split)
    }

    fn scenes_panel(&self, u: &Ui) -> El {
        let k = u.k;
        let count = self.col.scenes.len();
        let current = self.col.scenes.iter().position(|s| s.id == self.col.current_scene).unwrap_or(0);
        let actions = row().gap(2.0).children([
            tool(&icons::CHEVRON_UP, tr!("Move up")).disabled(current == 0).on_press(move |s: &mut Studio| s.move_scene(current, current - 1)).build(k).key("scene-up"),
            tool(&icons::CHEVRON_DOWN, tr!("Move down")).disabled(current + 1 >= count).on_press(move |s: &mut Studio| s.move_scene(current, current + 1)).build(k).key("scene-down"),
            tool(&icons::PLUS, tr!("New scene")).on_press(|s: &mut Studio| s.new_scene()).build(k).key("scene-add"),
        ]);
        let rows = self.col.scenes.iter().enumerate().map(|(i, scene)| {
            let id = scene.id;
            let on = id == self.col.current_scene;
            let name = scene.name.clone();
            let mut r = SidebarRow::new(&scene.name)
                .icon(if on { &icons::MONITOR_PLAY } else { &icons::SQUARE_STACK })
                .detail(scene.items.len().to_string())
                .selected(on)
                .on_select(move |s: &mut Studio, _| s.switch_scene(id))
                .on_double_click(move |s: &mut Studio, _| s.start_rename(id, &name));
            if let Some((_, edit)) = self.rename.as_ref().filter(|(at, _)| *at == id) {
                r = r.renaming(
                    edit,
                    |s: &mut Studio| &mut s.rename.get_or_insert_with(|| (0, TextEdit::new(""))).1,
                    |s: &mut Studio, _| s.commit_rename(),
                    |s: &mut Studio, _| s.rename = None,
                );
            } else {
                r = r.reorder(&self.scene_order, i, count, |s: &mut Studio| &mut s.scene_order, |s: &mut Studio, from, to| s.move_scene(from, to));
            }
            r.build(k).key(format!("scene-{id}")).on_secondary_press(move |s: &mut Studio, at: PointerPress, _: &mut Tx| {
                s.context = Some(Context::Scene(id, at));
            })
        });
        let section = SidebarSection::new(tr!("Scenes")).count(count).action(actions).rows(rows).build(k);
        island(k, col().key("scenes").w_full().h_full().min_h(0.0).px(6.0).py(4.0)).child(col().w_full().h_full().min_h(0.0).scroll(ScrollSpec::default()).child(section))
    }

    /// Fill `menu` with what can be done to a scene.
    pub(super) fn scene_menu(&self, menu: Menu, id: Id) -> Menu {
        let name = self.col.scene(id).map(|s| s.name.clone()).unwrap_or_default();
        menu.label(tr!("Scenes"))
            .item(MenuItem::new(tr!("Rename")).icon(&icons::PENCIL).on_select(move |s: &mut Studio| s.start_rename(id, &name)))
            .item(MenuItem::new(tr!("Duplicate")).icon(&icons::COPY_PLUS).on_select(move |s: &mut Studio| s.duplicate_scene(id)))
            .separator()
            .item(MenuItem::new(tr!("Remove")).icon(&icons::TRASH_2).danger(true).disabled(self.col.scenes.len() <= 1).on_select(move |s: &mut Studio| s.remove_scene(id)))
    }

    pub(super) fn new_scene(&mut self) {
        let id = self.col.add_scene(tr!("Scene"));
        self.col.current_scene = id;
        self.select_item(None);
    }

    fn switch_scene(&mut self, id: Id) {
        if id != self.col.current_scene {
            self.col.current_scene = id;
            self.select_item(None);
        }
    }

    fn move_scene(&mut self, from: usize, to: usize) {
        if from < self.col.scenes.len() && to < self.col.scenes.len() {
            let scene = self.col.scenes.remove(from);
            self.col.scenes.insert(to, scene);
        }
    }

    fn start_rename(&mut self, id: Id, name: &str) {
        let mut edit = TextEdit::new(name);
        edit.set_selection(0, name.len());
        edit.focused = true;
        self.rename = Some((id, edit));
    }

    fn commit_rename(&mut self) {
        let Some((id, edit)) = self.rename.take() else { return };
        let name = edit.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        if self.col.scenes.iter().any(|s| s.id != id && s.name == name) {
            self.notify(trf!("A scene named \"{name}\" already exists", name), true);
        } else if let Some(s) = self.col.scene_mut(id) {
            s.name = name;
        }
    }

    fn remove_scene(&mut self, id: Id) {
        if self.col.scenes.len() <= 1 {
            self.notify(tr!("A collection needs at least one scene"), true);
            return;
        }
        let idx = self.col.scenes.iter().position(|s| s.id == id);
        self.col.scenes.retain(|s| s.id != id);
        if self.col.current_scene == id {
            let i = idx.unwrap_or(0).min(self.col.scenes.len() - 1);
            self.col.current_scene = self.col.scenes[i].id;
        }
        self.col.prune_orphans();
        self.select_item(None);
    }

    fn duplicate_scene(&mut self, id: Id) {
        let Some(src) = self.col.scene(id).cloned() else { return };
        let new_id = self.col.add_scene(&src.name);
        let items: Vec<_> = src
            .items
            .iter()
            .map(|i| {
                let mut i = i.clone();
                i.id = self.col.alloc_id();
                i
            })
            .collect();
        if let Some(s) = self.col.scene_mut(new_id) {
            s.items = items;
        }
    }

    // -- layers ---------------------------------------------------------------------------------

    fn layers_panel(&self, u: &mut Ui) -> El {
        let k = u.k;
        let items: &[SceneItem] = self.col.scene(self.col.current_scene).map(|s| s.items.as_slice()).unwrap_or_default();
        let selected = self.selected_item;
        let remove = tool(&icons::TRASH_2, tr!("Remove layer"))
            .variant(IconButtonVariant::GhostDanger)
            .disabled(selected.is_none())
            .on_press(move |s: &mut Studio| {
                if let Some(id) = selected {
                    s.item_action(id, ItemAction::Remove);
                }
            })
            .build(k)
            .key("layer-remove");
        let add = self.add_layer_menu(menu(self, "add-layer").trigger(tool(&icons::PLUS, tr!("Add layer")).build(k)), items);
        let add = add.build(k, &mut u.layer);
        let rows: Vec<El> = items.iter().rev().filter_map(|it| self.layer_row(u, it)).collect();
        let mut body = col().w_full().child(SidebarSection::new(tr!("Layers")).count(items.len()).action(row().gap(2.0).children([remove, add])).rows(rows).build(k));
        if items.is_empty() {
            let button = fields::button(tr!("Add Layer"), &icons::PLUS, ButtonVariant::Contrast).build(k);
            let add = self.add_layer_menu(menu(self, "add-layer-empty").trigger(button).placement(Placement::Bottom), items).build(k, &mut u.layer);
            body = body.child(empty(u, &icons::LAYERS, tr!("No layers yet"), tr!("Add a display, camera, media file, text …"))).child(row().w_full().justify_center().child(add));
        }
        island(k, col().key("layers").w_full().h_full().min_h(0.0).px(6.0).py(4.0)).child(col().w_full().h_full().min_h(0.0).scroll(ScrollSpec::default()).child(body))
    }

    /// Every kind of source, and the sources other scenes have that this one doesn't.
    fn add_layer_menu(&self, mut m: Menu, items: &[SceneItem]) -> Menu {
        m = m.label(tr!("Add layer")).group_label(tr!("New source"));
        for kind in SourceKind::templates() {
            m = m.item(MenuItem::new(kind.type_name()).icon(kind.icon()).on_select(move |s: &mut Studio| s.add_layer(kind.clone())));
        }
        let existing: Vec<_> = self.col.sources.iter().filter(|s| !items.iter().any(|i| i.source == s.id) && !self.col.global_audio.contains(&s.id)).collect();
        if !existing.is_empty() {
            m = m.separator().group_label(tr!("Existing source"));
        }
        for src in existing {
            let id = src.id;
            m = m.item(MenuItem::new(&src.name).icon(src.kind.icon()).on_select(move |s: &mut Studio| {
                if let Some(item) = s.col.add_item(s.col.current_scene, id) {
                    s.select_item(Some(item));
                }
            }));
        }
        m
    }

    fn add_layer(&mut self, kind: SourceKind) {
        let source = self.col.add_source(kind.type_name(), kind);
        if let Some(item) = self.col.add_item(self.col.current_scene, source) {
            self.select_item(Some(item));
        }
        self.open_properties(source);
    }

    fn layer_row(&self, u: &Ui, it: &SceneItem) -> Option<El> {
        let k = u.k;
        let src = self.col.source(it.source)?;
        let err = self.engine.runtime(it.source).and_then(|r| r.shared.error());
        let (id, source) = (it.id, it.source);
        let toggle = |i: &'static rune::Icon, label: &str, on: bool, a: ItemAction, key: &str| {
            tool(i, label)
                .variant(if on { IconButtonVariant::Ghost } else { IconButtonVariant::GhostMuted })
                .side(22.0)
                .on_press(move |s: &mut Studio| s.item_action(id, a))
                .build(k)
                .key(format!("{key}-{id}"))
        };
        let (lock, lock_label) = if it.locked { (&icons::LOCK, tr!("Unlock")) } else { (&icons::LOCK_OPEN, tr!("Lock")) };
        let (eye, eye_label) = if it.visible { (&icons::EYE, tr!("Hide")) } else { (&icons::EYE_OFF, tr!("Show")) };
        let sign = match &err {
            Some(_) => icon(&icons::TRIANGLE_ALERT, 14.0).color(k.c.warning.icon),
            None => icon(src.kind.icon(), 14.0).color(if it.visible { k.c.text_muted } else { k.c.text_faint }),
        };
        let mut row_el = SidebarRow::new(&src.name)
            .avatar(sign)
            .selected(self.selected_item == Some(id))
            .trailing(row().gap(0.0).children([toggle(lock, lock_label, it.locked, ItemAction::ToggleLock, "lock"), toggle(eye, eye_label, it.visible, ItemAction::ToggleVisible, "eye")]))
            .on_select(move |s: &mut Studio, _| s.select_item(Some(id)))
            .on_double_click(move |s: &mut Studio, _| {
                s.select_item(Some(id));
                s.open_properties(source);
            })
            .build(k)
            .key(format!("layer-{id}"))
            .on_secondary_press(move |s: &mut Studio, at: PointerPress, _: &mut Tx| {
                s.select_item(Some(id));
                s.context = Some(Context::Layer(Some(id), at));
            });
        if !it.visible {
            row_el = row_el.dim(0.6);
        }
        if let Some(e) = err {
            row_el = row_el.help(e);
        }
        Some(row_el)
    }
}
