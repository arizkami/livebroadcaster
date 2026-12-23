//! Form fields: rune-kit's controls bound to values of the studio.
//!
//! Text fields, number fields, selects and menus have state of their own (caret, selection, open
//! or not). It lives here, by key, so a panel only says which value it edits and how to set it.

use std::collections::HashMap;
use std::rc::Rc;

use rune::{col, el, icon, row, text, El, FileDialogOptions, Icon, Live, TextEdit, Tx};
use rune_kit::{
    ButtonSkin, ButtonVariant, ColorPicker, ControlSize, Hsv, IconButton, IconButtonVariant, Kit, Menu, MenuState, NumberField, NumberFieldState, Popover, SegmentedControl, Select, SelectAppearance, SelectOption, SelectState, Slider,
    Switch, TextArea, TextInput,
};

use super::{icons, Studio};

/// State of every field on screen, by key.
#[derive(Default)]
pub struct Fields {
    text: HashMap<String, TextEdit>,
    number: HashMap<String, NumberFieldState>,
    select: HashMap<String, SelectState>,
    menu: HashMap<String, MenuState>,
    /// The colour being picked. Kept apart from the value: a grey has no hue to go back to.
    color: Option<ColorEdit>,
}

struct ColorEdit {
    key: String,
    hsv: Hsv,
    hex: TextEdit,
}

/// What a view builds with: the kit, and the layer its menus and dialogs go on.
pub struct Ui<'a> {
    pub k: &'a Kit,
    pub layer: Vec<El>,
}

/// A labelled row: the label on the left, its controls on the right.
pub fn prop(u: &Ui, label: &str, control: El) -> El {
    prop_w(u, label, 92.0, control)
}

pub fn prop_w(u: &Ui, label: &str, w: f32, control: El) -> El {
    row().w_full().gap(8.0).items_start().children([
        row().w(w).min_h(28.0).center_y().child(text(label).font(u.k.ty.text_xsmall).color(u.k.c.text_muted).wrap().w_full()),
        col().grow(1.0).min_w(0.0).min_h(28.0).justify_center().gap(6.0).items_start().child(control),
    ])
}

pub fn section(u: &Ui, title: &str) -> El {
    text(title).font(u.k.ty.text_small_medium).color(u.k.c.text_base).py(4.0)
}

pub fn hint(u: &Ui, t: impl Into<String>) -> El {
    text(t.into()).font(u.k.ty.text_xsmall).color(u.k.c.text_faint).wrap().w_full()
}

/// A line of warning text with its sign.
pub fn warning(u: &Ui, t: impl Into<String>) -> El {
    row().w_full().gap(6.0).items_start().children([
        icon(&icons::TRIANGLE_ALERT, 13.0).color(u.k.c.warning.icon),
        text(t.into()).font(u.k.ty.text_xsmall).color(u.k.c.warning.fg).wrap().grow(1.0).min_w(0.0),
    ])
}

/// "Nothing here" with an icon, a title and what to do about it.
pub fn empty(u: &Ui, i: &'static Icon, title: &str, body: &str) -> El {
    col().w_full().py(28.0).px(16.0).gap(6.0).items_center().children([
        icon(i, 22.0).color(u.k.c.text_faint),
        text(title).font(u.k.ty.ui_medium).color(u.k.c.text_muted),
        text(body).font(u.k.ty.text_xsmall).color(u.k.c.text_faint).wrap().center().max_w(240.0),
    ])
}

/// The state of the text field `key`, showing `value` unless it is being typed in.
fn text_state(s: &Studio, key: &str, value: &str) -> TextEdit {
    match s.fields.text.get(key) {
        Some(e) if e.focused || e.text == value => e.clone(),
        _ => TextEdit::new(value),
    }
}

/// `key`'s text state to edit, brought up to `value` first when nobody is typing in it.
fn text_lens(key: &str, value: &str) -> impl for<'a> Fn(&'a mut Studio) -> &'a mut TextEdit + Clone + 'static {
    let (key, value) = (key.to_string(), value.to_string());
    move |s| {
        let e = s.fields.text.entry(key.clone()).or_insert_with(|| TextEdit::new(&value));
        if !e.focused && e.text != value {
            *e = TextEdit::new(&value);
        }
        e
    }
}

/// A one-line text field over `value`. Finish it with `.build(k).key(..)`.
pub fn text_input(s: &Studio, key: &str, value: &str, set: impl Fn(&mut Studio, String) + 'static) -> TextInput {
    let at = key.to_string();
    TextInput::new(&text_state(s, key, value)).width(None).on_edit(text_lens(key, value)).on_change(move |s: &mut Studio, _| {
        if let Some(t) = s.fields.text.get(&at).map(|e| e.text.clone()) {
            set(s, t);
        }
    })
}

pub fn text_area(s: &Studio, key: &str, value: &str, set: impl Fn(&mut Studio, String) + 'static) -> TextArea {
    let at = key.to_string();
    TextArea::new(&text_state(s, key, value)).auto_grow(3, 8).width(None).on_edit(text_lens(key, value)).on_change(move |s: &mut Studio, _| {
        if let Some(t) = s.fields.text.get(&at).map(|e| e.text.clone()) {
            set(s, t);
        }
    })
}

/// A number: type it, step it, or drag its prefix / suffix.
pub fn number(s: &Studio, key: &str, value: f64, range: std::ops::RangeInclusive<f64>, step: f64, set: impl Fn(&mut Studio, f64) + 'static) -> NumberField {
    let at = key.to_string();
    let state = s.fields.number.get(key).cloned().unwrap_or_else(|| NumberFieldState::new(Some(value)));
    NumberField::new(&state)
        .range(range)
        .step(step)
        .controlled_value(Some(value))
        .scrub(true)
        .stepper(false)
        .on_edit(move |s: &mut Studio| s.fields.number.entry(at.clone()).or_insert_with(|| NumberFieldState::new(Some(value))))
        .on_change(move |s: &mut Studio, v| {
            if let Some(v) = v {
                set(s, v);
            }
        })
}

/// A whole number with its unit.
pub fn whole(u: &Ui, s: &Studio, key: &str, value: u32, range: std::ops::RangeInclusive<u32>, unit: &str, set: impl Fn(&mut Studio, u32) + 'static) -> El {
    let f = number(s, key, value as f64, *range.start() as f64..=*range.end() as f64, 1.0, move |s, v| set(s, v.round() as u32)).integer();
    (if unit.is_empty() { f } else { f.suffix(unit) }).width(Some(96.0)).build(u.k).key(key)
}

/// A choice from a list. Options are (id, label, can be picked).
pub fn select(u: &mut Ui, s: &Studio, key: &str, options: Vec<(String, String, bool)>, current: &str, shown: &str, width: Option<f32>, set: impl Fn(&mut Studio, &str) + Clone + 'static) -> El {
    let at = key.to_string();
    let state = s.fields.select.get(key).cloned().unwrap_or_default();
    let known = options.iter().any(|o| o.0 == current);
    let sel = Select::options(key, options.into_iter().map(|(id, label, on)| SelectOption::new(id, label).disabled(!on)))
        .current(known.then_some(current))
        .current_label((!known && !current.is_empty() && !shown.is_empty()).then_some(shown))
        .placeholder(shown)
        .appearance(SelectAppearance::Field)
        .open_state(&state, move |s: &mut Studio| s.fields.select.entry(at.clone()).or_default())
        .on_choose(move |s: &mut Studio, id: &str, _| set(s, id));
    (match width {
        Some(w) => sel.width(w),
        None => sel.fill(),
    })
    .build(u.k, &mut u.layer)
}

/// A few choices side by side.
pub fn segmented<T: Copy + PartialEq + 'static>(u: &Ui, key: &str, options: &[(T, &str)], current: T, set: impl Fn(&mut Studio, T) + Clone + 'static) -> SegmentedControl {
    let _ = u;
    let labels: Vec<&str> = options.iter().map(|o| o.1).collect();
    let values: Vec<T> = options.iter().map(|o| o.0).collect();
    SegmentedControl::new(&labels, options.iter().position(|o| o.0 == current)).key(key).fit().on_pick(move |s: &mut Studio, i, _| set(s, values[i]))
}

/// A switch, with what it does written after it.
pub fn switch(u: &Ui, key: &str, name: &str, on: bool, label: Option<&str>, set: impl Fn(&mut Studio, bool) + 'static) -> El {
    let sw = Switch::new(on).key(key).label(name).hide_label().on_toggle(move |s: &mut Studio| set(s, !on)).build(u.k);
    match label {
        Some(l) => row().w_full().gap(8.0).center_y().child(sw).child(text(l).font(u.k.ty.text_xsmall).color(u.k.c.text_muted).wrap().grow(1.0).min_w(0.0)),
        None => sw,
    }
}

/// A slider and its value.
pub fn slider(u: &Ui, key: &str, name: &str, value: f32, range: std::ops::RangeInclusive<f32>, step: f32, shown: String, set: impl Fn(&mut Studio, f32) + 'static) -> El {
    row().w_full().gap(8.0).center_y().children([
        row().grow(1.0).min_w(60.0).child(Slider::new(key, value).range(range).step(step).label(name).hide_label().fill().control_size(ControlSize::Mini).on_change(move |s: &mut Studio, v, _| set(s, v)).build(u.k)),
        row().w(52.0).justify_end().child(text(shown).font(u.k.ty.text_xsmall).color(u.k.c.text_muted)),
    ])
}

/// A menu that opens from a button; add its items to what this returns.
pub fn menu(s: &Studio, key: &str) -> Menu {
    let at = key.to_string();
    let state = s.fields.menu.get(key).cloned().unwrap_or_default();
    Menu::new(key).open_state(&state, move |s: &mut Studio| s.fields.menu.entry(at.clone()).or_default())
}

fn swatch(c: [u8; 4]) -> rune::Color {
    rune::Color::srgba_u8(c[0], c[1], c[2], c[3])
}

pub fn hex(c: [u8; 4]) -> String {
    let alpha = if c[3] < 255 { format!("{:02X}", c[3]) } else { String::new() };
    format!("#{:02X}{:02X}{:02X}{alpha}", c[0], c[1], c[2])
}

/// A colour: a well that opens the picker, and its code.
pub fn color(u: &mut Ui, s: &Studio, key: &str, name: &str, value: [u8; 4], set: impl Fn(&mut Studio, [u8; 4]) + 'static) -> El {
    let set = Rc::new(set);
    let open = s.fields.color.as_ref().filter(|e| e.key == key);
    let at = key.to_string();
    let well = row()
        .key(format!("{key}-well"))
        .h(28.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .radius(u.k.radius.sm)
        .border(1.0, u.k.c.border_base)
        .hover_fill(u.k.c.hover)
        .role("button")
        .label(name)
        .focusable(true)
        .on_press(move |s: &mut Studio| {
            s.fields.color = match s.fields.color.take() {
                Some(e) if e.key == at => None,
                _ => Some(ColorEdit { key: at.clone(), hsv: Hsv::from_srgb8([value[0], value[1], value[2]]), hex: TextEdit::new(&hex([value[0], value[1], value[2], 255])) }),
            };
        })
        .children([
            el().size(26.0, 16.0).radius(u.k.radius.xs).fill(swatch(value)).border(1.0, u.k.c.border_base),
            text(hex(value)).font(u.k.ty.text_xsmall).color(u.k.c.text_muted),
        ]);
    let mut pop = Popover::new(key.to_string()).trigger(well).open(open.is_some()).on_close(|s: &mut Studio| s.fields.color = None);
    if let Some(e) = open {
        let (to_color, to_alpha, alpha) = (set.clone(), set, value[3]);
        let picker = ColorPicker::new(e.hsv)
            .label(name)
            .size(220.0, 140.0)
            .hex_field(&e.hex, |s: &mut Studio| &mut s.fields.color.get_or_insert_with(|| ColorEdit { key: String::new(), hsv: Hsv::from_srgb8([0; 3]), hex: TextEdit::new("") }).hex)
            .on_change(move |s: &mut Studio, hsv, _| {
                let [r, g, b] = hsv.to_srgb8();
                if let Some(e) = &mut s.fields.color {
                    e.hsv = hsv;
                    ColorPicker::sync_hex(&mut e.hex, hsv);
                }
                to_color(s, [r, g, b, alpha]);
            })
            .build(u.k);
        let opacity = slider(u, &format!("{key}-alpha"), tr!("Opacity"), alpha as f32 / 2.55, 0.0..=100.0, 1.0, format!("{:.0} %", alpha as f32 / 2.55), move |s, v| {
            to_alpha(s, [value[0], value[1], value[2], (v * 2.55).round() as u8]);
        });
        pop = pop.child(col().w(220.0).gap(10.0).child(picker).child(opacity));
    }
    pop.build(u.k, &mut u.layer)
}

/// Extensions of a file dialog's filter.
pub fn exts(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// Ask for a file, and set it.
pub fn pick_file(tx: &mut Tx, title: &str, filters: Vec<(String, Vec<String>)>, set: impl FnOnce(&mut Studio, String) + 'static) {
    let options = FileDialogOptions { title: title.into(), filters, ..Default::default() };
    tx.open_file(options, move |s: &mut Studio, answer, _| match answer {
        Ok(Some(p)) => set(s, p.to_string_lossy().into_owned()),
        Ok(None) => {}
        Err(e) => s.notify(e.to_string(), true),
    });
}

/// A button that is only an icon, 28 points square.
pub fn tool(i: &'static Icon, label: &str) -> IconButton {
    IconButton::new(i).variant(IconButtonVariant::Ghost).label(label).side(26.0)
}

/// A file shown by name, with a button to pick another.
pub fn path_field(u: &Ui, key: &str, path: &str, title: &'static str, filters: impl Fn() -> Vec<(String, Vec<String>)> + 'static, set: impl Fn(&mut Studio, String) + Clone + 'static) -> El {
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned());
    let shown = text(name.unwrap_or_else(|| tr!("No file selected").into())).font(u.k.ty.text_xsmall).color(if path.is_empty() { u.k.c.text_faint } else { u.k.c.text_base }).truncate().grow(1.0).min_w(0.0);
    let mut well = row().key(format!("{key}-path")).grow(1.0).min_w(0.0).h(28.0).px(8.0).center_y().radius(u.k.radius.sm).border(1.0, u.k.c.border_base).fill(u.k.c.layer_01).child(shown);
    if !path.is_empty() {
        well = well.help(path);
    }
    let browse = tool(&icons::FOLDER_OPEN, tr!("Browse…")).variant(IconButtonVariant::Outline).side(28.0).on_press(move |_: &mut Studio, tx: &mut Tx| {
        let set = set.clone();
        pick_file(tx, title, filters(), move |s, p| set(s, p));
    });
    row().w_full().gap(6.0).center_y().children([well, browse.build(u.k).key(key)])
}

/// Two fields with "×" between them.
pub fn pair(u: &Ui, a: El, b: El) -> El {
    row().gap(6.0).center_y().children([a, text("×").font(u.k.ty.text_xsmall).color(u.k.c.text_faint), b])
}

pub fn button(label: &str, i: &'static Icon, variant: ButtonVariant) -> rune_kit::Button {
    // Flat: no sheen on the filled ones.
    rune_kit::Button::new(label).skin_with(|s| ButtonSkin { sheen: None, ..s }).variant(variant).control_size(ControlSize::Small).leading_with(move |c| icon(i, 14.0).color(c))
}

/// One bar of a level meter: the level, and a tick where the last peak was. The values are live,
/// so meters move without rebuilding the window.
pub fn meter_bar(u: &Ui, level: &Live<f32>, peak: &Live<f32>, color: &Live<rune::Color>) -> El {
    el().w_full().h(5.0).radius(2.5).fill(u.k.c.border_weak).clip_rounded(2.5).children([
        el().absolute(0.0, 0.0).w_full().h(5.0).origin(0.0, 0.5).live_w_frac(level).live_fill(color),
        el().absolute(0.0, 0.0).w_full().h(5.0).origin(0.0, 0.5).live_w_frac(peak).border_sides([0.0, 1.5, 0.0, 0.0], u.k.c.text_muted),
    ])
}
