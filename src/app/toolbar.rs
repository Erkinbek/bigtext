//! View → Toolbar: the most used commands as a row of icon buttons under the menu. A button
//! runs the same command as its menu item; toggles show pressed while on, and buttons that do
//! not fit the window go into a » menu at the end.

use egui::{vec2, Color32, FontId, Sense, Stroke, StrokeKind, Ui, Vec2};

egui_phosphor::subset! {
    /// The icons the bars use: only these go into the binary, not the whole Phosphor font.
    pub mod icons {
        use regular::{
            ARROW_CLOCKWISE, ARROW_COUNTER_CLOCKWISE, ARROW_LINE_DOWN, ARROW_U_DOWN_LEFT, BINARY,
            CARET_DOWN, CARET_UP, CHART_BAR_HORIZONTAL, CHECK_SQUARE, CLIPBOARD_TEXT, COLUMNS,
            COMMAND, COPY, DOTS_THREE, EXPORT, EYE, FILE_ARROW_DOWN, FILE_MAGNIFYING_GLASS, FILE_PLUS,
            FLOPPY_DISK, FOLDER_OPEN, FUNNEL, GIT_DIFF, HASH, INTERSECT, KEY_RETURN, LIST_NUMBERS,
            LOCK_SIMPLE, MAGNIFYING_GLASS, RULER, SCISSORS, SORT_ASCENDING, SORT_DESCENDING,
            SQUARE_SPLIT_VERTICAL, STACK_MINUS, SWAP, TABLE, TEXT_AA, TRASH,
        };
    }
}
use icons::regular as icon;

use bigtext::csv::{Dialect, DELIMITERS};
use bigtext::textops::Op;

use super::commands::{key_text, Cmd};
use super::document::Document;
use super::i18n::{tr, trf};
use super::BigTextApp;
use crate::menus;
use crate::view::table_view::{self, TableAction};

/// A button, or the line between two groups of them.
#[derive(Clone, Copy)]
pub(super) enum Item {
    Button(Cmd, &'static str),
    Gap,
}

use Item::{Button, Gap};

const MAIN: &[Item] = &[
    Button(Cmd::New, icon::FILE_PLUS),
    Button(Cmd::Open, icon::FOLDER_OPEN),
    Button(Cmd::Save, icon::FLOPPY_DISK),
    Button(Cmd::CompareTexts, icon::GIT_DIFF),
    Gap,
    Button(Cmd::Cut, icon::SCISSORS),
    Button(Cmd::Copy, icon::COPY),
    Button(Cmd::Paste, icon::CLIPBOARD_TEXT),
    Gap,
    Button(Cmd::Undo, icon::ARROW_COUNTER_CLOCKWISE),
    Button(Cmd::Redo, icon::ARROW_CLOCKWISE),
    Gap,
    Button(Cmd::Find, icon::MAGNIFYING_GLASS),
    Button(Cmd::FindPrev, icon::CARET_UP),
    Button(Cmd::FindNext, icon::CARET_DOWN),
    Button(Cmd::Replace, icon::SWAP),
    Button(Cmd::GotoLine, icon::HASH),
    Gap,
    Button(Cmd::FindInFiles, icon::FILE_MAGNIFYING_GLASS),
    Button(Cmd::Filter, icon::FUNNEL),
    Gap,
    Button(Cmd::WordWrap, icon::ARROW_U_DOWN_LEFT),
    Gap,
    Button(Cmd::Font, icon::TEXT_AA),
    Gap,
    Button(Cmd::LineNumbers, icon::LIST_NUMBERS),
    Button(Cmd::ColumnRuler, icon::RULER),
    Button(Cmd::ShowWhitespace, icon::DOTS_THREE),
    Button(Cmd::ShowBreaks, icon::KEY_RETURN),
    Gap,
    Button(Cmd::TableView, icon::TABLE),
    Button(Cmd::HexView, icon::BINARY),
    Button(Cmd::MarkdownPreview, icon::EYE),
    Button(Cmd::SplitView, icon::SQUARE_SPLIT_VERTICAL),
    Gap,
    Button(Cmd::ReadOnly, icon::LOCK_SIMPLE),
    Button(Cmd::Follow, icon::ARROW_LINE_DOWN),
    Gap,
    Button(Cmd::Palette, icon::COMMAND),
];

const BUTTON: Vec2 = vec2(24.0, 22.0);
const GAP_W: f32 = 9.0;
const ICON_SIZE: f32 = 16.0;

impl BigTextApp {
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let run = ui.horizontal(|ui| self.button_row(ui, MAIN)).inner;
        if let Some(c) = run {
            let ctx = ui.ctx().clone();
            self.run(&ctx, c);
        }
    }

    /// The buttons that fit, then a » menu with the rest; returns the command clicked.
    pub(super) fn button_row(&self, ui: &mut Ui, items: &[Item]) -> Option<Cmd> {
        ui.spacing_mut().item_spacing.x = 0.0;
        let width = |i: &Item| match i {
            Button(..) => BUTTON.x,
            Gap => GAP_W,
        };
        let room = ui.available_width();
        let fit = if items.iter().map(width).sum::<f32>() <= room {
            items.len()
        } else {
            let mut used = 0.0;
            items
                .iter()
                .take_while(|i| {
                    used += width(i);
                    used <= room - BUTTON.x
                })
                .count()
        };
        let mut run = None;
        for item in &items[..fit] {
            match *item {
                Gap => gap(ui),
                Button(cmd, glyph) => {
                    if self.cmd_tool(ui, cmd, glyph) {
                        run = Some(cmd);
                    }
                }
            }
        }
        if fit < items.len() {
            menus::button(ui, "»", |ui| {
                for item in &items[fit..] {
                    if let Button(cmd, glyph) = *item {
                        let on = self.is_on(cmd);
                        let b =
                            egui::Button::new(format!("{glyph}  {}", tr(cmd.label()))).selected(on);
                        if ui.add_enabled(self.button_enabled(cmd), b).clicked() {
                            run = Some(cmd);
                            ui.close();
                        }
                    }
                }
            });
        }
        run
    }

    /// Save waits for an edit, as in other editors' toolbars; the rest follow the menu.
    fn button_enabled(&self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Save => self.docs.get(self.active).is_some_and(|d| d.is_modified()),
            _ => self.enabled(cmd),
        }
    }

    /// A command's name with its key, as in the menu.
    fn tip(&self, cmd: Cmd) -> String {
        match self.keymap.get(cmd) {
            Some(k) => format!("{} ({})", tr(cmd.label()), key_text(k)),
            None => tr(cmd.label()).to_string(),
        }
    }

    /// Over a table, and over text with View → CSV toolbar; not in hex view.
    pub(super) fn csv_bar_visible(&self) -> bool {
        self.docs
            .get(self.active)
            .is_some_and(|d| !d.hex && (d.table || self.settings.csv_bar))
    }

    /// View → CSV toolbar: how the document splits into columns, and the table's tools; what
    /// does not fit the window goes into a » menu, the least used first.
    pub(super) fn csv_bar(&mut self, ui: &mut Ui) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let st = &d.table_state;
        // Not shown in hex view (csv_bar_visible), which goes before the table.
        let s = CsvState {
            table: d.table,
            delim: st.dialect.map(|x| x.delim),
            editable: d.editable(),
            read_only: d.read_only,
            cols: st.selected.iter().copied().collect(),
            names: st.selected_names.clone(),
            ncols: st.ncols,
            hidden: st.hidden.len(),
            custom: self.settings.custom_delim,
        };
        let mut out = CsvOut::default();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.visuals_mut().button_frame = false;
            let widths: Vec<f32> = CSV.iter().map(|&e| self.csv_width(ui, e, &s)).collect();
            let room = ui.available_width();
            let fit = if widths.iter().sum::<f32>() <= room {
                CSV.len()
            } else {
                let mut used = 0.0;
                widths
                    .iter()
                    .take_while(|w| {
                        used += *w;
                        used <= room - BUTTON.x
                    })
                    .count()
            };
            for &e in &CSV[..fit] {
                self.csv_on_bar(ui, e, &s, &mut out);
            }
            if fit < CSV.len() {
                menus::button(ui, "»", |ui| {
                    for &e in &CSV[fit..] {
                        self.csv_in_menu(ui, e, &s, &mut out);
                    }
                });
            }
        });
        if let Some(c) = out.custom {
            self.settings.custom_delim = Some(c);
            out.split = Some(c);
        }
        if let Some(d) = self.docs.get_mut(self.active) {
            if out.text {
                d.table = false;
            }
            if let Some(b) = out.split {
                split_at(d, b);
            }
            if out.show_hidden {
                d.table_state.hidden.clear();
            }
            if out.clear_selection {
                d.table_state.selected.clear();
            }
        }
        if let Some(a) = out.action {
            self.on_table_action(a);
        }
        if let Some(c) = out.run {
            let ctx = ui.ctx().clone();
            self.run(&ctx, c);
        }
    }

    /// How wide an item is on the bar (as `csv_on_bar` draws it).
    fn csv_width(&self, ui: &Ui, e: Csv, s: &CsvState) -> f32 {
        let tool_w = |text: &str| (text_width(ui, text) + 10.0).max(BUTTON.x);
        let menu_w = |text: &str| text_width(ui, text) + 2.0 * ui.spacing().button_padding.x;
        match e {
            Csv::Gap => GAP_W,
            Csv::Text => tool_w(tr("Text")),
            Csv::Delim(b) => tool_w(&delim_label(b)),
            Csv::Custom => match s.custom {
                Some(c) => tool_w(&custom_label(c)) + menu_w("▾"),
                None => menu_w(&format!("{} ▾", tr("Custom"))),
            },
            Csv::Columns => menu_w(&columns_label(s)),
            Csv::ExportAs => menu_w(&format!("{} ▾", icon::FILE_ARROW_DOWN)),
            Csv::Header => menu_w(&format!("{} ▾", tr("Header"))),
            Csv::Delete | Csv::Cmd(..) | Csv::Sort(..) | Csv::Extract => BUTTON.x,
        }
    }

    fn csv_on_bar(&mut self, ui: &mut Ui, e: Csv, s: &CsvState, out: &mut CsvOut) {
        match e {
            Csv::Gap => gap(ui),
            Csv::Text => {
                let tip = tr("Show the file as text (Ctrl+T)");
                if tool(ui, tr("Text"), tip, true, !s.table) && s.table {
                    out.text = true;
                }
            }
            Csv::Delim(b) => {
                let name = tr(Dialect::new(b).name());
                if tool(ui, &delim_label(b), name, true, s.delim_on(b)) {
                    out.split = Some(b);
                }
            }
            Csv::Custom => {
                let tip = tr("Split at your own character");
                match s.custom {
                    Some(c) => {
                        if tool(ui, &custom_label(c), tip, true, s.custom_on(c)) {
                            out.split = Some(c);
                        }
                        menus::button(ui, "▾", |ui| custom_field(ui, out))
                            .response
                            .on_hover_text(tr("Choose the character"));
                    }
                    None => {
                        menus::button(ui, format!("{} ▾", tr("Custom")), |ui| {
                            custom_field(ui, out)
                        })
                        .response
                        .on_hover_text(tip);
                    }
                }
            }
            Csv::Columns => {
                let tip = if s.cols.is_empty() {
                    tr("Click a column header to select it")
                } else {
                    tr("What to do with the selected columns")
                };
                ui.add_enabled_ui(s.table, |ui| {
                    menus::button(ui, columns_label(s), |ui| columns_menu(ui, s, out))
                        .response
                        .on_hover_text(tip);
                });
            }
            Csv::Delete => {
                if tool(ui, icon::TRASH, &s.delete_tip(), s.can_delete(), false) {
                    out.action = Some(s.delete());
                }
            }
            Csv::Cmd(cmd, glyph) => {
                if self.cmd_tool(ui, cmd, glyph) {
                    out.run = Some(cmd);
                }
            }
            Csv::Sort(desc) => {
                let (glyph, tip) = sort_look(desc);
                if tool(ui, glyph, &with_column(tip), s.can_sort(), false) {
                    out.action = s.sort(desc);
                }
            }
            Csv::Extract => {
                let tip = with_column("Export selected columns");
                if tool(ui, icon::EXPORT, &tip, s.table && !s.cols.is_empty(), false) {
                    out.action = Some(TableAction::Export {
                        cols: s.cols.clone(),
                    });
                }
            }
            Csv::ExportAs => {
                ui.add_enabled_ui(s.table, |ui| {
                    menus::button(ui, format!("{} ▾", icon::FILE_ARROW_DOWN), |ui| {
                        export_menu(ui, out)
                    })
                    .response
                    .on_hover_text(tr("Export the table as"));
                });
            }
            Csv::Header => {
                let Some(d) = self.docs.get_mut(self.active) else {
                    return;
                };
                ui.add_enabled_ui(s.table, |ui| {
                    menus::button(ui, format!("{} ▾", tr("Header")), |ui| {
                        table_view::header_menu(ui, d)
                    });
                });
            }
        }
    }

    /// An item that did not fit, as an entry of the » menu.
    fn csv_in_menu(&mut self, ui: &mut Ui, e: Csv, s: &CsvState, out: &mut CsvOut) {
        let item = |ui: &mut Ui, enabled: bool, on: bool, text: String| {
            let clicked = ui
                .add_enabled(enabled, egui::Button::new(text).selected(on))
                .clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        match e {
            Csv::Gap => {
                ui.separator();
            }
            Csv::Text => {
                if item(ui, true, !s.table, tr("Text").to_string()) && s.table {
                    out.text = true;
                }
            }
            Csv::Delim(b) => {
                if item(ui, true, s.delim_on(b), delim_label(b)) {
                    out.split = Some(b);
                }
            }
            Csv::Custom => {
                let label = s.custom.map_or(tr("Custom").to_string(), custom_label);
                menus::button(ui, label, |ui| {
                    if let Some(c) = s.custom {
                        if ui.button(tr("Split at your own character")).clicked() {
                            out.split = Some(c);
                            ui.close();
                        }
                        ui.separator();
                    }
                    custom_field(ui, out);
                });
            }
            Csv::Columns => {
                ui.add_enabled_ui(s.table, |ui| {
                    menus::button(ui, columns_label(s), |ui| columns_menu(ui, s, out));
                });
            }
            Csv::Delete => {
                let text = format!("{}  {}", icon::TRASH, s.delete_tip());
                if item(ui, s.can_delete(), false, text) {
                    out.action = Some(s.delete());
                }
            }
            Csv::Cmd(cmd, glyph) => {
                let text = format!("{glyph}  {}", tr(cmd.label()));
                if item(ui, self.button_enabled(cmd), self.is_on(cmd), text) {
                    out.run = Some(cmd);
                }
            }
            Csv::Sort(desc) => {
                let (glyph, tip) = sort_look(desc);
                if item(
                    ui,
                    s.can_sort(),
                    false,
                    format!("{glyph}  {}", with_column(tip)),
                ) {
                    out.action = s.sort(desc);
                }
            }
            Csv::Extract => {
                let text = format!(
                    "{}  {}",
                    icon::EXPORT,
                    with_column("Export selected columns")
                );
                if item(ui, s.table && !s.cols.is_empty(), false, text) {
                    out.action = Some(TableAction::Export {
                        cols: s.cols.clone(),
                    });
                }
            }
            Csv::ExportAs => {
                ui.add_enabled_ui(s.table, |ui| {
                    menus::button(ui, tr("Export the table as"), |ui| export_menu(ui, out));
                });
            }
            Csv::Header => {
                let Some(d) = self.docs.get_mut(self.active) else {
                    return;
                };
                ui.add_enabled_ui(s.table, |ui| {
                    menus::button(ui, tr("Header"), |ui| table_view::header_menu(ui, d));
                });
            }
        }
    }

    fn cmd_tool(&self, ui: &mut Ui, cmd: Cmd, glyph: &str) -> bool {
        tool(
            ui,
            glyph,
            &self.tip(cmd),
            self.button_enabled(cmd),
            self.is_on(cmd),
        )
    }
}

/// Splits the document into columns at `b`, showing it as a table.
fn split_at(d: &mut Document, b: u8) {
    d.table = true;
    table_view::use_delim(d, b);
}

/// One item of the CSV toolbar.
#[derive(Clone, Copy)]
enum Csv {
    Text,
    Delim(u8),
    Custom,
    Columns,
    Delete,
    Header,
    Sort(bool),
    Cmd(Cmd, &'static str),
    Extract,
    ExportAs,
    Gap,
}

/// The most used first: those at the end go into the » menu when the window is narrow.
const CSV: &[Csv] = &[
    Csv::Text,
    Csv::Gap,
    Csv::Delim(b','),
    Csv::Delim(b';'),
    Csv::Delim(b'\t'),
    Csv::Delim(b'|'),
    Csv::Custom,
    Csv::Gap,
    Csv::Columns,
    Csv::Delete,
    Csv::Header,
    Csv::Gap,
    Csv::Sort(false),
    Csv::Sort(true),
    Csv::Gap,
    Csv::Cmd(Cmd::CheckRows, icon::CHECK_SQUARE),
    Csv::Cmd(Cmd::Text(Op::Unique), icon::STACK_MINUS),
    Csv::Cmd(Cmd::Text(Op::CountDuplicates), icon::CHART_BAR_HORIZONTAL),
    Csv::Gap,
    Csv::Cmd(Cmd::JoinTables, icon::INTERSECT),
    Csv::Extract,
    Csv::ExportAs,
    Csv::Gap,
    Csv::Cmd(Cmd::LineNumbers, icon::LIST_NUMBERS),
    Csv::Cmd(Cmd::ColumnRuler, icon::RULER),
];

/// The active document as the CSV toolbar shows it.
struct CsvState {
    table: bool,
    delim: Option<u8>,
    editable: bool,
    read_only: bool,
    cols: Vec<usize>,
    names: Vec<String>,
    ncols: usize,
    hidden: usize,
    custom: Option<u8>,
}

impl CsvState {
    fn delim_on(&self, b: u8) -> bool {
        self.table && self.delim == Some(b)
    }

    fn custom_on(&self, c: u8) -> bool {
        self.delim_on(c) && !DELIMITERS.contains(&c)
    }

    fn can_sort(&self) -> bool {
        self.table && self.editable && !self.cols.is_empty()
    }

    fn sort(&self, desc: bool) -> Option<TableAction> {
        let col = *self.cols.first()?;
        Some(TableAction::Sort { col, desc })
    }

    fn can_delete(&self) -> bool {
        self.table && self.editable && !self.cols.is_empty() && self.cols.len() < self.ncols
    }

    fn delete(&self) -> TableAction {
        TableAction::DeleteColumns {
            cols: self.cols.clone(),
            names: self.names.clone(),
        }
    }

    /// What Delete does, or why it cannot.
    fn delete_tip(&self) -> String {
        let why = if self.cols.is_empty() {
            "Click a column header to select it"
        } else if self.read_only {
            "The document is read-only"
        } else if self.cols.len() >= self.ncols {
            "Keep at least one column"
        } else if self.cols.len() == 1 {
            "Delete column"
        } else {
            "Delete columns"
        };
        format!("{} (Delete)", tr(why))
    }
}

/// What a click on the CSV toolbar asks for, done after the bar is drawn.
#[derive(Default)]
struct CsvOut {
    run: Option<Cmd>,
    action: Option<TableAction>,
    text: bool,
    split: Option<u8>,
    custom: Option<u8>,
    show_hidden: bool,
    clear_selection: bool,
}

fn delim_label(b: u8) -> String {
    let name = tr(Dialect::new(b).name());
    // The pipe alone would read as a line between groups.
    if b == b'|' {
        format!("{name} (|)")
    } else {
        name.to_string()
    }
}

fn custom_label(c: u8) -> String {
    format!("{} {}", tr("Custom"), char::from(c))
}

/// Columns ▾, with how many of the columns are selected.
fn columns_label(s: &CsvState) -> String {
    if s.table && !s.cols.is_empty() {
        format!(
            "{} {} ({}/{}) ▾",
            icon::COLUMNS,
            tr("Columns"),
            s.cols.len(),
            s.ncols
        )
    } else {
        format!("{} {} ▾", icon::COLUMNS, tr("Columns"))
    }
}

fn sort_look(desc: bool) -> (&'static str, &'static str) {
    if desc {
        (icon::SORT_DESCENDING, "Sort descending (Z → A, 9 → 1)")
    } else {
        (icon::SORT_ASCENDING, "Sort ascending (A → Z, 1 → 9)")
    }
}

/// The selected column's commands, with Show all hidden and Clear selection.
fn columns_menu(ui: &mut Ui, s: &CsvState, out: &mut CsvOut) {
    let mut acts = Vec::new();
    match (s.cols.first(), s.names.first()) {
        (Some(&col), Some(name)) => table_view::column_menu(
            ui,
            &mut acts,
            col,
            name,
            s.ncols,
            s.cols.clone(),
            s.names.clone(),
            s.editable,
        ),
        _ => {
            ui.weak(tr("Click a column header to select it"));
        }
    }
    if let Some(a) = acts.pop() {
        out.action = Some(a);
    }
    ui.separator();
    let shown = trf("{n} hidden · Show all", &[("n", &s.hidden.to_string())]);
    if ui
        .add_enabled(s.hidden > 0, egui::Button::new(shown))
        .clicked()
    {
        out.show_hidden = true;
        ui.close();
    }
    if ui
        .add_enabled(!s.cols.is_empty(), egui::Button::new(tr("Clear selection")))
        .clicked()
    {
        out.clear_selection = true;
        ui.close();
    }
}

fn export_menu(ui: &mut Ui, out: &mut CsvOut) {
    for format in bigtext::table_export::Format::ALL {
        if ui.button(format!("{}…", tr(format.name()))).clicked() {
            out.action = Some(TableAction::ExportAs { cols: None, format });
            ui.close();
        }
    }
}

/// The field for the Custom delimiter; the last character typed replaces the one before.
fn custom_field(ui: &mut Ui, out: &mut CsvOut) {
    let id = egui::Id::new("custom-delim");
    ui.label(tr("Delimiter character"));
    let mut s: String = ui.data_mut(|m| m.get_temp(id)).unwrap_or_default();
    let r = ui.add(egui::TextEdit::singleline(&mut s).desired_width(40.0));
    r.request_focus();
    let last = s.chars().last();
    s = last.map(String::from).unwrap_or_default();
    if let Some(c) = last.filter(|&c| valid_delim(c as u32)) {
        if r.changed() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            out.custom = Some(c as u8);
            ui.close();
        }
    }
    ui.data_mut(|m| m.insert_temp(id, s));
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    let font = FontId::proportional(ui.style().text_styles[&egui::TextStyle::Button].size);
    ui.ctx()
        .fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER))
        .size()
        .x
}

/// A Custom delimiter: a character one can type that is not a quote.
pub(super) fn valid_delim(c: u32) -> bool {
    u8::try_from(c).is_ok_and(|b| b.is_ascii_graphic() && b != b'"' && b != b'\'')
}

fn with_column(tip: &'static str) -> String {
    format!("{} — {}", tr(tip), tr("of the selected column"))
}

/// A flat toolbar button: an icon or a short text, pressed while `on`. Not focusable: a click
/// leaves the keyboard focus in the text, where Copy and Paste act.
fn tool(ui: &mut Ui, content: &str, tip: &str, enabled: bool, on: bool) -> bool {
    let enabled = enabled && ui.is_enabled();
    let icon = content.chars().count() == 1;
    let font = if icon {
        FontId::proportional(ICON_SIZE)
    } else {
        FontId::proportional(ui.style().text_styles[&egui::TextStyle::Button].size)
    };
    let v = ui.visuals().clone();
    let color = if enabled {
        v.text_color()
    } else {
        v.weak_text_color().gamma_multiply(0.6)
    };
    let galley = ui
        .ctx()
        .fonts_mut(|f| f.layout_no_wrap(content.to_string(), font, color));
    // Icons take one fixed cell, which is what the bars count with when they fit buttons in.
    let size = if icon {
        BUTTON
    } else {
        vec2((galley.size().x + 10.0).max(BUTTON.x), BUTTON.y)
    };
    let sense = if enabled {
        Sense::CLICK
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let accent = v.selection.bg_fill;
    let hovered = enabled && resp.hovered();
    let (fill, stroke) = match (on, hovered) {
        (true, true) => (accent.gamma_multiply(0.6), accent),
        (true, false) => (accent.gamma_multiply(0.4), accent.gamma_multiply(0.8)),
        (false, true) => (accent.gamma_multiply(0.2), accent.gamma_multiply(0.5)),
        (false, false) => (Color32::TRANSPARENT, Color32::TRANSPARENT),
    };
    let p = ui.painter();
    p.rect(
        rect.shrink(1.0),
        2.0,
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    p.galley(rect.center() - galley.size() / 2.0, galley, color);
    // Painted by hand, so the screen reader gets the tooltip as the button's name.
    resp.widget_info(|| {
        if on {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, true, tip)
        } else {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip)
        }
    });
    let resp = resp.on_hover_text(tip);
    enabled && resp.clicked()
}

fn gap(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(GAP_W, BUTTON.y), Sense::hover());
    let color = ui.visuals().weak_text_color().gamma_multiply(0.5);
    ui.painter().vline(
        ui.painter().round_to_pixel_center(rect.center().x),
        rect.shrink2(vec2(0.0, 3.0)).y_range(),
        Stroke::new(1.0, color),
    );
}
