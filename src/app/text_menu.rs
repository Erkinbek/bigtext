//! The right-click menus of the text and of the table view: one for the text or a cell, one for
//! the line numbers. The view says that a menu is open and where ([`text_view::Menu`]); it is
//! shown here, where the commands, their keys and their state are.

use bigtext::search::Query;
use bigtext::textops::Op;
use egui::{Event, Key, Modifiers, Ui};

use super::commands::{key_text, Cmd};
use super::document::Document;
use super::i18n::tr;
use super::BigTextApp;
use crate::menus;
use crate::view::context_menu;
use crate::view::highlight::Lang;
use crate::view::table_view::MenuCell;
use crate::view::text_view::{self, MenuPlace, ViewAction};

/// Longer selections are no text to highlight or filter by.
const TERM_MAX: u64 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Run(Cmd),
    Cut,
    Copy,
    Delete,
    SelectAll,
    /// Highlights the selected text or the word at the caret, or stops highlighting it.
    Mark,
    /// Filters by that text; `true`: the lines without it.
    Filter(bool),
    CutLines,
    CopyLines,
    DeleteLines,
    /// A row of the table (a record can span lines).
    DuplicateRow,
    /// The bookmark of the line clicked (the caret can be elsewhere in the selection).
    Bookmark,
}

/// An entry of the open menu as it was last shown (the self-test clicks them).
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub label: &'static str,
    pub rect: egui::Rect,
    pub enabled: bool,
}

/// The menu being built: its entries so far and the one clicked.
struct Items<'a> {
    app: &'a BigTextApp,
    entries: Vec<Entry>,
    clicked: Option<Act>,
}

impl Items<'_> {
    fn add(&mut self, ui: &mut Ui, label: &'static str, key: Option<Cmd>, enabled: bool, act: Act) {
        let key = key.and_then(|c| self.app.keymap.get(c)).map(key_text);
        self.add_with_key(ui, label, key, enabled, act);
    }

    fn add_with_key(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        key: Option<String>,
        enabled: bool,
        act: Act,
    ) {
        let mut b = egui::Button::new(tr(label));
        if let Some(k) = key {
            b = b.shortcut_text(k);
        }
        let r = ui.add_enabled(enabled, b);
        if r.clicked() {
            self.clicked = Some(act);
        }
        self.entry(label, &r, enabled);
    }

    fn cmd(&mut self, ui: &mut Ui, c: Cmd, enabled: bool) {
        let enabled = enabled && self.app.enabled(c);
        self.add(ui, c.label(), Some(c), enabled, Act::Run(c));
    }

    fn submenu(
        &mut self,
        ui: &mut Ui,
        label: &'static str,
        enabled: bool,
        cmds: impl IntoIterator<Item = Cmd>,
    ) {
        let r = ui
            .add_enabled_ui(enabled, |ui| {
                menus::button(ui, tr(label), |ui| {
                    for c in cmds {
                        self.cmd(ui, c, true);
                    }
                })
                .response
            })
            .inner;
        self.entry(label, &r, enabled);
    }

    fn entry(&mut self, label: &'static str, r: &egui::Response, enabled: bool) {
        self.entries.push(Entry {
            label,
            rect: r.rect,
            enabled,
        });
    }
}

fn anything_selected(d: &Document) -> bool {
    match d.view.block {
        Some(b) => b.anchor_cell != b.caret_cell,
        None => d.has_selection() || d.view.extra.iter().any(|(a, c)| a != c),
    }
}

/// The selected text when it is short and on one line, or the word at the caret.
fn term(d: &Document) -> Option<String> {
    let (s, e) = d.selection();
    let range = if s < e {
        s..e
    } else {
        text_view::word_at_caret(d)?
    };
    if range.end - range.start > TERM_MAX {
        return None;
    }
    short_term(d.buf.codec.decode_lossy(&d.buf.read(range)?))
}

fn short_term(t: String) -> Option<String> {
    let ok = !t.trim().is_empty() && t.len() as u64 <= TERM_MAX && !t.contains(['\n', '\r']);
    ok.then_some(t)
}

/// The text a menu's filter entries take.
fn menu_term(d: &Document, place: &MenuPlace) -> Option<String> {
    match place {
        MenuPlace::Cell(c) => short_term(c.as_ref()?.written.clone()),
        _ => term(d),
    }
}

fn filter_items(ui: &mut Ui, on: bool, m: &mut Items) {
    m.add(ui, "Filter by this text", None, on, Act::Filter(false));
    m.add(ui, "Filter out this text", None, on, Act::Filter(true));
}

fn cell_items(ui: &mut Ui, d: &Document, c: Option<&MenuCell>, m: &mut Items) {
    let term = c.and_then(|c| short_term(c.written.clone()));
    filter_items(ui, term.is_some(), m);
    ui.separator();
    m.cmd(ui, Cmd::Undo, d.editable());
    m.cmd(ui, Cmd::Redo, d.editable());
    ui.separator();
    // Without the whole value, Copy says why it cannot.
    let copy = c.is_none_or(|c| !c.value.is_empty());
    m.add(ui, "Copy", None, copy, Act::Copy);
}

fn text_items(ui: &mut Ui, d: &Document, m: &mut Items) {
    let (edit, selected) = (d.editable(), anything_selected(d));
    let has_term = term(d).is_some();
    m.add(
        ui,
        "Add to / remove from highlights",
        None,
        has_term,
        Act::Mark,
    );
    filter_items(ui, has_term, m);
    m.cmd(ui, Cmd::AddNextOccurrence, true);
    m.cmd(ui, Cmd::SelectAllOccurrences, true);
    m.cmd(ui, Cmd::SplitIntoLines, selected);
    ui.separator();
    m.cmd(ui, Cmd::Undo, edit);
    m.cmd(ui, Cmd::Redo, edit);
    ui.separator();
    m.add(ui, "Cut", Some(Cmd::Cut), edit && selected, Act::Cut);
    m.add(ui, "Copy", Some(Cmd::Copy), selected, Act::Copy);
    m.cmd(ui, Cmd::Paste, edit);
    let del = egui::KeyboardShortcut::new(Modifiers::NONE, Key::Delete);
    m.add_with_key(ui, "Delete", Some(key_text(del)), edit, Act::Delete);
    ui.separator();
    m.add(ui, "Select all", Some(Cmd::SelectAll), true, Act::SelectAll);
    ui.separator();
    let ops = |f: fn(Op) -> bool| Op::ALL.into_iter().filter(move |&op| f(op)).map(Cmd::Text);
    // With nothing selected these would change the whole document.
    m.submenu(
        ui,
        "Convert the selection",
        edit && d.has_selection(),
        ops(|op| !op.is_line_op() && !op.is_codec_op()),
    );
    m.submenu(ui, "Encode / decode", edit, ops(Op::is_codec_op));
    m.submenu(ui, "Bookmarks", true, Cmd::BOOKMARKS);
    m.submenu(ui, "Folding", true, Cmd::FOLDING);
    m.submenu(ui, "Sort lines", edit, ops(Op::is_line_op));
}

/// `table`: a row of the table view, which has no paste.
fn line_items(ui: &mut Ui, d: &Document, table: bool, m: &mut Items) {
    let (edit, marked) = (d.editable(), !d.bookmarks.is_empty());
    m.add(ui, "Cut lines", None, edit, Act::CutLines);
    m.add(ui, "Copy lines", None, true, Act::CopyLines);
    if !table {
        m.cmd(ui, Cmd::Paste, edit);
    }
    m.add(ui, "Delete lines", None, edit, Act::DeleteLines);
    ui.separator();
    let dup = Cmd::DuplicateLine;
    if table {
        m.add(ui, dup.label(), None, edit, Act::DuplicateRow);
    } else {
        m.cmd(ui, dup, edit);
    }
    ui.separator();
    let toggle = Cmd::ToggleBookmark;
    m.add(ui, toggle.label(), Some(toggle), true, Act::Bookmark);
    ui.separator();
    m.cmd(ui, Cmd::NextBookmark, marked);
    m.cmd(ui, Cmd::PrevBookmark, marked);
    ui.separator();
    m.cmd(ui, Cmd::ClearBookmarks, marked);
}

impl BigTextApp {
    /// Shows the open right-click menu and does what is chosen in it.
    pub(super) fn text_context_menu(&mut self, menu: text_view::Menu) {
        let active = self.docs.get(self.active).is_some_and(|d| d.id == menu.doc);
        // The other file of a comparison or of linked logs: commands would go to the active one.
        let beside = self.diff.as_ref().and_then(|r| r.side.as_ref());
        let Some(d) = self
            .docs
            .iter()
            .chain(beside.map(|s| &*s.doc))
            .find(|d| d.id == menu.doc)
        else {
            return;
        };
        let mut items = Items {
            app: self,
            entries: Vec::new(),
            clicked: None,
        };
        let on_lines = matches!(menu.place, MenuPlace::Line(_));
        context_menu::show(&menu.resp, on_lines, |ui| match (active, &menu.place) {
            (true, MenuPlace::Text) => text_items(ui, d, &mut items),
            (true, MenuPlace::Line(_)) => line_items(ui, d, false, &mut items),
            (true, MenuPlace::Cell(c)) => cell_items(ui, d, c.as_ref(), &mut items),
            (true, MenuPlace::Row(_)) => line_items(ui, d, true, &mut items),
            (false, MenuPlace::Text) => {
                let selected = anything_selected(d);
                items.add(ui, "Copy", Some(Cmd::Copy), selected, Act::Copy);
                items.add(ui, "Select all", Some(Cmd::SelectAll), true, Act::SelectAll);
            }
            (false, _) => items.add(ui, "Copy lines", None, true, Act::CopyLines),
        });
        let (entries, clicked) = (items.entries, items.clicked);
        self.context_entries = entries;
        if let Some(act) = clicked {
            self.text_menu_act(&menu, act);
        }
    }

    /// An open document, or the other file of a comparison.
    pub(super) fn menu_doc(&mut self, id: u64) -> Option<&mut Document> {
        let beside = self.diff.as_mut().and_then(|r| r.side.as_mut());
        self.docs
            .iter_mut()
            .chain(beside.map(|s| &mut *s.doc))
            .find(|d| d.id == id)
    }

    fn text_menu_act(&mut self, menu: &text_view::Menu, act: Act) {
        let ctx = &menu.resp.ctx;
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        match act {
            Act::Run(c) => self.run(ctx, c),
            Act::Cut => self.text_event(ctx, menu.doc, Event::Cut),
            Act::Copy => match &menu.place {
                MenuPlace::Cell(Some(c)) => ctx.copy_text(c.value.clone()),
                MenuPlace::Cell(None) => self.line_too_long(),
                _ => self.text_event(ctx, menu.doc, Event::Copy),
            },
            Act::Delete => self.text_event(ctx, menu.doc, key(Key::Delete, Modifiers::NONE)),
            Act::SelectAll => self.text_event(ctx, menu.doc, key(Key::A, Modifiers::COMMAND)),
            Act::Mark => self.toggle_mark_at_caret(),
            Act::Filter(out) => {
                let d = self.docs.get(self.active);
                if let Some(t) = d.and_then(|d| menu_term(d, &menu.place)) {
                    self.filter_by_text(t, out);
                }
            }
            Act::CutLines | Act::CopyLines | Act::DeleteLines | Act::DuplicateRow => {
                self.lines_act(ctx, menu, act)
            }
            Act::Bookmark => {
                if let Some(d) = self.menu_doc(menu.doc) {
                    d.toggle_bookmark_at(match menu.place {
                        MenuPlace::Line(start) => start,
                        // In the table the caret is at the start of the row.
                        _ => d.view.caret,
                    });
                }
            }
        }
    }

    /// `ev` as if it came from the keyboard, so that column blocks, several cursors and large
    /// copies work the same.
    fn text_event(&mut self, ctx: &egui::Context, id: u64, ev: Event) {
        let mut actions = Vec::new();
        if let Some(d) = self.menu_doc(id) {
            let wrap = text_view::wrap_cols(&d.view);
            text_view::handle_event(ctx, d, ev, wrap, Lang::Plain, &mut actions);
        }
        for a in actions {
            if let ViewAction::CopyLarge { cut, len } = a {
                self.copy_large(id, cut, len);
            }
        }
    }

    fn line_too_long(&mut self) {
        self.notify(
            tr("The line is too long for this command; select the text instead").into(),
            None,
        );
    }

    fn lines_act(&mut self, ctx: &egui::Context, menu: &text_view::Menu, act: Act) {
        let Some(d) = self.menu_doc(menu.doc) else {
            return;
        };
        let lines = match &menu.place {
            MenuPlace::Row(r) => r.clone(),
            _ => d.selected_lines(),
        };
        let Some(lines) = lines else {
            self.line_too_long();
            return;
        };
        if act == Act::DuplicateRow {
            d.duplicate_lines(lines);
            return;
        }
        if act == Act::DeleteLines {
            d.view.block = None;
            d.delete_lines(lines);
            return;
        }
        let before = (d.view.anchor, d.view.caret, d.view.block.take());
        (d.view.anchor, d.view.caret) = (lines.start, lines.end);
        match d.selection_text(text_view::SYNC_COPY_MAX) {
            Some(Ok(text)) => {
                ctx.copy_text(text);
                (d.view.anchor, d.view.caret, d.view.block) = before;
                if act == Act::CutLines {
                    d.view.block = None;
                    d.delete_lines(lines);
                }
            }
            // The worker copies what is selected, so the lines stay selected.
            Some(Err(len)) => self.copy_large(menu.doc, act == Act::CutLines, len),
            None => (d.view.anchor, d.view.caret, d.view.block) = before,
        }
    }

    fn toggle_mark_at_caret(&mut self) {
        let Some(pattern) = self.docs.get(self.active).and_then(term) else {
            return;
        };
        let query = Query {
            pattern,
            ..Default::default()
        };
        let marks = &mut self.settings.marks;
        match marks.iter().position(|m| m.enabled && m.query == query) {
            Some(i) => {
                marks.remove(i);
                self.persist_state();
            }
            None => self.add_mark(query),
        }
    }

    /// Filters by the text as it is, whatever the find bar was set to. The bar opens, as it
    /// shows whether the lines with or without the text are kept.
    fn filter_by_text(&mut self, pattern: String, out: bool) {
        self.search.query = Query {
            pattern,
            case_sensitive: self.search.query.case_sensitive,
            ..Default::default()
        };
        self.search.fields = false;
        self.search.filter_column = None;
        self.search.invert = out;
        self.search.open = true;
        self.start_text_filter();
    }
}
