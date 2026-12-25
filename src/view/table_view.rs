//! Table view for CSV / TSV documents.
//!
//! Virtualized like the text view: only the rows on screen are read (each bounded by the
//! segment length, see `bigtext::text::rows`) and only the visible columns are decoded. A row
//! is a line, so a quoted field that spans lines shows as several rows; the text itself is
//! never changed by the view.

use std::collections::BTreeSet;
use std::ops::Range;

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Event, EventFilter, FontId, Key, Painter, Rect, Sense,
    Stroke, Ui,
};

use std::sync::{Arc, Mutex};

use bigtext::csv::{self, Dialect};
use bigtext::csv_rows::{self, RecordIndex};
use bigtext::jobs::CancelToken;
use bigtext::text::rows::{self, Pending, Row};
use bigtext::text::TextBuf;

use super::highlight::Lang;
use super::text_view::{self, MenuPlace};
use crate::app::document::Document;
use crate::app::i18n::{tr, trf as tr_f};
use crate::menus;

const SCROLLBAR: f32 = 14.0;
/// Columns size themselves to their content up to this many characters; drag the border in
/// the header for more.
const MAX_AUTO_CHARS: usize = 40;
const MIN_CHARS: usize = 3;
/// Width of a column that has not been on screen yet, in characters.
const DEFAULT_CHARS: usize = 12;
const PAD: f32 = 6.0;

pub struct TableState {
    /// Detected from the file the first time the table is shown.
    pub dialect: Option<Dialect>,
    /// The first row holds the column names.
    pub header: bool,
    /// Column widths in points (0 = not measured yet). They grow to fit what has been on
    /// screen, except for columns whose border the user dragged (`fixed`).
    pub widths: Vec<f32>,
    pub fixed: Vec<bool>,
    pub scroll_x: f32,
    /// Selected columns: click a header; Ctrl+click adds or removes one, Shift+click a range.
    pub selected: BTreeSet<usize>,
    anchor: Option<usize>,
    /// Hash of the first line. When it changes (an edit, undo, another delimiter) the columns
    /// may have moved, so the layout and the selection start over.
    first_line: Option<u64>,
    /// Header cells drawn in the last frame (the self-test clicks them).
    pub header_cells: Vec<(usize, Rect)>,
    /// The rows drawn in the last frame as (gutter label, second cell), for the self-test.
    pub shown: Vec<(String, String)>,
    /// Lines before the table (`sep=;`, comments, a title); `dialect.start` is where it begins.
    pub skip: usize,
    /// Columns 0..frozen stay on the left while the others scroll.
    pub frozen: usize,
    /// Columns left out of the view (the file is not changed).
    pub hidden: BTreeSet<usize>,
    /// The layout remembered for the file, put back once its first line is read and the same.
    pub pending: Option<TableLayout>,
    /// The user changed the delimiter, the header switch or a width (the app saves it).
    pub layout_changed: bool,
    /// The layout was chosen (or put back), so it is worth remembering.
    custom: bool,
    /// The column the arrow keys last moved to, with the caret they left: Up and Down keep it
    /// through rows with fewer fields.
    cell_col: Option<(u64, usize)>,
    /// Scroll sideways to show this column (after a move with the keys).
    reveal_col: Option<usize>,
    /// What the right-click menu is open on, and the document's version then.
    menu: Option<(u64, MenuPlace)>,
    /// The document's version when the right button last went down on the table.
    menu_press: Option<u64>,
    /// The cell being edited in place.
    pub editing: Option<CellEdit>,
    /// For the CSV toolbar, as of the last frame: how many columns, and the names of the
    /// selected ones.
    pub ncols: usize,
    pub selected_names: Vec<String>,
    /// A delimiter chosen before the file could be read: applied once the rest is guessed.
    pub want_delim: Option<u8>,
}

/// The cell a right-click menu is open on.
#[derive(Clone, Debug)]
pub struct MenuCell {
    pub value: String,
    /// The value as it is written in the file (quotes inside it doubled), to filter by.
    pub written: String,
}

/// A cell edited in place (Enter, or typing over it).
pub struct CellEdit {
    /// The field's bytes in the document as it was (`version`), quotes included.
    range: Range<u64>,
    version: u64,
    col: usize,
    /// Start of the row it is in.
    row_start: u64,
    pub text: String,
    original: String,
    /// The field was in quotes, and stays so.
    quoted: bool,
    /// The text field is to take the keys (the first frame).
    focus: bool,
}

/// A table's layout as BigText remembers it for a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableLayout {
    pub delim: u8,
    pub header: bool,
    /// FNV-1a of the table's first line: when it changed, the columns may have moved.
    pub sig: u64,
    /// The widths of the columns whose border was dragged.
    pub fixed: Vec<(u16, f32)>,
    pub scroll_x: f32,
}

/// Dragged widths kept per file.
pub const LAYOUT_COLUMNS_MAX: usize = 64;

/// FNV-1a (stable across builds, unlike `DefaultHasher`).
pub fn fnv1a(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &x| {
        (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl Default for TableState {
    fn default() -> Self {
        TableState {
            dialect: None,
            header: true,
            widths: Vec::new(),
            fixed: Vec::new(),
            scroll_x: 0.0,
            selected: BTreeSet::new(),
            anchor: None,
            first_line: None,
            header_cells: Vec::new(),
            shown: Vec::new(),
            skip: 0,
            frozen: 0,
            hidden: BTreeSet::new(),
            pending: None,
            layout_changed: false,
            custom: false,
            cell_col: None,
            reveal_col: None,
            menu: None,
            menu_press: None,
            editing: None,
            ncols: 0,
            selected_names: Vec::new(),
            want_delim: None,
        }
    }
}

impl TableState {
    /// Forgets the column layout and the selection.
    pub fn reset_columns(&mut self) {
        self.widths.clear();
        self.fixed.clear();
        self.scroll_x = 0.0;
        self.selected.clear();
        self.anchor = None;
        self.frozen = 0;
        self.hidden.clear();
    }

    /// The layout to remember for the file: `None` while it is the detected one.
    pub fn layout(&self) -> Option<TableLayout> {
        if let Some(p) = &self.pending {
            return Some(p.clone());
        }
        let (d, sig) = (self.dialect?, self.first_line?);
        if !self.custom {
            return None;
        }
        let fixed = self
            .widths
            .iter()
            .zip(&self.fixed)
            .enumerate()
            .filter(|(_, (_, &f))| f)
            .map(|(c, (&w, _))| (c as u16, w))
            .take(LAYOUT_COLUMNS_MAX)
            .collect();
        Some(TableLayout {
            delim: d.delim,
            header: self.header,
            sig,
            fixed,
            scroll_x: self.scroll_x,
        })
    }

    /// Splits the columns at `delim` instead (the toolbar's Delimiter).
    pub fn set_delim(&mut self, delim: u8) {
        let cur = self.dialect.unwrap_or(Dialect::new(b','));
        self.dialect = Some(Dialect { delim, ..cur });
        self.reset_columns();
        self.changed();
    }

    /// The user changed the layout.
    fn changed(&mut self) {
        self.custom = true;
        self.layout_changed = true;
    }

    /// After the header was edited on purpose (a rename): keep the layout.
    pub fn keep_layout(&mut self) {
        self.first_line = None;
    }

    /// After columns `a` and `b` were exchanged in the document: their widths go with them.
    pub fn columns_swapped(&mut self, a: usize, b: usize) {
        if a.max(b) < self.widths.len() {
            self.widths.swap(a, b);
            self.fixed.swap(a, b);
        }
        self.selected.clear();
        self.selected.insert(b);
        self.anchor = Some(b);
        self.first_line = None;
        let (ha, hb) = (self.hidden.remove(&a), self.hidden.remove(&b));
        if ha {
            self.hidden.insert(b);
        }
        if hb {
            self.hidden.insert(a);
        }
    }

    /// After `cols` were deleted from the document: the other columns keep their widths.
    pub fn columns_deleted(&mut self, cols: &[usize]) {
        for &c in cols.iter().rev() {
            if c < self.widths.len() {
                self.widths.remove(c);
                self.fixed.remove(c);
            }
        }
        self.selected.clear();
        self.anchor = None;
        // The first line changed on purpose; take the new one as it is.
        self.first_line = None;
        let gone = |c: usize| cols.iter().filter(|&&d| d < c).count();
        self.hidden = self
            .hidden
            .iter()
            .filter(|c| !cols.contains(c))
            .map(|&c| c - gone(c))
            .collect();
        self.frozen -= gone(self.frozen);
    }

    fn click_header(&mut self, col: usize, m: egui::Modifiers) {
        match self.anchor {
            Some(a) if m.shift => {
                if !m.command {
                    self.selected.clear();
                }
                self.selected.extend(a.min(col)..=a.max(col));
            }
            _ if m.command => {
                if !self.selected.remove(&col) {
                    self.selected.insert(col);
                }
                self.anchor = Some(col);
            }
            _ => {
                let only = self.selected.len() == 1 && self.selected.contains(&col);
                self.selected.clear();
                if !only {
                    self.selected.insert(col);
                }
                self.anchor = Some(col);
            }
        }
    }
}

pub enum TableAction {
    /// Escape with nothing to drop in the table (no columns selected): the app closes the find
    /// bar, as Escape in the text does.
    Escape,
    /// The right-click menu of a cell or a row number is open (sent every frame it is).
    Menu(text_view::Menu),
    /// Delete these columns (sorted) with their values from every row, after asking.
    DeleteColumns {
        cols: Vec<usize>,
        names: Vec<String>,
    },
    Sort {
        col: usize,
        desc: bool,
    },
    Stats {
        col: usize,
    },
    Filter {
        col: usize,
        name: String,
    },
    Rename {
        col: usize,
        name: String,
    },
    /// Exchange column `col` with its neighbour.
    Move {
        col: usize,
        right: bool,
    },
    /// Write these columns (sorted) to a new file.
    Export {
        cols: Vec<usize>,
    },
    /// Write these columns (all when `None`) as JSON, JSON Lines, Markdown or Excel.
    ExportAs {
        cols: Option<Vec<usize>>,
        format: bigtext::table_export::Format,
    },
    /// Count (and sum) the rows per value of this column.
    GroupBy {
        col: usize,
    },
    /// Rows that meet several conditions, starting with one on this column.
    Conditions {
        col: usize,
    },
    /// Check every row (field counts, quotes, numbers).
    CheckRows,
    /// A pivot table with this column's values as rows.
    Pivot {
        col: usize,
    },
    /// Compare with another table by this column as the key.
    CompareBy {
        col: usize,
    },
    /// A new last column computed by an expression.
    AddColumn,
    /// The distribution of a column's values, under the table.
    Chart {
        col: usize,
    },
    /// Keep columns 0..upto on the left (0: none).
    Freeze {
        upto: usize,
    },
    /// Leave these columns out of the view.
    Hide {
        cols: Vec<usize>,
    },
}

pub struct TableEnv<'a> {
    pub font_size: &'a mut f32,
    pub focus: bool,
    /// Row numbers on the left.
    pub show_gutter: bool,
    pub actions: &'a mut Vec<TableAction>,
}

/// One visible row split into fields.
struct Line {
    row: Row,
    /// Document offset of `bytes[0]` (after the BOM on the first line).
    base: u64,
    bytes: Vec<u8>,
    fields: Vec<Range<usize>>,
}

impl Line {
    /// Where the caret goes in column `col` (the row's end when the row has fewer fields).
    fn cell_start(&self, col: usize) -> u64 {
        let f = self.fields.get(col);
        f.map_or(self.row.end, |f| self.base + f.start as u64)
    }

    fn value(&self, codec: &bigtext::encoding::Codec, d: Dialect, col: usize) -> Option<String> {
        let r = self.fields.get(col)?;
        Some(display(&csv::field_value(codec, d, &self.bytes[r.clone()])))
    }

    /// Index of the field holding document offset `off`.
    fn field_at(&self, off: u64) -> Option<usize> {
        let rel = off.checked_sub(self.base)? as usize;
        self.fields
            .iter()
            .position(|r| rel >= r.start && rel <= r.end)
    }
}

/// Control characters (tabs, line breaks inside quotes) show as spaces.
fn display(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn is_number(s: &str) -> bool {
    let t = s.trim();
    t.bytes().any(|b| b.is_ascii_digit())
        && t.bytes()
            .all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b))
        && t.parse::<f64>().is_ok()
}

fn read_line(doc: &Document, d: Dialect, row: Row) -> Option<Line> {
    let base = row.start.max(doc.min_caret());
    let bytes = doc.buf.read(base..row.end.max(base))?.to_vec();
    let mut fields = Vec::new();
    csv::split_fields(&doc.buf.codec, d, &bytes, &mut fields);
    Some(Line {
        row,
        base,
        bytes,
        fields,
    })
}

fn detect_dialect(doc: &mut Document) {
    if !doc.is_ready() {
        return;
    }
    let start = doc.min_caret();
    let end = (start + 64 * 1024).min(doc.buf.len());
    // Not loaded yet (slow drive): try again on the next frame.
    let Some(sample) = doc.buf.read(start..end) else {
        return;
    };
    let preferred = match doc.effective_lang() {
        Lang::Csv(sep) => sep,
        _ => b',',
    };
    let g = csv::detect_table(
        &doc.buf.codec,
        &sample,
        end == doc.buf.len(),
        preferred,
        start,
    );
    let st = &mut doc.table_state;
    st.dialect = Some(g.dialect);
    st.header = g.header;
    st.skip = g.skip;
}

/// Starts the table after `skip` lines (from the menu), keeping the delimiter and quote.
fn set_skip(doc: &mut Document, skip: usize) {
    let Some(mut d) = doc.table_state.dialect else {
        return;
    };
    let start = doc.min_caret();
    let Some(sample) = doc.buf.read(start..(start + (1 << 20)).min(doc.buf.len())) else {
        return;
    };
    let codec = doc.buf.codec;
    let unit = codec.unit();
    let mut at = 0;
    for _ in 0..skip {
        match codec.find_nl(&sample[at..], start + at as u64) {
            Some(i) => at += i + unit,
            None => {
                at = sample.len();
                break;
            }
        }
    }
    d.start = if skip == 0 { 0 } else { start + at as u64 };
    let st = &mut doc.table_state;
    st.dialect = Some(d);
    st.skip = skip;
    st.reset_columns();
}

/// The record index being read for a document shown as a table (`App::records_tick` starts it).
pub struct RecordsJob {
    pub version: u64,
    pub dialect: Dialect,
    pub data: Arc<Mutex<Arc<RecordIndex>>>,
    pub cancel: CancelToken,
}

/// The record index of `doc` when it is current and some record spans lines; otherwise the
/// rows are lines, as they always were.
fn record_index(doc: &Document) -> Option<Arc<RecordIndex>> {
    let r = doc.records.as_ref()?;
    if r.version != doc.version || Some(r.dialect) != doc.table_state.dialect {
        return None;
    }
    let idx = r.data.lock().unwrap().clone();
    idx.multiline.then_some(idx)
}

/// The table's rows: whole records where the record index has been read (a quoted field may
/// hold line breaks), lines elsewhere.
struct TableRows<'a> {
    buf: &'a TextBuf,
    idx: Option<&'a RecordIndex>,
}

fn table_rows<'a>(buf: &'a TextBuf, idx: &'a Option<Arc<RecordIndex>>) -> TableRows<'a> {
    TableRows {
        buf,
        idx: idx.as_deref(),
    }
}

impl TableRows<'_> {
    fn rec(&self, p: u64) -> Option<&RecordIndex> {
        self.idx.filter(|i| i.covers(p))
    }

    fn row_at(&self, off: u64) -> Result<Row, Pending> {
        match self.rec(off) {
            Some(i) => csv_rows::row_at(self.buf, i, off),
            None => rows::row_at(self.buf, off, None),
        }
    }

    fn next_row(&self, r: &Row) -> Result<Option<Row>, Pending> {
        match self.rec(r.start) {
            Some(i) if r.seg.has_nl || i.covers(r.seg.next) => csv_rows::next_row(self.buf, i, r),
            _ => rows::next_row(self.buf, r, None),
        }
    }

    fn prev_row(&self, r: &Row) -> Result<Option<Row>, Pending> {
        match self.idx {
            Some(i) if r.start > i.first && i.covers(r.start - 1) => {
                csv_rows::prev_row(self.buf, i, r)
            }
            _ => rows::prev_row(self.buf, r, None),
        }
    }

    /// Moves `n` rows down (positive) or up; stops at the document's edges.
    fn step_rows(&self, row: Row, n: i64) -> Result<Row, Pending> {
        let mut r = row;
        for _ in 0..n.unsigned_abs() {
            let next = if n > 0 {
                self.next_row(&r)?
            } else {
                self.prev_row(&r)?
            };
            match next {
                Some(x) => r = x,
                None => break,
            }
        }
        Ok(r)
    }

    /// The `n` rows shown from `top`.
    fn layout(&self, top: u64, n: usize) -> Result<Vec<Row>, Pending> {
        let mut v = Vec::with_capacity(n + 1);
        v.push(self.row_at(top)?);
        while v.len() < n {
            match self.next_row(v.last().unwrap())? {
                Some(r) => v.push(r),
                None => break,
            }
        }
        Ok(v)
    }
}

/// Puts back the layout remembered for the file when its first line is still the one it was
/// saved with; otherwise the columns may have moved, and it is dropped.
fn apply_pending(doc: &mut Document) {
    let Some(d) = doc.table_state.dialect else {
        return;
    };
    let start = d.first(&doc.buf).max(doc.min_caret());
    let idx = record_index(doc);
    let Ok(head) = table_rows(&doc.buf, &idx).row_at(start) else {
        return;
    };
    let Some(first) = doc.buf.read(head.start..head.end) else {
        return;
    };
    let Some(p) = doc.table_state.pending.take() else {
        return;
    };
    let sig = fnv1a(&first);
    if p.sig != sig {
        return;
    }
    let st = &mut doc.table_state;
    st.reset_columns();
    st.dialect = Some(Dialect {
        delim: p.delim,
        ..d
    });
    st.header = p.header;
    for &(c, w) in p.fixed.iter().take(LAYOUT_COLUMNS_MAX) {
        let c = c as usize;
        if st.widths.len() <= c {
            st.widths.resize(c + 1, 0.0);
            st.fixed.resize(c + 1, false);
        }
        st.widths[c] = w;
        st.fixed[c] = true;
    }
    st.scroll_x = p.scroll_x;
    st.first_line = Some(sig);
    st.custom = true;
}

/// Moves the first visible row by `n` rows.
fn step(doc: &mut Document, n: i64) {
    let idx = record_index(doc);
    let tr = table_rows(&doc.buf, &idx);
    if let Ok(top) = tr.row_at(doc.view.top) {
        if let Ok(r) = tr.step_rows(top, n) {
            doc.view.top = r.start;
        }
    }
}

pub fn show(ui: &mut Ui, doc: &mut Document, env: &mut TableEnv) {
    let font = FontId::monospace(*env.font_size / ui.ctx().zoom_factor());
    let (cw, fh) = ui
        .ctx()
        .fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
    let cw = cw.max(1.0);
    let rh = (fh + 8.0).round();
    let area = ui.available_rect_before_wrap();
    let id = ui.id().with(("tableview", doc.id));
    let visuals = ui.visuals().clone();
    guess_dialect(doc);
    if doc.table_state.pending.is_some() {
        apply_pending(doc);
    }
    let dialect = doc.table_state.dialect.unwrap_or(Dialect::new(b','));
    let codec = doc.buf.codec;
    let len = doc.buf.len();

    let (line_est, _) = doc.buf.line_count();
    let gutter_w = if env.show_gutter {
        text_view::digits(line_est).max(3) as f32 * cw + 16.0
    } else {
        0.0
    };
    let header_rect = Rect::from_min_max(
        pos2(area.left() + gutter_w, area.top()),
        pos2(area.right() - SCROLLBAR, area.top() + rh),
    );
    let body = Rect::from_min_max(
        pos2(header_rect.left(), header_rect.bottom()),
        pos2(header_rect.right(), area.bottom() - SCROLLBAR),
    );
    let gutter = Rect::from_min_max(area.min, pos2(header_rect.left(), body.bottom()));
    let vbar = Rect::from_min_max(
        pos2(body.right(), area.top()),
        pos2(area.right(), body.bottom()),
    );
    let hbar = Rect::from_min_max(
        pos2(body.left(), body.bottom()),
        pos2(body.right(), area.bottom()),
    );
    let n_rows = ((body.height() / rh).ceil() as usize).max(1);

    let mut pending = false;
    let table_start = dialect.first(&doc.buf).max(doc.min_caret());
    let rec_idx = record_index(doc);
    let head = match table_rows(&doc.buf, &rec_idx).row_at(table_start) {
        Ok(r) => Some(r),
        Err(Pending) => {
            pending = true;
            None
        }
    };
    let data_start = match (doc.table_state.header, head) {
        (true, Some(h)) if h.seg.is_last(len) => len,
        (true, Some(h)) => h.seg.next,
        _ => table_start,
    };
    if let Some(first) = head.and_then(|h| doc.buf.read(h.start..h.end)) {
        let sig = Some(fnv1a(&first));
        let st = &mut doc.table_state;
        if st.first_line.is_some() && st.first_line != sig {
            let scroll_x = st.scroll_x;
            st.reset_columns();
            st.scroll_x = scroll_x;
        }
        st.first_line = sig;
    }

    // Input, against the current layout.
    let resp = ui.interact(body, id, Sense::click_and_drag());
    let rows_gutter = Rect::from_min_max(pos2(gutter.left(), body.top()), gutter.max);
    let gutter_resp = ui.interact(rows_gutter, id.with("rows"), Sense::click());
    // A press on the row numbers takes the keys too, which saves a cell being edited.
    if env.focus
        && (resp.clicked()
            || resp.is_pointer_button_down_on()
            || gutter_resp.is_pointer_button_down_on()
            || ui.memory(|m| m.focused().is_none()))
    {
        resp.request_focus();
    }
    // Before a cell being edited is saved below: that moves the rows.
    let right_down = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary));
    if right_down && (resp.contains_pointer() || gutter_resp.contains_pointer()) {
        doc.table_state.menu_press = Some(doc.version);
    }
    let menu_resp = [&resp, &gutter_resp]
        .into_iter()
        .find(|r| r.secondary_clicked())
        .or_else(|| {
            [&resp, &gutter_resp]
                .into_iter()
                .find(|r| super::context_menu::is_open(r, false) && !r.clicked())
        })
        .filter(|_| env.focus);
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                tab: false,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: false,
            },
        )
    });
    let mut delete_key = false;
    if doc.is_ready() {
        if ui.rect_contains_pointer(area) {
            handle_wheel(ui, doc, rh, env);
        }
        // The menu has the keys while it is open.
        if resp.has_focus() && menu_resp.is_none() {
            let escape;
            (delete_key, escape) = handle_keys(ui, doc, dialect, n_rows, data_start, cw);
            if escape {
                env.actions.push(TableAction::Escape);
            }
        }
        if doc.view.scroll_to_caret || doc.view.center_caret {
            match scroll_to_caret(doc, dialect, n_rows) {
                Ok(()) => {
                    doc.view.scroll_to_caret = false;
                    doc.view.center_caret = false;
                }
                Err(Pending) => pending = true,
            }
        }
        doc.view.top = doc.view.top.max(data_start);
        // Never scroll past the last row (an empty line after the final line break is not one).
        if len > 0 && doc.view.top >= len && data_start < len {
            if let Ok(r) = table_rows(&doc.buf, &rec_idx).row_at(len - 1) {
                doc.view.top = r.start.max(data_start);
            }
        }
    }

    // Rows on screen, as of this version of the document.
    let rows_version = doc.version;
    let rows: Vec<Row> = if doc.is_ready() && doc.view.top < len {
        match table_rows(&doc.buf, &rec_idx).layout(doc.view.top, n_rows) {
            Ok(r) => r.into_iter().filter(|r| r.start < len).collect(),
            Err(Pending) => {
                pending = true;
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let mut lines = Vec::with_capacity(rows.len());
    for &row in &rows {
        match read_line(doc, dialect, row) {
            Some(l) => lines.push(l),
            None => {
                pending = true;
                break;
            }
        }
    }
    let head_line = if doc.table_state.header {
        head.and_then(|h| read_line(doc, dialect, h))
    } else {
        None
    };

    // Columns: measure the visible ones, then lay out.
    let ncols = lines
        .iter()
        .chain(head_line.as_ref())
        .map(|l| l.fields.len())
        .max()
        .unwrap_or(0)
        .max(doc.table_state.widths.len());
    let st = &mut doc.table_state;
    st.widths.resize(ncols, 0.0);
    st.fixed.resize(ncols, false);
    let default_w = (DEFAULT_CHARS as f32 + 1.0) * cw + 2.0 * PAD;
    let name = |col: usize| -> String {
        match &head_line {
            Some(h) => h
                .value(&codec, dialect, col)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("({})", col + 1)),
            None => tr_f("Column {n}", &[("n", &(col + 1).to_string())]),
        }
    };
    st.hidden.retain(|&c| c < ncols);
    let measure: Vec<usize> =
        visible_columns(&st.widths, default_w, st.scroll_x, body.width()).collect();
    for col in measure {
        if st.fixed[col] || st.hidden.contains(&col) {
            continue;
        }
        let chars = lines
            .iter()
            .filter_map(|l| l.value(&codec, dialect, col))
            .map(|v| v.chars().count())
            .chain([name(col).chars().count() + 1])
            .max()
            .unwrap_or(0);
        let want = (chars.clamp(MIN_CHARS, MAX_AUTO_CHARS) as f32 + 1.0) * cw + 2.0 * PAD;
        st.widths[col] = st.widths[col].max(want);
    }
    let width = |st: &TableState, col: usize| {
        if st.widths[col] > 0.0 {
            st.widths[col]
        } else {
            default_w
        }
    };
    let shown_w = |st: &TableState, col: usize| {
        if st.hidden.contains(&col) {
            0.0
        } else {
            width(st, col)
        }
    };
    let mut xs = Vec::with_capacity(ncols + 1);
    xs.push(0.0f32);
    for col in 0..ncols {
        xs.push(xs[col] + shown_w(st, col));
    }
    // Frozen columns, at most two thirds of the width.
    let mut frozen = st.frozen.min(ncols);
    while frozen > 0 && xs[frozen] > body.width() * 0.66 {
        frozen -= 1;
    }
    let strip = xs[frozen];
    let total = xs[ncols];
    let max_scroll = (total - body.width() + 2.0 * cw).max(0.0);
    // The column the keys moved to comes into view right of the frozen ones (its left edge
    // when it is wider than the room).
    if let Some(c) = st.reveal_col.take().filter(|&c| c >= frozen && c < ncols) {
        let room = body.width() - strip;
        if st.scroll_x > xs[c] - strip || xs[c + 1] - xs[c] > room {
            st.scroll_x = xs[c] - strip;
        } else if st.scroll_x < xs[c + 1] - body.width() {
            st.scroll_x = xs[c + 1] - body.width();
        }
    }
    st.scroll_x = st.scroll_x.clamp(0.0, max_scroll);
    let scroll_x = st.scroll_x;
    let shift = |col: usize| if col < frozen { 0.0 } else { scroll_x };
    // Left and right edges of a column on screen; frozen columns do not scroll.
    let left = |col: usize| body.left() + xs[col] - shift(col);
    let right = |col: usize| body.left() + xs[col + 1] - shift(col);
    let split = body.left() + strip;
    // The part of `r` a column may paint in: the frozen strip, or right of it.
    let clip_of = |col: usize, r: Rect| {
        if col < frozen {
            Rect::from_min_max(r.min, pos2(r.right().min(split), r.bottom()))
        } else {
            Rect::from_min_max(pos2(r.left().max(split), r.top()), r.max)
        }
    };
    let visible: Vec<usize> = (0..ncols)
        .filter(|&c| {
            !st.hidden.contains(&c) && (c < frozen || (right(c) > split && left(c) < body.right()))
        })
        .collect();
    st.selected.retain(|&c| c < ncols);
    let selected = st.selected.clone();
    st.ncols = ncols;
    st.selected_names = selected.iter().map(|&c| name(c)).collect();

    // The Delete key (the CSV toolbar's Columns menu deletes them too).
    let can_delete = !selected.is_empty() && selected.len() < ncols && doc.editable();
    if delete_key && can_delete {
        let cols: Vec<usize> = selected.iter().copied().collect();
        let names = doc.table_state.selected_names.clone();
        env.actions.push(TableAction::DeleteColumns { cols, names });
    }

    // Paint.
    let painter = ui.painter_at(area);
    let grid = visuals.widgets.noninteractive.bg_stroke.color;
    let zebra = if visuals.dark_mode {
        Color32::from_white_alpha(6)
    } else {
        Color32::from_black_alpha(8)
    };
    let text_color = visuals.text_color();
    let weak = visuals.weak_text_color();
    painter.rect_filled(area, 0.0, visuals.extreme_bg_color);
    painter.rect_filled(gutter, 0.0, visuals.faint_bg_color);
    painter.rect_filled(
        header_rect.union(Rect::from_min_max(
            pos2(gutter.left(), header_rect.top()),
            header_rect.max,
        )),
        0.0,
        visuals.faint_bg_color,
    );
    let body_painter = painter.with_clip_rect(body);
    let sel_tint = visuals.selection.bg_fill.gamma_multiply(0.35);
    for &col in visible.iter().filter(|c| selected.contains(c)) {
        let r = Rect::from_min_max(
            pos2(left(col), body.top()),
            pos2(right(col), body.top() + lines.len() as f32 * rh),
        );
        body_painter
            .with_clip_rect(clip_of(col, body))
            .rect_filled(r, 0.0, sel_tint);
    }
    let caret = doc.view.caret;
    let (mut line, line_exact) = lines
        .first()
        .map(|l| doc.buf.line_of(l.row.start))
        .unwrap_or((0, true));
    // Line breaks inside the rows since the last row that started a line (a record whose
    // quoted fields hold line breaks covers several lines).
    let mut inner = 0;
    let mut shown = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        let y = body.top() + i as f32 * rh;
        let row_rect = Rect::from_min_max(pos2(body.left(), y), pos2(body.right(), y + rh));
        let starts_line = l.row.is_first_in_seg() && l.row.seg.line_start;
        if i > 0 && starts_line {
            line += 1 + inner;
            inner = 0;
        }
        if rec_idx.is_some() {
            inner += codec.count_nl(&l.bytes, l.base);
        }
        if i % 2 == 1 {
            body_painter.rect_filled(row_rect, 0.0, zebra);
        }
        for &col in &visible {
            let Some(v) = l.value(&codec, dialect, col) else {
                continue;
            };
            let cell = Rect::from_min_max(pos2(left(col), y), pos2(right(col), y + rh));
            paint_text(
                &body_painter.with_clip_rect(clip_of(col, cell.intersect(body))),
                cell,
                &v,
                &font,
                text_color,
                cw,
                is_number(&v),
            );
        }
        if caret >= l.row.start && caret <= l.row.end.max(l.row.start) {
            if let Some(col) = l.field_at(caret) {
                let cell =
                    Rect::from_min_max(pos2(left(col), y), pos2(right(col), y + rh)).shrink(1.0);
                body_painter.with_clip_rect(clip_of(col, body)).rect_stroke(
                    cell,
                    2.0,
                    Stroke::new(1.5, visuals.selection.stroke.color),
                    egui::StrokeKind::Inside,
                );
            }
        }
        let label = match (starts_line, line_exact, l.row.seg.line_start) {
            (true, true, _) => format!("{}", line + 1),
            (true, false, _) => format!("~{}", line + 1),
            (false, _, false) if l.row.is_first_in_seg() => "↪".into(),
            _ => String::new(),
        };
        shown.push((
            label.clone(),
            l.value(&codec, dialect, 1).unwrap_or_default(),
        ));
        painter.text(
            pos2(gutter.right() - 8.0, y + rh / 2.0),
            Align2::RIGHT_CENTER,
            label,
            font.clone(),
            weak,
        );
        body_painter.hline(body.x_range(), y + rh, Stroke::new(0.5, grid));
    }
    doc.table_state.shown = shown;
    for &col in &visible {
        let x = right(col);
        painter
            .with_clip_rect(clip_of(col, header_rect.union(body)).expand2(vec2(1.0, 0.0)))
            .vline(
                x,
                header_rect.top()..=body.top() + lines.len() as f32 * rh,
                Stroke::new(1.0, grid),
            );
    }
    painter.hline(
        gutter.left()..=header_rect.right(),
        header_rect.bottom(),
        Stroke::new(1.0, grid),
    );
    painter.text(
        pos2(gutter.right() - 8.0, header_rect.center().y),
        Align2::RIGHT_CENTER,
        "#",
        font.clone(),
        weak,
    );

    // Header cells: names, selection, tooltips and resize handles.
    let header_painter = painter.with_clip_rect(header_rect);
    let strong = visuals.strong_text_color();
    let mut header_cells = Vec::with_capacity(visible.len());
    for &col in &visible {
        let cell = Rect::from_min_max(
            pos2(left(col), header_rect.top()),
            pos2(right(col), header_rect.bottom()),
        );
        let on = selected.contains(&col);
        if on {
            header_painter.rect_filled(
                cell.shrink2(vec2(0.5, 0.0)),
                0.0,
                visuals.selection.bg_fill,
            );
        }
        let n = name(col);
        let color = if on {
            visuals.selection.stroke.color
        } else {
            strong
        };
        let hit = clip_of(col, cell.intersect(header_rect));
        paint_text(
            &header_painter.with_clip_rect(hit),
            cell,
            &n,
            &font,
            color,
            cw,
            false,
        );
        let r = ui.interact(hit, id.with(("head", col)), Sense::click());
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, &n)
        });
        if r.clicked() {
            let m = ui.input(|i| i.modifiers);
            doc.table_state.click_header(col, m);
            resp.request_focus();
        }
        let editable = doc.editable();
        // The menu acts on the selected columns when it opens on one of them.
        super::context_menu::show(&r, false, |ui| {
            let cols: Vec<usize> = if selected.contains(&col) {
                selected.iter().copied().collect()
            } else {
                vec![col]
            };
            let names: Vec<String> = cols.iter().map(|&c| name(c)).collect();
            column_menu(ui, env.actions, col, &n, ncols, cols, names, editable);
            ui.separator();
            let unfreeze = frozen == col + 1;
            if ui
                .button(tr(if unfreeze {
                    "Unfreeze columns"
                } else {
                    "Freeze columns up to here"
                }))
                .clicked()
            {
                env.actions.push(TableAction::Freeze {
                    upto: if unfreeze { 0 } else { col + 1 },
                });
                ui.close();
            }
            if ui.button(tr("Hide from the view")).clicked() {
                let cols: Vec<usize> = if selected.contains(&col) {
                    selected.iter().copied().collect()
                } else {
                    vec![col]
                };
                env.actions.push(TableAction::Hide { cols });
                ui.close();
            }
        });
        r.on_hover_text(format!(
            "{n}\n{}\n{}",
            tr_f("Column {n}", &[("n", &(col + 1).to_string())]),
            tr("Click to select; Ctrl+click adds, Shift+click selects a range; right-click for more")
        ));
        header_cells.push((col, hit));
    }
    doc.table_state.header_cells = header_cells;
    for &col in &visible {
        let x = right(col);
        let handle = Rect::from_min_max(
            pos2(x - 4.0, header_rect.top()),
            pos2(x + 4.0, header_rect.bottom()),
        );
        if !header_rect.intersects(handle) {
            continue;
        }
        let r = ui.interact(handle, id.with(("resize", col)), Sense::click_and_drag());
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
        }
        let st = &mut doc.table_state;
        if r.dragged() {
            st.widths[col] = (width(st, col) + r.drag_delta().x).max((MIN_CHARS as f32 + 1.0) * cw);
            st.fixed[col] = true;
        }
        // A triple click counts too: egui makes a double click a triple one when another click
        // came just before it.
        let double = r.double_clicked() || r.triple_clicked();
        if double {
            // Back to fitting the content.
            st.widths[col] = 0.0;
            st.fixed[col] = false;
        }
        if r.drag_stopped() || double {
            st.changed();
        }
    }

    // The cell being edited: a text field over it. Enter saves and goes down, Tab right
    // (Shift+Tab left), Escape cancels, a click elsewhere saves. A row scrolled out of sight
    // is saved too.
    if let Some(mut ed) = doc.table_state.editing.take() {
        let shown_at = lines.iter().position(|l| l.row.start == ed.row_start);
        match shown_at.filter(|_| ed.version == doc.version) {
            Some(i) => {
                let y = body.top() + i as f32 * rh;
                let cell = Rect::from_min_max(pos2(left(ed.col), y), pos2(right(ed.col), y + rh))
                    .intersect(clip_of(ed.col, body));
                let edit_id = id.with("cell-edit");
                let r = ui.put(
                    cell,
                    egui::TextEdit::singleline(&mut ed.text)
                        .id(edit_id)
                        .font(font.clone())
                        .margin(egui::Margin::symmetric(PAD as i8, 2))
                        // Tab stays here to save and go right, not on to the next widget.
                        .lock_focus(true),
                );
                let (esc, enter, tab, shift) = ui.input(|i| {
                    (
                        i.key_pressed(Key::Escape),
                        i.key_pressed(Key::Enter),
                        i.key_pressed(Key::Tab),
                        i.modifiers.shift,
                    )
                });
                if ed.focus {
                    r.request_focus();
                    let mut state =
                        egui::TextEdit::load_state(ui.ctx(), edit_id).unwrap_or_default();
                    let end = egui::text::CCursor::new(ed.text.chars().count());
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(end)));
                    state.store(ui.ctx(), edit_id);
                    ed.focus = false;
                    doc.table_state.editing = Some(ed);
                } else if r.has_focus() && !tab {
                    doc.table_state.editing = Some(ed);
                } else {
                    if !esc {
                        commit_edit(doc, dialect, &ed);
                    }
                    if enter {
                        move_cell(doc, dialect, data_start, CellMove::Rows(1));
                    } else if tab {
                        let n = if shift { -1 } else { 1 };
                        move_cell(doc, dialect, data_start, CellMove::Cols(n));
                    }
                    // The keys go back to the table.
                    if esc || enter || tab {
                        resp.request_focus();
                    }
                }
            }
            None => commit_edit(doc, dialect, &ed),
        }
    }

    // The row and the column under the pointer.
    let hit = |pos: egui::Pos2| {
        let row = ((pos.y - body.top()) / rh).floor().max(0.0) as usize;
        let col = visible
            .iter()
            .copied()
            .find(|&c| pos.x >= left(c) && pos.x < right(c) && (c < frozen || pos.x >= split))
            .filter(|_| pos.x >= body.left());
        (row, col)
    };

    // Clicks in the body: a click puts the caret in the cell, a double click opens it for
    // editing, as Enter does (in the text view when it cannot be edited in place). egui counts
    // a double click as a triple one when another click came less than 0.6 s before it, on any
    // cell, so a triple click opens the cell too. (The third click of a real triple click lands
    // in the cell's editor, not here.)
    if let Some(pos) = resp
        .interact_pointer_pos()
        .filter(|_| resp.clicked() || resp.double_clicked() || resp.triple_clicked())
    {
        let double = resp.double_clicked() || resp.triple_clicked();
        let (i, col) = hit(pos);
        if let (Some(l), Some(col)) = (lines.get(i), col) {
            doc.set_caret(l.cell_start(col), false);
            doc.view.desired_cell = None;
            if double {
                if !start_edit(doc, dialect, data_start, None) {
                    doc.table = false;
                    doc.view.center();
                }
            } else {
                doc.view.scroll_to_caret = false;
            }
        }
    }

    // A right click puts the caret in the cell too; on a row number, at the row's start.
    if let Some(r) = menu_resp {
        if let (true, Some(pos)) = (r.secondary_clicked(), r.interact_pointer_pos()) {
            let (i, col) = hit(pos);
            // Saving a cell when the button went down or in this frame moved the rows (in a
            // file with multiline records they are lines until the records are read again):
            // the next click has them.
            let moved =
                doc.version != rows_version || doc.table_state.menu_press != Some(doc.version);
            let line = lines.get(i).filter(|_| !moved);
            doc.table_state.menu = line.map(|l| {
                let place = match col {
                    Some(c) => MenuPlace::Cell(menu_cell(&codec, dialect, l, c, len)),
                    None => MenuPlace::Row(whole_row(doc, &rec_idx, &l.row)),
                };
                doc.set_caret(col.map_or(l.base, |c| l.cell_start(c)), false);
                doc.view.desired_cell = None;
                doc.view.scroll_to_caret = false;
                (doc.version, place)
            });
        }
        // After a change (an edit, the file read again) the place may be another one.
        let place = doc.table_state.menu.as_ref();
        if let Some((_, place)) = place.filter(|(v, _)| *v == doc.version) {
            env.actions.push(TableAction::Menu(text_view::Menu {
                resp: r.clone(),
                doc: doc.id,
                place: place.clone(),
            }));
        }
    }

    doc.view.text_rect = Some(body);
    doc.view.cell = vec2(cw, rh);
    if doc.view.first_paint.is_none() && !lines.is_empty() {
        doc.view.first_paint = Some(std::time::Instant::now());
    }
    if lines.is_empty() && !pending && doc.is_ready() {
        let msg = tr(if len == 0 {
            "Empty file"
        } else {
            "No data rows"
        });
        painter.text(
            body.center(),
            Align2::CENTER_CENTER,
            msg,
            FontId::proportional(16.0),
            weak,
        );
    }
    if pending {
        painter.text(
            body.right_top() + vec2(-8.0, 4.0),
            Align2::RIGHT_TOP,
            tr("Loading…"),
            FontId::proportional(13.0),
            weak,
        );
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(30));
    }

    if doc.is_ready() {
        text_view::vertical_scrollbar(ui, doc, id, vbar, &rows, None, data_start);
        horizontal_scrollbar(ui, doc, id, hbar, total, body.width(), max_scroll);
    }
}

/// Right-click menu of a column header.
#[allow(clippy::too_many_arguments)]
pub(crate) fn column_menu(
    ui: &mut Ui,
    actions: &mut Vec<TableAction>,
    col: usize,
    name: &str,
    ncols: usize,
    cols: Vec<usize>,
    names: Vec<String>,
    editable: bool,
) {
    let mut act = |ui: &mut Ui, enabled: bool, label: &str, a: TableAction| {
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            actions.push(a);
            ui.close();
        }
    };
    act(
        ui,
        editable,
        tr("Sort ascending (A → Z, 1 → 9)"),
        TableAction::Sort { col, desc: false },
    );
    act(
        ui,
        editable,
        tr("Sort descending (Z → A, 9 → 1)"),
        TableAction::Sort { col, desc: true },
    );
    ui.separator();
    act(ui, true, tr("Statistics…"), TableAction::Stats { col });
    act(ui, true, tr("Chart…"), TableAction::Chart { col });
    act(
        ui,
        true,
        tr("Filter rows by this column…"),
        TableAction::Filter {
            col,
            name: name.to_string(),
        },
    );
    act(
        ui,
        true,
        tr("Filter rows by conditions…"),
        TableAction::Conditions { col },
    );
    act(
        ui,
        true,
        tr("Group rows by this column…"),
        TableAction::GroupBy { col },
    );
    act(
        ui,
        true,
        tr("Pivot by this column…"),
        TableAction::Pivot { col },
    );
    act(
        ui,
        true,
        tr("Compare table by this column…"),
        TableAction::CompareBy { col },
    );
    act(ui, true, tr("Check rows…"), TableAction::CheckRows);
    ui.separator();
    act(
        ui,
        editable,
        tr("Rename…"),
        TableAction::Rename {
            col,
            name: name.to_string(),
        },
    );
    act(ui, editable, tr("Add column…"), TableAction::AddColumn);
    act(
        ui,
        editable && col > 0,
        tr("Move left"),
        TableAction::Move { col, right: false },
    );
    act(
        ui,
        editable && col + 1 < ncols,
        tr("Move right"),
        TableAction::Move { col, right: true },
    );
    ui.separator();
    let label = if cols.len() == 1 {
        tr("Export this column")
    } else {
        tr("Export selected columns")
    };
    menus::button(ui, label, |ui| {
        act(ui, true, "CSV…", TableAction::Export { cols: cols.clone() });
        for format in bigtext::table_export::Format::ALL {
            act(
                ui,
                true,
                &format!("{}…", tr(format.name())),
                TableAction::ExportAs {
                    cols: Some(cols.clone()),
                    format,
                },
            );
        }
    });
    act(
        ui,
        editable && cols.len() < ncols,
        tr("Delete…"),
        TableAction::DeleteColumns { names, cols },
    );
}

/// Columns that overlap the visible width.
fn visible_columns(
    widths: &[f32],
    default_w: f32,
    scroll_x: f32,
    view_w: f32,
) -> impl Iterator<Item = usize> + '_ {
    let mut x = 0.0f32;
    widths.iter().enumerate().filter_map(move |(col, &w)| {
        let w = if w > 0.0 { w } else { default_w };
        let (a, b) = (x, x + w);
        x = b;
        (b > scroll_x && a < scroll_x + view_w).then_some(col)
    })
}

/// Draws `text` in `cell`, cut to fit with an ellipsis; numbers align right.
#[allow(clippy::too_many_arguments)]
fn paint_text(
    painter: &Painter,
    cell: Rect,
    text: &str,
    font: &FontId,
    color: Color32,
    cw: f32,
    right: bool,
) {
    let max = ((cell.width() - 2.0 * PAD) / cw).floor().max(1.0) as usize;
    let shown: String = if text.chars().count() > max {
        text.chars()
            .take(max.saturating_sub(1))
            .chain(['…'])
            .collect()
    } else {
        text.to_string()
    };
    if shown.is_empty() {
        return;
    }
    crate::app::fonts::note_missing(painter.ctx(), font, &shown);
    let y = cell.center().y;
    // Right-to-left text (Hebrew, Arabic…) in reading order: the pieces left to right, each
    // word of right-to-left letters a section of its own, which the shaper turns around and
    // joins. A value that reads right to left aligns right, as numbers do.
    if let Some((pieces, rtl)) = bigtext::text::bidi::display_pieces(&shown) {
        let mut job = egui::text::LayoutJob::default();
        for (r, _) in &pieces {
            job.append(
                &shown[r.clone()],
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color,
                    ..Default::default()
                },
            );
        }
        let galley = painter.ctx().fonts_mut(|f| f.layout_job(job));
        let size = galley.size();
        let x = if right || rtl {
            cell.right() - PAD - size.x
        } else {
            cell.left() + PAD
        };
        painter.galley(pos2(x, y - size.y / 2.0), galley, color);
        return;
    }
    if right {
        painter.text(
            pos2(cell.right() - PAD, y),
            Align2::RIGHT_CENTER,
            shown,
            font.clone(),
            color,
        );
    } else {
        painter.text(
            pos2(cell.left() + PAD, y),
            Align2::LEFT_CENTER,
            shown,
            font.clone(),
            color,
        );
    }
}

/// The dialect guessed once the file can be read, then a delimiter chosen before that.
pub(crate) fn guess_dialect(doc: &mut Document) {
    if doc.table_state.dialect.is_none() {
        detect_dialect(doc);
    }
    if doc.table_state.dialect.is_some() {
        if let Some(delim) = doc.table_state.want_delim.take() {
            use_delim(doc, delim);
        }
    }
}

/// The CSV toolbar's delimiter buttons: the table split at `delim`, the rest of the dialect
/// guessed first when the file was not shown as a table yet.
pub(crate) fn use_delim(doc: &mut Document, delim: u8) {
    if doc.table_state.dialect.is_none() {
        detect_dialect(doc);
    }
    // Still loading: the header, the lines to skip and the quote are guessed first.
    if doc.table_state.dialect.is_none() {
        doc.table_state.want_delim = Some(delim);
        return;
    }
    if doc.table_state.dialect.map(|d| d.delim) != Some(delim) {
        doc.table_state.set_delim(delim);
    }
}

/// The CSV toolbar's Header menu: the header switch, the lines before the table and the quote.
pub(crate) fn header_menu(ui: &mut Ui, doc: &mut Document) {
    let st = &mut doc.table_state;
    let cur = st.dialect.unwrap_or(Dialect::new(b','));
    if ui
        .checkbox(&mut st.header, tr("First row is header"))
        .changed()
    {
        st.changed();
    }
    let mut skip = st.skip;
    ui.horizontal(|ui| {
        ui.label(tr("Skip lines before the table"));
        ui.add(egui::DragValue::new(&mut skip).range(0..=1000));
    });
    ui.horizontal(|ui| {
        ui.label(tr("Quote"));
        for (q, name) in [(b'"', "\""), (b'\'', "'")] {
            if ui.selectable_label(cur.quote == q, name).clicked() && cur.quote != q {
                st.dialect = Some(Dialect { quote: q, ..cur });
                st.reset_columns();
            }
        }
    });
    if skip != doc.table_state.skip {
        set_skip(doc, skip);
    }
}

fn handle_wheel(ui: &mut Ui, doc: &mut Document, rh: f32, env: &mut TableEnv) {
    let (delta, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
    if zoom != 1.0 {
        *env.font_size = (*env.font_size * zoom).clamp(6.0, 72.0);
        return;
    }
    if delta.y != 0.0 {
        let rows_f = -delta.y / rh + doc.view.wheel_rem;
        let n = rows_f.trunc() as i64;
        doc.view.wheel_rem = rows_f - n as f32;
        if n != 0 {
            step(doc, n);
        }
    }
    if delta.x != 0.0 {
        doc.table_state.scroll_x = (doc.table_state.scroll_x - delta.x).max(0.0);
    }
}

/// Whether the row holds its whole record: longer ones are shown in pieces of 64 KB.
fn is_whole(row: &Row, len: u64) -> bool {
    row.seg.line_start && (row.seg.has_nl || row.seg.is_last(len))
}

/// Cell `col` of a row, for its menu; `None` when the row is a piece of a longer one that may
/// hold only a part of the cell (the first piece has all its cells but the last).
fn menu_cell(
    codec: &bigtext::encoding::Codec,
    d: Dialect,
    l: &Line,
    col: usize,
    len: u64,
) -> Option<MenuCell> {
    let before_last = l.row.seg.line_start && col + 1 < l.fields.len();
    if !is_whole(&l.row, len) && !before_last {
        return None;
    }
    let raw = l.fields.get(col).map_or(&[][..], |f| &l.bytes[f.clone()]);
    let value = csv::field_value(codec, d, raw);
    let q = d.quote as char;
    let written = if codec.decode_lossy(raw).starts_with(q) {
        value.replace(q, &format!("{q}{q}"))
    } else {
        value.clone()
    };
    Some(MenuCell { value, written })
}

/// The bytes of the whole row (a record can span lines) with its line break. `None`: a row too
/// long to be sure of.
fn whole_row(doc: &Document, idx: &Option<Arc<RecordIndex>>, row: &Row) -> Option<Range<u64>> {
    if is_whole(row, doc.buf.len()) {
        return Some(row.seg.start.max(doc.min_caret())..row.seg.next);
    }
    // Only when rows are lines is it the line around the piece.
    match idx {
        Some(i) if i.covers(row.start) => None,
        _ => doc.line_range(row.start).map(|(a, b)| a..b),
    }
}

/// The arrow keys and paging move the caret from cell to cell; with Ctrl they scroll. Enter
/// edits the caret's cell, and typing replaces its value. Also undo / redo and the column
/// selection keys. Returns whether Delete was pressed, and Escape with no columns selected.
fn handle_keys(
    ui: &mut Ui,
    doc: &mut Document,
    d: Dialect,
    n_rows: usize,
    data_start: u64,
    cw: f32,
) -> (bool, bool) {
    let page = n_rows.saturating_sub(2).max(1) as i64;
    let events = ui.input(|i| i.events.clone());
    let (mut delete, mut escape) = (false, false);
    let mut typed = String::new();
    for ev in events {
        let (key, m) = match ev {
            Event::Text(t) => {
                typed.push_str(&t);
                continue;
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => (key, modifiers),
            _ => continue,
        };
        if m.alt {
            continue;
        }
        let ctrl = m.command;
        if key == Key::Enter && !ctrl && !m.shift {
            // The Enter that opened the field must not close it in the same frame.
            if start_edit(doc, d, data_start, None) {
                ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
                return (false, false);
            }
            continue;
        }
        match key {
            Key::Z if ctrl && m.shift => doc.redo(),
            Key::Z if ctrl => doc.undo(),
            Key::Y if ctrl => doc.redo(),
            Key::Delete => delete = true,
            // The Escape that cancels a cell edit is the editor's (egui took the focus from
            // it before the editor is drawn). Otherwise the first Escape drops the selected
            // columns, and one with none goes to the app.
            Key::Escape if doc.table_state.editing.is_some() => {}
            Key::Escape if !doc.table_state.selected.is_empty() => doc.table_state.selected.clear(),
            Key::Escape => escape = true,
            Key::ArrowDown if ctrl => step(doc, 1),
            Key::ArrowUp if ctrl => step(doc, -1),
            Key::ArrowRight if ctrl => doc.table_state.scroll_x += 8.0 * cw,
            Key::ArrowLeft if ctrl => {
                doc.table_state.scroll_x = (doc.table_state.scroll_x - 8.0 * cw).max(0.0)
            }
            Key::ArrowDown => move_cell(doc, d, data_start, CellMove::Rows(1)),
            Key::ArrowUp => move_cell(doc, d, data_start, CellMove::Rows(-1)),
            Key::ArrowRight => move_cell(doc, d, data_start, CellMove::Cols(1)),
            Key::ArrowLeft => move_cell(doc, d, data_start, CellMove::Cols(-1)),
            // A page: the rows and the caret move together.
            Key::PageDown | Key::PageUp => {
                let n = if key == Key::PageDown { page } else { -page };
                step(doc, n);
                move_cell(doc, d, data_start, CellMove::Rows(n));
            }
            Key::Home if ctrl => move_cell(doc, d, data_start, CellMove::First),
            Key::End if ctrl => move_cell(doc, d, data_start, CellMove::Last),
            Key::Home => move_cell(doc, d, data_start, CellMove::RowStart),
            Key::End => move_cell(doc, d, data_start, CellMove::RowEnd),
            _ => {}
        }
    }
    // Typing over a cell edits it with what was typed; the field must not get it again.
    if !typed.is_empty() && start_edit(doc, d, data_start, Some(typed)) {
        ui.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(_))));
    }
    (delete, escape)
}

/// Opens the caret's cell for editing, with `typed` in place of its value when given. A
/// read-only document, a caret outside the data rows or a row not read yet open nothing. A
/// value with line breaks, or a row of 64 KB or more, opens in the text view instead.
fn start_edit(doc: &mut Document, d: Dialect, data_start: u64, typed: Option<String>) -> bool {
    let len = doc.buf.len();
    let caret = doc.view.caret;
    if !doc.editable() || caret < data_start || data_start >= len {
        return false;
    }
    let idx = record_index(doc);
    let Ok(row) = table_rows(&doc.buf, &idx).row_at(caret.min(len - 1)) else {
        return false;
    };
    let Some(line) = read_line(doc, d, row) else {
        return false;
    };
    let Some(col) = line.field_at(caret) else {
        return false;
    };
    let f = line.fields[col].clone();
    let raw = &line.bytes[f.clone()];
    let codec = doc.buf.codec;
    let value = csv::field_value(&codec, d, raw);
    if value.contains(['\n', '\r']) || line.bytes.len() >= 64 * 1024 {
        doc.table = false;
        doc.view.center();
        return true;
    }
    let quoted = codec
        .decode_lossy(raw)
        .trim_start()
        .starts_with(d.quote as char);
    doc.table_state.editing = Some(CellEdit {
        range: line.base + f.start as u64..line.base + f.end as u64,
        version: doc.version,
        col,
        row_start: row.start,
        text: typed.unwrap_or_else(|| value.clone()),
        original: value,
        quoted,
        focus: true,
    });
    true
}

/// Writes an edited cell's text into the document as one undoable edit, in quotes when the
/// field was quoted or the text needs them, and leaves the caret at the cell's start. Nothing
/// changes when the text is the same or the document changed meanwhile.
fn commit_edit(doc: &mut Document, d: Dialect, ed: &CellEdit) {
    if ed.version != doc.version || ed.text == ed.original {
        return;
    }
    let q = d.quote as char;
    let field = if ed.quoted {
        format!("{q}{}{q}", ed.text.replace(q, &format!("{q}{q}")))
    } else {
        csv::quote_field(&ed.text, d)
    };
    let bytes = doc.buf.codec.encode(&field);
    doc.edit(
        ed.range.clone(),
        &bytes,
        crate::app::document::EditKind::Other,
    );
    doc.table_state.keep_layout();
    doc.set_caret(ed.range.start, false);
}

/// Where the keys move the caret in the table.
#[derive(Clone, Copy, Debug)]
enum CellMove {
    /// Rows down (positive) or up, in the same column.
    Rows(i64),
    /// Columns right or left, in the same row (hidden columns are passed over).
    Cols(i64),
    RowStart,
    RowEnd,
    /// The first data row's first column.
    First,
    /// The last row, in the same column.
    Last,
}

/// Moves the caret to the start of another cell. From outside the data rows (the header, a
/// line before the table) any move goes to the first data row. Nothing happens while the rows
/// it needs are not read yet.
fn move_cell(doc: &mut Document, d: Dialect, data_start: u64, mv: CellMove) {
    let len = doc.buf.len();
    if data_start >= len {
        return;
    }
    let idx = record_index(doc);
    let tr = table_rows(&doc.buf, &idx);
    let caret = doc.view.caret;
    let Ok(first) = tr.row_at(data_start) else {
        return;
    };
    // The row the caret is in (the header's column counts too), and the data row it is.
    let at = match tr.row_at(caret.min(len - 1)) {
        Ok(r) => r,
        Err(Pending) => return,
    };
    let at_line = read_line(doc, d, at);
    let col_now = at_line
        .as_ref()
        .and_then(|l| l.field_at(caret))
        .unwrap_or(0);
    let (cur, cur_line) = if caret >= data_start {
        (Some(at), at_line)
    } else {
        (None, None)
    };
    // Up and Down keep the column they were in, through rows with fewer fields.
    let col = match doc.table_state.cell_col {
        Some((at, c)) if at == caret => c,
        _ => col_now,
    };
    let hidden = &doc.table_state.hidden;
    let shown = |c: &usize| !hidden.contains(c);
    let nfields = cur_line.as_ref().map_or(1, |l| l.fields.len());
    let first_col = (0..nfields).find(shown).unwrap_or(0);
    let (row, col) = match (mv, cur) {
        (CellMove::First, _) | (_, None) => (first, if cur.is_none() { col } else { first_col }),
        (CellMove::Rows(n), Some(r)) => match tr.step_rows(r, n) {
            Ok(t) if t.start < data_start => (first, col),
            // Not the empty line after a final line break.
            Ok(t) if t.start >= len => match tr.row_at(len - 1) {
                Ok(last) => (last, col),
                Err(Pending) => return,
            },
            Ok(t) => (t, col),
            Err(Pending) => return,
        },
        (CellMove::Cols(n), Some(r)) => {
            let mut c = col_now.min(nfields - 1);
            for _ in 0..n.unsigned_abs() {
                let next = if n > 0 {
                    (c + 1..nfields).find(shown)
                } else {
                    (0..c).rev().find(shown)
                };
                match next {
                    Some(x) => c = x,
                    None => break,
                }
            }
            (r, c)
        }
        (CellMove::RowStart, Some(r)) => (r, first_col),
        (CellMove::RowEnd, Some(r)) => (r, (0..nfields).rev().find(shown).unwrap_or(0)),
        (CellMove::Last, Some(_)) => match tr.row_at(len - 1) {
            Ok(t) => (t, col),
            Err(Pending) => return,
        },
    };
    let Some(line) = read_line(doc, d, row) else {
        return;
    };
    let c = col.min(line.fields.len().saturating_sub(1));
    doc.set_caret(line.cell_start(c), false);
    doc.view.desired_cell = None;
    doc.table_state.cell_col = Some((doc.view.caret, col));
    doc.table_state.reveal_col = Some(c);
}

/// Brings the cell with the caret on screen (after go to line, find next, a click elsewhere):
/// its row, and its column right of the frozen ones.
fn scroll_to_caret(doc: &mut Document, d: Dialect, n_rows: usize) -> Result<(), Pending> {
    let idx = record_index(doc);
    let tr = table_rows(&doc.buf, &idx);
    let row = tr.row_at(doc.view.caret)?;
    if doc.table_state.reveal_col.is_none() {
        doc.table_state.reveal_col =
            read_line(doc, d, row).and_then(|l| l.field_at(doc.view.caret));
    }
    let top = doc.view.top;
    let on_screen = row.start >= top && {
        let shown = tr.layout(top, n_rows.saturating_sub(1).max(1))?;
        shown.iter().any(|r| r.start == row.start)
    };
    if doc.view.center_caret || !on_screen {
        let back = if doc.view.center_caret || row.start < top {
            (n_rows / 2) as i64
        } else {
            n_rows.saturating_sub(2) as i64
        };
        doc.view.top = tr.step_rows(row, -back)?.start;
    }
    Ok(())
}

fn horizontal_scrollbar(
    ui: &mut Ui,
    doc: &mut Document,
    id: egui::Id,
    bar: Rect,
    content: f32,
    view_w: f32,
    max_scroll: f32,
) {
    let painter = ui.painter_at(bar);
    let v = ui.visuals();
    painter.rect_filled(bar, 0.0, v.faint_bg_color);
    if max_scroll <= 0.0 {
        return;
    }
    let st = &mut doc.table_state;
    let track_w = bar.width();
    let thumb_w = (track_w * view_w / content.max(1.0)).clamp(24.0_f32.min(track_w), track_w);
    let x = bar.left() + (track_w - thumb_w) * (st.scroll_x / max_scroll).clamp(0.0, 1.0);
    let thumb = Rect::from_min_max(
        pos2(x, bar.top() + 2.0),
        pos2(x + thumb_w, bar.bottom() - 2.0),
    );
    let r = ui.interact(bar, id.with("hbar"), Sense::click_and_drag());
    let color = if r.dragged() || r.hovered() {
        v.widgets.hovered.bg_fill
    } else {
        v.widgets.inactive.bg_fill
    };
    painter.rect_filled(thumb, 4.0, color);
    let frac = (st.scroll_x / max_scroll).clamp(0.0, 1.0) as f64;
    let at = r.interact_pointer_pos().map(|p| p.x);
    let to = super::scrollbar::thumb_drag(ui, &r, at, (bar.left(), track_w), (x, thumb_w), frac);
    if let Some(f) = to {
        st.scroll_x = f as f32 * max_scroll;
    }
}
