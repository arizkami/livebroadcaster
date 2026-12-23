//! The menu bar: the system's own where it has one, else drawn by rune-kit in the window. Both
//! are built from the same items.

use rune::{FileDialogOptions, MenuItem, Tx};

use super::stage::ItemAction;
use super::{RightTab, Studio};
use crate::model::{Appearance, SceneCollection};

/// What the menus' texts and states depend on: the system's bar is rebuilt when it changes.
#[derive(PartialEq)]
pub struct MenuKey {
    lang: crate::i18n::Lang,
    selection: bool,
    tab: RightTab,
    dark: bool,
    streaming: bool,
    recording: bool,
}

impl MenuKey {
    pub fn of(s: &Studio) -> MenuKey {
        MenuKey {
            lang: crate::i18n::lang(),
            selection: s.selected_item.is_some(),
            tab: s.right_tab,
            dark: s.settings.appearance == Appearance::Dark,
            streaming: s.engine.outputs.is_streaming(),
            recording: s.engine.outputs.is_recording(),
        }
    }
}

type Action = fn(&mut Studio, &mut Tx);

pub fn items(s: &Studio) -> Vec<MenuItem<Studio>> {
    let key = MenuKey::of(s);
    let mut out = Vec::new();
    {
        let (file, edit, scenes, view, help) = (tr!("File"), tr!("Edit"), tr!("Scenes"), tr!("View"), tr!("Help"));
        let mut add = |menu: &str, id: &str, title: &str, enabled: bool, action: Action| {
            out.push(MenuItem::new(title, action).id(id).menu(menu).enabled(enabled));
            out.len() - 1
        };
        let mut chords: Vec<(usize, &str)> = Vec::new();
        let mut checks: Vec<(usize, bool)> = Vec::new();
        let mut breaks: Vec<(usize, &str)> = Vec::new();

        add(file, "stream", if key.streaming { tr!("End Stream") } else { tr!("Go Live") }, true, |s, _| s.toggle_stream());
        let i = add(file, "record", if key.recording { tr!("Stop Recording") } else { tr!("Start Recording") }, true, |s, _| s.toggle_recording());
        breaks.push((i, file));
        add(file, "recordings", tr!("Show Recordings"), true, |s, tx| {
            let path = s.settings.output.record_path.clone();
            s.show_folder(&path, tx);
        });
        let i = add(file, "settings-folder", tr!("Show Settings Folder"), true, |s, tx| {
            let path = crate::config::config_dir().to_string_lossy().into_owned();
            s.show_folder(&path, tx);
        });
        breaks.push((i, file));
        let i = add(file, "settings", tr!("Settings…"), true, |s, _| s.open_settings());
        chords.push((i, "mod+,"));
        breaks.push((i, file));
        add(file, "exit", tr!("Exit"), true, |s, tx| s.exit(tx));

        add(edit, "fit", tr!("Fit to Canvas"), key.selection, |s, _| s.act_on_selection(ItemAction::Fit));
        add(edit, "stretch", tr!("Stretch to Canvas"), key.selection, |s, _| s.act_on_selection(ItemAction::Stretch));
        add(edit, "center", tr!("Center"), key.selection, |s, _| s.act_on_selection(ItemAction::Center));
        let i = add(edit, "reset", tr!("Reset Transform"), key.selection, |s, _| s.act_on_selection(ItemAction::Reset));
        breaks.push((i, edit));
        add(edit, "remove", tr!("Remove Layer"), key.selection, |s, _| s.act_on_selection(ItemAction::Remove));

        add(scenes, "new-scene", tr!("New Scene"), true, |s, _| s.new_scene());
        let i = add(scenes, "save", tr!("Save Now"), true, |s, _| {
            s.save_collection();
            s.notify(tr!("Scenes saved"), false);
        });
        chords.push((i, "mod+s"));
        breaks.push((i, scenes));
        add(scenes, "export", tr!("Export Collection…"), true, |s, tx| s.export_collection(tx));
        add(scenes, "import", tr!("Import Collection…"), true, |s, tx| s.import_collection(tx));

        let i = add(view, "audio", tr!("Audio"), true, |s, _| s.right_tab = RightTab::Audio);
        checks.push((i, key.tab == RightTab::Audio));
        let i = add(view, "properties", tr!("Properties"), true, |s, _| s.right_tab = RightTab::Properties);
        checks.push((i, key.tab == RightTab::Properties));
        let i = add(view, "health", tr!("Health"), true, |s, _| s.right_tab = RightTab::Health);
        checks.push((i, key.tab == RightTab::Health));
        breaks.push((i, view));
        let i = add(view, "dark", tr!("Dark Theme"), true, |s, tx| s.toggle_theme(tx));
        checks.push((i, key.dark));

        add(help, "about", tr!("About LiveBroadcaster"), true, |s, _| s.about_open = true);

        for (i, on) in checks {
            out[i] = out[i].clone().checked(on);
        }
        for (i, chord) in chords {
            if let Ok(c) = chord.parse() {
                out[i] = out[i].clone().key_equivalent(c);
            }
        }
        for (i, menu) in breaks.into_iter().rev() {
            out.insert(i + 1, MenuItem::separator().menu(menu));
        }
    }
    out
}

impl Studio {
    fn act_on_selection(&mut self, a: ItemAction) {
        if let Some(id) = self.selected_item {
            self.item_action(id, a);
        }
    }

    fn show_folder(&mut self, path: &str, tx: &mut Tx) {
        if let Err(e) = tx.open_path(path) {
            self.notify(trf!("Could not open {path}: {e}", path, e = format!("{e:?}")), true);
        }
    }

    /// Exit from the menu: asks first while on air, as closing the window does.
    fn exit(&mut self, tx: &mut Tx) {
        if self.engine.outputs.active() {
            self.confirm_exit = true;
        } else {
            tx.quit();
        }
    }

    fn collection_filter() -> Vec<(String, Vec<String>)> {
        vec![(tr!("Scene collection").to_string(), vec!["json".to_string()])]
    }

    fn export_collection(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions { title: tr!("Export Collection…").into(), file_name: Some("scenes.json".into()), filters: Self::collection_filter(), ..Default::default() };
        tx.save_file(options, |s: &mut Studio, answer, _| {
            let path = match answer {
                Ok(Some(p)) => p,
                Ok(None) => return,
                Err(e) => return s.notify(e.to_string(), true),
            };
            match serde_json::to_string_pretty(&s.col).map_err(|e| e.to_string()).and_then(|t| std::fs::write(&path, t).map_err(|e| e.to_string())) {
                Ok(()) => s.notify(trf!("Exported to {path}", path = path.display()), false),
                Err(e) => s.notify(trf!("Export failed: {e}", e), true),
            }
        });
    }

    fn import_collection(&mut self, tx: &mut Tx) {
        super::fields::pick_file(tx, tr!("Import Collection…"), Self::collection_filter(), |s, path| {
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<SceneCollection>(&t).map_err(|e| e.to_string())) {
                Ok(mut c) => {
                    c.repair();
                    s.col = c;
                    s.select_item(None);
                    s.notify(tr!("Scene collection imported"), false);
                }
                Err(e) => s.notify(trf!("Import failed: {e}", e), true),
            }
        });
    }
}
