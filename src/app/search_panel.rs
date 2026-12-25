//! Find / replace panel, "Find All" results list and directed find-next/previous jobs.

use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Key, RichText, TextEdit};

use bigtext::encoding::Codec;
use bigtext::jobs::{self, CancelToken, Progress, Throttle};
use bigtext::search::{self, Matcher, Query, SearchEnd};
use bigtext::text::{rows, TextBuf};

use super::document::Document;
use super::i18n::{tr, trf};
use super::match_values::{SendTo, ValuesTo};
use super::{BigTextApp, Msg};
use crate::menus;

/// Maximum number of results kept by "Find All".
pub const RESULT_CAP: usize = 1_000_000;
/// Patterns remembered in the search history.
pub const HISTORY_MAX: usize = 30;
/// The find window: the column of fields and options, and the column of buttons.
const WINDOW_FIELDS_WIDTH: f32 = 470.0;
const WINDOW_BUTTON_WIDTH: f32 = 132.0;
/// The find and replace fields of the window: taller than egui's, like a dialog's.
const WINDOW_FIELD_MARGIN: egui::Margin = egui::Margin::symmetric(6, 6);
const WINDOW_FIELD_HEIGHT: f32 = 28.0;
/// The tip of the "by fields" option of the bar and the window.
const FIELDS_TIP: &str = "Filter by fields: JSON Lines, logfmt (key=value), or the columns of web server and syslog logs. .status >= 500 and (.method = POST or .time >= 10:00); also ==, !=, <, in (a, b), contains, ~ regex, exists, missing, not";

/// What the find bar or window asked for in this frame, run once it is drawn.
#[derive(Default)]
struct SearchActions {
    next: Option<bool>,
    all: bool,
    cancel: bool,
    close: bool,
    replace: bool,
    replace_all: bool,
    preview: bool,
    filter: bool,
    mark: bool,
}

#[derive(Default)]
pub struct ResultsData {
    pub matches: Vec<(u64, u64)>,
    pub capped: bool,
    pub done: bool,
    pub end: Option<SearchEnd>,
    pub elapsed: Option<Duration>,
    /// grep ran on the SSH server (no read speed to show).
    pub server: bool,
    /// What went wrong on the server.
    pub error: Option<String>,
}

pub struct SearchResults {
    pub query: Query,
    pub version: u64,
    pub range: Range<u64>,
    pub data: Arc<Mutex<ResultsData>>,
    pub cancel: CancelToken,
    pub progress: Progress,
}

impl SearchResults {
    pub fn is_running(&self) -> bool {
        !self.data.lock().unwrap().done
    }
}

pub struct FindJob {
    pub cancel: CancelToken,
}

#[derive(Default)]
pub struct SearchUi {
    pub open: bool,
    pub replace_open: bool,
    pub query: Query,
    pub replace_with: String,
    pub in_selection: bool,
    pub focus_find: bool,
    pub status: String,
    pub show_results: bool,
    /// Filter: keep the lines without a match.
    pub invert: bool,
    /// Filter: the pattern is a field query over JSON Lines (`.level == "error"`).
    pub fields: bool,
    pub show_filter: bool,
    /// Filter a table by this column only (0-based).
    pub filter_column: Option<usize>,
    /// The Narrow row of the filter view: a condition to add, and whether lines must lack it.
    pub narrow: String,
    pub narrow_exclude: bool,
    /// Recent patterns, newest first.
    pub history: Vec<String>,
    /// Position while stepping through the history with the arrow keys.
    history_pos: Option<usize>,
    /// Keep the current entry of the Find All and filter lists in view.
    pub results_rows: super::keynav::RowReveal,
    pub filter_rows: super::keynav::RowReveal,
    /// Where the Find All header's "Matching lines ▾" and "Matches ▾" buttons were, and the
    /// items of the menu that was open (last frame).
    pub send_buttons: [Option<egui::Rect>; 2],
    pub send_items: Vec<(SendTo, egui::Rect)>,
    compiled: Option<(Query, Codec, Result<Arc<Matcher>, String>)>,
    /// The inner size the find window was last given (it follows what it shows).
    window_size: Option<egui::Vec2>,
    /// Whether the find window was usable last frame (no dialog of BigText's was open).
    window_enabled: bool,
    /// The open question or error is shown in the find window, not in BigText's.
    pub(super) dialog_in_window: bool,
}

impl SearchUi {
    /// Compiled matcher for the current query in the given encoding (cached).
    pub fn matcher(&mut self, codec: Codec) -> Result<Arc<Matcher>, String> {
        if let Some((q, c, r)) = &self.compiled {
            if *q == self.query && *c == codec {
                return r.clone();
            }
        }
        let r = Matcher::new(&self.query, codec).map(Arc::new);
        self.compiled = Some((self.query.clone(), codec, r.clone()));
        r
    }

    /// Puts the current pattern at the top of the history.
    pub fn remember(&mut self) {
        let p = self.query.pattern.clone();
        if p.is_empty() {
            return;
        }
        self.history.retain(|h| *h != p);
        self.history.insert(0, p);
        self.history.truncate(HISTORY_MAX);
        self.history_pos = None;
    }

    /// Up/Down in the find field: older/newer history entries.
    fn step_history(&mut self, older: bool) {
        if self.history.is_empty() {
            return;
        }
        let next = match (self.history_pos, older) {
            (None, true) => Some(0),
            (None, false) => None,
            (Some(i), true) => Some((i + 1).min(self.history.len() - 1)),
            (Some(0), false) => None,
            (Some(i), false) => Some(i - 1),
        };
        self.history_pos = next;
        self.query.pattern = next.map(|i| self.history[i].clone()).unwrap_or_default();
    }
}

impl BigTextApp {
    pub(crate) fn open_search(&mut self, replace: bool) {
        self.search.open = true;
        // The window shows the replace field for Ctrl+H only; the compact bar keeps it once open.
        self.search.replace_open = replace || self.settings.find_bar && self.search.replace_open;
        self.search.focus_find = true;
        // Prefill from a short single-line selection.
        if let Some(d) = self.docs.get(self.active) {
            let (s, e) = d.selection();
            if e > s && e - s <= 256 {
                if let Some(b) = d.buf.read(s..e) {
                    let t = d.buf.codec.decode_lossy(&b);
                    if !t.contains('\n') {
                        self.search.query.pattern = if self.search.query.regex {
                            regex_syntax::escape(&t)
                        } else {
                            t
                        };
                    }
                }
            }
        }
    }

    /// Starts a streaming "Find All" over the document (or the selection).
    pub(crate) fn find_all(&mut self) {
        if !self.docs.get(self.active).is_some_and(|d| d.is_ready()) {
            return;
        }
        let window = match self.time_window(super::time_range::After::FindAll) {
            super::time_range::Window::Wait => return,
            super::time_range::Window::Bytes(a, b) => Some(a..b),
            super::time_range::Window::All => None,
        };
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let m = match self.search.matcher(d.buf.codec) {
            Ok(m) => m,
            Err(e) => {
                self.search.status = e;
                return;
            }
        };
        let range = if let Some(w) = window {
            w
        } else if self.search.in_selection && d.has_selection() {
            let (s, e) = d.selection();
            s..e
        } else {
            0..d.buf.len()
        };
        self.search.remember();
        let d = &mut self.docs[self.active];
        if let Some(r) = d.results.take() {
            r.cancel.cancel();
        }
        let data = Arc::new(Mutex::new(ResultsData::default()));
        let cancel = CancelToken::new();
        let progress = Progress::new(range.end - range.start);
        let results = SearchResults {
            query: self.search.query.clone(),
            version: d.version,
            range: range.clone(),
            data: data.clone(),
            cancel: cancel.clone(),
            progress: progress.clone(),
        };
        d.results = Some(results);
        self.search.show_results = true;
        let waker = self.waker.clone();
        // A file read in place over SSH is searched where it is.
        if let Some(file) = d
            .remote_ssh
            .clone()
            .filter(|_| bigtext::remote::server_can_search(&self.search.query, &d.buf.codec))
        {
            let (q, whole) = (self.search.query.clone(), range == (0..d.buf.len()));
            data.lock().unwrap().server = true;
            jobs::spawn("find-all-server", move || {
                use bigtext::remote::{grep_script, run_grep, ssh_script, Pick};
                let started = Instant::now();
                let part = (!whole).then_some((range.start, range.end));
                let cmd = ssh_script(&file, &grep_script(&file.path, &q, part, Pick::All));
                let (mut batch, mut count, mut capped) = (Vec::with_capacity(4096), 0usize, false);
                let mut throttle = Throttle::new(Duration::from_millis(50));
                let r = run_grep(cmd, range.start, &cancel, |s, e| {
                    if count >= RESULT_CAP {
                        capped = true;
                        return false;
                    }
                    batch.push((s, e));
                    count += 1;
                    progress.set_done(e - range.start);
                    if batch.len() >= 4096 || throttle.ready() {
                        data.lock().unwrap().matches.append(&mut batch);
                        waker();
                    }
                    true
                });
                let mut g = data.lock().unwrap();
                g.matches.append(&mut batch);
                g.capped = capped;
                g.done = true;
                g.end = Some(if cancel.is_cancelled() {
                    SearchEnd::Cancelled
                } else {
                    SearchEnd::Completed
                });
                g.error = r.err();
                g.elapsed = Some(started.elapsed());
                drop(g);
                waker();
            });
            return;
        }
        let snap = d.buf.snapshot();
        jobs::spawn("find-all", move || {
            let started = Instant::now();
            let mut batch: Vec<(u64, u64)> = Vec::with_capacity(4096);
            let mut count = 0usize;
            let mut throttle = Throttle::new(Duration::from_millis(50));
            let mut capped = false;
            let end =
                search::search_forward_par(&snap, &m, range, &cancel, Some(&progress), |s, e| {
                    if count >= RESULT_CAP {
                        capped = true;
                        return false;
                    }
                    batch.push((s, e));
                    count += 1;
                    if batch.len() >= 4096 || throttle.ready() {
                        data.lock().unwrap().matches.append(&mut batch);
                        waker();
                    }
                    true
                });
            let mut g = data.lock().unwrap();
            g.matches.append(&mut batch);
            g.capped = capped;
            g.done = true;
            g.end = Some(end);
            g.elapsed = Some(started.elapsed());
            drop(g);
            waker();
        });
    }

    /// Find next/previous from the caret. Uses complete "Find All" results when they are valid,
    /// otherwise runs a directed search on a worker (works before any full search finishes).
    pub(crate) fn find_next(&mut self, forward: bool) {
        if self.search.query.pattern.is_empty() {
            self.open_search(false);
            return;
        }
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        if !d.is_ready() {
            return;
        }
        let m = match self.search.matcher(d.buf.codec) {
            Ok(m) => m,
            Err(e) => {
                self.search.status = e;
                return;
            }
        };
        let (s, e) = d.selection();
        let from = if forward { e } else { s };
        if self.search.history.first() != Some(&self.search.query.pattern) {
            self.search.remember();
        }
        let d = &mut self.docs[self.active];
        let skip_empty = s == e
            && d.last_found == Some((s, e))
            && d.last_find_query.as_ref().is_some_and(|(version, query)| {
                *version == d.version && *query == self.search.query
            });
        d.last_find_query = Some((d.version, self.search.query.clone()));
        d.last_found = None;
        if let Some(j) = d.find_job.take() {
            j.cancel.cancel();
        }
        // Fast path: complete results for the same query and version.
        if let Some(data) = self.complete_results() {
            let g = data.lock().unwrap();
            let v = &g.matches;
            if v.is_empty() {
                self.search.status = tr("No matches").into();
                return;
            }
            let i = v.partition_point(|&(ms, _)| ms < from);
            let idx = if forward {
                let step = skip_empty && v.get(i) == Some(&(s, e));
                (i + usize::from(step)) % v.len()
            } else if i > 0 {
                i - 1
            } else {
                v.len() - 1
            };
            let (ms, me) = v[idx];
            drop(g);
            let d = &mut self.docs[self.active];
            d.select(ms, me);
            d.view.center();
            // The counter next to the find field shows "i of n".
            d.last_found = Some((ms, me));
            self.search.status.clear();
            return;
        }
        self.start_match_count();
        let d = &mut self.docs[self.active];
        let cancel = CancelToken::new();
        d.find_job = Some(FindJob {
            cancel: cancel.clone(),
        });
        let snap = d.buf.snapshot();
        let version = d.version;
        let id = d.id;
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        // Over SSH: grep on the server finds the next match from the caret.
        if let Some(file) = d
            .remote_ssh
            .clone()
            .filter(|_| bigtext::remote::server_can_search(&self.search.query, &snap.codec))
        {
            let q = self.search.query.clone();
            jobs::spawn("find-next-server", move || {
                use bigtext::remote::{grep_script, run_grep, ssh_script, Pick};
                let len = snap.len();
                let mut error = None;
                let mut one = |range: (u64, u64), pick: Pick| {
                    let mut f = None;
                    if range.1 > range.0 {
                        let cmd =
                            ssh_script(&file, &grep_script(&file.path, &q, Some(range), pick));
                        if let Err(e) = run_grep(cmd, range.0, &cancel, |a, b| {
                            f = Some((a, b));
                            pick == Pick::Last
                        }) {
                            error = Some(e);
                        }
                    }
                    f
                };
                let mut wrapped = false;
                let found = if forward {
                    one((from, len), Pick::First).or_else(|| {
                        wrapped = true;
                        one((0, from), Pick::First)
                    })
                } else {
                    one((0, from), Pick::Last).or_else(|| {
                        wrapped = true;
                        one((from, len), Pick::Last)
                    })
                };
                if cancel.is_cancelled() {
                    return;
                }
                if let Some(e) = error.filter(|_| found.is_none()) {
                    let _ = tx.send(Msg::Error(e));
                }
                let _ = tx.send(Msg::Found {
                    doc: id,
                    version,
                    found,
                    wrapped,
                });
                waker();
            });
            self.search.status = tr("Searching on the server…").into();
            return;
        }
        jobs::spawn("find-next", move || {
            let len = snap.len();
            let mut wrapped = false;
            let found = if forward {
                let first = |range: Range<u64>, skip_empty: bool| {
                    let mut f = None;
                    search::search_forward(&snap, &m, range, &cancel, None, |a, b| {
                        // Once wrapped, even the only empty match can be selected again.
                        if skip_empty && (a, b) == (from, from) {
                            return true;
                        }
                        f = Some((a, b));
                        false
                    });
                    f
                };
                first(from..len, skip_empty).or_else(|| {
                    wrapped = true;
                    first(0..(from + m.overlap()).min(len), false)
                })
            } else {
                search::search_backward(&snap, &m, 0, from, &cancel).or_else(|| {
                    wrapped = true;
                    search::search_backward(&snap, &m, from, len, &cancel)
                })
            };
            if !cancel.is_cancelled() {
                let _ = tx.send(Msg::Found {
                    doc: id,
                    version,
                    found,
                    wrapped,
                });
                waker();
            }
        });
        self.search.status = tr("Searching…").into();
    }

    pub(super) fn on_found(
        &mut self,
        doc: u64,
        version: u64,
        found: Option<(u64, u64)>,
        wrapped: bool,
    ) {
        let Some(d) = self.docs.iter_mut().find(|d| d.id == doc) else {
            return;
        };
        d.find_job = None;
        if d.version != version {
            return;
        }
        d.last_found = found;
        match found {
            Some((s, e)) => {
                d.select(s, e);
                d.view.center();
                self.search.status = if wrapped {
                    tr("Wrapped around").into()
                } else {
                    String::new()
                };
            }
            None => self.search.status = tr("No matches").into(),
        }
        if !self.search.status.is_empty() {
            self.announcement = Some(self.search.status.clone());
        }
    }

    /// The compact find bar: one row over the text (View → Compact find bar).
    pub(super) fn search_panel(&mut self, ui: &mut egui::Ui) {
        let codec = self.active_codec();
        let mut act = SearchActions::default();
        ui.horizontal(|ui| {
            ui.label(tr("Find"));
            self.find_field(ui, 320.0, None, &mut act);
            if let Some((text, tip)) = self.match_counter() {
                ui.label(RichText::new(text).monospace().weak())
                    .on_hover_text(tip);
            }
            self.history_button(ui);
            menus::button(ui, "★", |ui| self.saved_menu(ui))
                .response
                .on_hover_text(tr("Saved searches"));
            self.ai_button(ui);
            let q = &mut self.search.query;
            ui.toggle_value(&mut q.case_sensitive, RichText::new("Aa").monospace())
                .on_hover_text(tr("Case sensitive"));
            ui.toggle_value(&mut q.whole_word, RichText::new("W").monospace())
                .on_hover_text(tr("Whole word"));
            ui.toggle_value(&mut q.regex, RichText::new(".*").monospace())
                .on_hover_text(tr("Regular expression (linear time)"));
            ui.toggle_value(&mut q.dot_all, RichText::new("\\n").monospace())
                .on_hover_text(tr("Multiline: dot matches newline"));
            ui.toggle_value(
                &mut self.search.in_selection,
                RichText::new("Sel").monospace(),
            )
            .on_hover_text(tr("Search in selection (Find All / Replace All)"));
            let tip = self
                .range_label()
                .unwrap_or_else(|| tr("Search and filter only between two times").to_string());
            if ui
                .selectable_label(
                    self.range.active.is_some(),
                    RichText::new(tr("Time")).monospace(),
                )
                .on_hover_text(tip)
                .clicked()
            {
                self.open_time_range();
            }
            if ui
                .button("◀")
                .on_hover_text(tr("Find previous (Shift+F3)"))
                .clicked()
            {
                act.next = Some(false);
            }
            if ui.button("▶").on_hover_text(tr("Find next (F3)")).clicked() {
                act.next = Some(true);
            }
            if ui.button(tr("Find All")).clicked() {
                act.all = true;
            }
            ui.separator();
            ui.toggle_value(&mut self.search.invert, RichText::new("!").monospace())
                .on_hover_text(tr("Filter: keep the lines WITHOUT a match"));
            ui.toggle_value(&mut self.search.fields, RichText::new("{}").monospace())
                .on_hover_text(tr(FIELDS_TIP));
            if ui
                .button(tr("Filter"))
                .on_hover_text(tr("Show only the lines with a match (Ctrl+Shift+F)"))
                .clicked()
            {
                act.filter = true;
            }
            self.filter_column_note(ui);
            if ui
                .button(tr("Mark"))
                .on_hover_text(tr(
                    "Highlight this pattern in its own colour (View → Highlights)",
                ))
                .clicked()
            {
                act.mark = true;
            }
            if self.find_all_running() && ui.button(tr("Cancel")).clicked() {
                act.cancel = true;
            }
            if ui.small_button("×").clicked() {
                act.close = true;
            }
            if !self.search.status.is_empty() {
                ui.label(&self.search.status);
            }
        });
        self.regex_error(ui, codec);
        if self.search.replace_open {
            ui.horizontal(|ui| {
                ui.label(tr("Replace"));
                self.replace_field(ui, 320.0, None, &mut act);
                if ui.button(tr("Replace")).clicked() {
                    act.replace = true;
                }
                if ui.button(tr("Replace All")).clicked() {
                    act.replace_all = true;
                }
                if ui.button(tr("Preview")).clicked() {
                    act.preview = true;
                }
            });
        }
        self.run_search_actions(act);
    }

    /// The Find / Find and Replace window: fields and named options on the left, the buttons in
    /// a column on the right (the default; View → Compact find bar turns it into a row).
    /// The find window; `enabled` is false while a dialog of BigText's is open.
    pub(super) fn search_window(&mut self, ctx: &egui::Context, enabled: bool) {
        if self.confirm.is_none() && self.error.is_none() {
            self.search.dialog_in_window = false;
        }
        if !self.search.open || self.settings.find_bar {
            self.search.dialog_in_window = false;
            return;
        }
        let codec = self.active_codec();
        let mut act = SearchActions::default();
        let mut open = true;
        let title = if self.search.replace_open {
            tr("Find and Replace")
        } else {
            tr("Find")
        };
        if ctx.embed_viewports() {
            // One window only (the self-test, the tour and the demo, which drive and capture
            // BigText's window): the find window is drawn inside it, at its top right.
            let area = ctx.content_rect();
            egui::Window::new(title)
                .id(egui::Id::new("search_window"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_pos(egui::pos2(area.right() - 720.0, area.top() + 90.0).max(area.min))
                .show(ctx, |ui| {
                    if !enabled {
                        ui.disable();
                    }
                    self.search_window_body(ui, codec, &mut act);
                });
        } else {
            // A window of its own (a viewport), so it can be moved past the edges of BigText's
            // window.
            let id = egui::ViewportId::from_hash_of("search_window");
            if self.search.focus_find {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            // A dialog of BigText's has just opened.
            let dialog_opened = !enabled && self.search.window_enabled;
            self.search.window_enabled = enabled;
            let size = self.search.window_size.unwrap_or(egui::vec2(640.0, 260.0));
            let builder = egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size(size)
                .with_resizable(false)
                .with_minimize_button(false)
                .with_maximize_button(false);
            ctx.show_viewport_immediate(id, builder, |ui, _class| {
                if ui.input(|i| i.viewport().close_requested()) {
                    open = false;
                }
                // A question or an error that comes up while this window has the keyboard (Replace
                // All asking about the disk) shows here: BigText's window may be behind this one,
                // and Wayland lets neither be brought forward.
                if dialog_opened && ui.input(|i| i.viewport().focused == Some(true)) {
                    if self.confirm.is_some() || self.error.is_some() {
                        self.search.dialog_in_window = true;
                    } else {
                        ui.ctx().send_viewport_cmd_to(
                            egui::ViewportId::ROOT,
                            egui::ViewportCommand::Focus,
                        );
                    }
                }
                // The keys of the search work in this window too.
                if enabled {
                    self.search_shortcuts(ui.ctx());
                }
                let content = egui::CentralPanel::default()
                    .show(ui, |ui| {
                        if !enabled {
                            ui.disable();
                        }
                        self.search_window_body(ui, codec, &mut act)
                    })
                    .inner;
                // The window takes the size of what it shows (the replace field, a status, a
                // question).
                let mut used = content.max.to_vec2() + egui::vec2(8.0, 8.0);
                if self.search.dialog_in_window {
                    let ctx = ui.ctx().clone();
                    let dialog = self.confirm_modal(&ctx).or_else(|| self.error_modal(&ctx));
                    if let Some(r) = dialog {
                        used = used.max(r.size() + egui::vec2(32.0, 32.0));
                    }
                }
                if self
                    .search
                    .window_size
                    .is_none_or(|s| (s - used).length() > 0.5)
                {
                    self.search.window_size = Some(used);
                    // On Wayland a window that cannot be resized keeps its first size as its
                    // smallest and largest one: they change with it.
                    for cmd in [
                        egui::ViewportCommand::MinInnerSize(used),
                        egui::ViewportCommand::MaxInnerSize(used),
                        egui::ViewportCommand::InnerSize(used),
                    ] {
                        ui.ctx().send_viewport_cmd(cmd);
                    }
                }
            });
        }
        if !open {
            act.close = true;
        }
        self.run_search_actions(act);
    }

    /// What the find window shows; returns the rectangle it took.
    fn search_window_body(
        &mut self,
        ui: &mut egui::Ui,
        codec: Codec,
        act: &mut SearchActions,
    ) -> egui::Rect {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 3.0);
        ui.vertical(|ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(WINDOW_FIELDS_WIDTH);
                    self.search_window_fields(ui, act);
                });
                ui.add_space(10.0);
                ui.vertical(|ui| self.search_window_buttons(ui, act));
            });
            if !self.search.status.is_empty() {
                ui.separator();
                ui.label(&self.search.status);
            }
            self.regex_error(ui, codec);
        })
        .response
        .rect
    }

    /// Ctrl+F, Ctrl+H, F3, Shift+F3 and Ctrl+Shift+F while the find window has the keyboard.
    fn search_shortcuts(&mut self, ctx: &egui::Context) {
        use super::commands::Cmd;
        for (cmd, k) in self.keymap.bound() {
            if matches!(
                cmd,
                Cmd::Find | Cmd::Replace | Cmd::FindNext | Cmd::FindPrev | Cmd::Filter
            ) && ctx.input_mut(|i| i.consume_shortcut(&k))
            {
                self.run(ctx, cmd);
            }
        }
    }

    fn search_window_fields(&mut self, ui: &mut egui::Ui, act: &mut SearchActions) {
        ui.horizontal(|ui| {
            ui.label(tr("Find"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((text, tip)) = self.match_counter() {
                    ui.label(RichText::new(text).monospace().weak())
                        .on_hover_text(tip);
                }
            });
        });
        // Room for the three buttons right of the field.
        let width = (ui.available_width() - 96.0).max(160.0);
        ui.horizontal(|ui| {
            // The buttons beside the field are as tall as it.
            ui.spacing_mut().interact_size.y = WINDOW_FIELD_HEIGHT;
            self.find_field(ui, width, Some(WINDOW_FIELD_MARGIN), act);
            self.history_button(ui);
            menus::button(ui, "★", |ui| self.saved_menu(ui))
                .response
                .on_hover_text(tr("Saved searches"));
            self.ai_button(ui);
        });
        if self.search.replace_open {
            ui.label(tr("Replace with"));
            self.replace_field(ui, width, Some(WINDOW_FIELD_MARGIN), act);
        }
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            let column = (ui.available_width() - 16.0) / 2.0;
            ui.vertical(|ui| {
                ui.set_width(column);
                let q = &mut self.search.query;
                ui.checkbox(&mut q.case_sensitive, tr("Case sensitive"));
                ui.checkbox(&mut q.whole_word, tr("Whole word"));
                ui.checkbox(&mut q.regex, tr("Regular expression"))
                    .on_hover_text(tr("Regular expression (linear time)"));
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.add_enabled(
                        q.regex,
                        egui::Checkbox::new(&mut q.dot_all, tr("Dot matches newline")),
                    )
                    .on_hover_text(tr("Multiline: dot matches newline"));
                });
                ui.separator();
                ui.checkbox(&mut self.search.in_selection, tr("In selection"))
                    .on_hover_text(tr("Search in selection (Find All / Replace All)"));
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width(column);
                ui.label(RichText::new(tr("Filter")).weak());
                ui.checkbox(&mut self.search.invert, tr("Lines without a match"))
                    .on_hover_text(tr("Filter: keep the lines WITHOUT a match"));
                ui.checkbox(&mut self.search.fields, tr("By fields"))
                    .on_hover_text(tr(FIELDS_TIP));
                // Wrapped: a range ("between … and …") goes on under the label instead of
                // widening the window.
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("Time range"));
                    let text = self.range_label().unwrap_or_else(|| tr("Off").to_string());
                    if ui
                        .link(text)
                        .on_hover_text(tr("Search and filter only between two times"))
                        .clicked()
                    {
                        self.open_time_range();
                    }
                });
                ui.horizontal(|ui| self.filter_column_note(ui));
            });
        });
    }

    fn search_window_buttons(&mut self, ui: &mut egui::Ui, act: &mut SearchActions) {
        let size = [WINDOW_BUTTON_WIDTH, 22.0];
        let button = |ui: &mut egui::Ui, text: &str| ui.add_sized(size, egui::Button::new(text));
        // The default button: what Enter in the field does.
        let selection = ui.visuals().selection;
        let next = egui::Button::new(RichText::new(tr("Find next")).color(selection.stroke.color))
            .fill(selection.bg_fill);
        if ui
            .add_sized(size, next)
            .on_hover_text(tr("Find next (F3)"))
            .clicked()
        {
            act.next = Some(true);
        }
        if button(ui, tr("Find previous"))
            .on_hover_text(tr("Find previous (Shift+F3)"))
            .clicked()
        {
            act.next = Some(false);
        }
        if button(ui, tr("Find All")).clicked() {
            act.all = true;
        }
        if self.find_all_running() && button(ui, tr("Cancel")).clicked() {
            act.cancel = true;
        }
        if self.search.replace_open {
            ui.add_space(5.0);
            if button(ui, tr("Replace")).clicked() {
                act.replace = true;
            }
            if button(ui, tr("Replace All")).clicked() {
                act.replace_all = true;
            }
            if button(ui, tr("Preview")).clicked() {
                act.preview = true;
            }
        }
        ui.add_space(5.0);
        if button(ui, tr("Filter"))
            .on_hover_text(tr("Show only the lines with a match (Ctrl+Shift+F)"))
            .clicked()
        {
            act.filter = true;
        }
        if button(ui, tr("Mark"))
            .on_hover_text(tr(
                "Highlight this pattern in its own colour (View → Highlights)",
            ))
            .clicked()
        {
            act.mark = true;
        }
    }

    /// The pattern field of the bar and the window: Ctrl+F selects the pattern, Enter and
    /// Shift+Enter find the next and previous match, Esc closes, Up/Down step through the history.
    /// `margin`: the window's taller field (`None`: egui's own, in the compact bar).
    fn find_field(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        margin: Option<egui::Margin>,
        act: &mut SearchActions,
    ) {
        let mut field = TextEdit::singleline(&mut self.search.query.pattern)
            .desired_width(width)
            .hint_text(tr("text or regex"))
            .font(egui::TextStyle::Monospace);
        if let Some(m) = margin {
            field = field.margin(m);
        }
        let r = ui.add(field);
        if self.search.focus_find {
            // Ctrl+F selects the pattern (the old one, or the selection just put there), so
            // typing replaces it.
            r.request_focus();
            select_all(ui.ctx(), r.id, &self.search.query.pattern);
            self.search.focus_find = false;
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            act.next = Some(!ui.input(|i| i.modifiers.shift));
            r.request_focus();
        }
        if escaped(ui, &r) {
            act.close = true;
        }
        if r.has_focus() {
            let (up, down) = ui.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                )
            });
            if up || down {
                self.search.step_history(up);
            }
        }
    }

    fn replace_field(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        margin: Option<egui::Margin>,
        act: &mut SearchActions,
    ) {
        let mut field = TextEdit::singleline(&mut self.search.replace_with)
            .desired_width(width)
            .hint_text("$1, ${name}, \\n, \\t")
            .font(egui::TextStyle::Monospace);
        if let Some(m) = margin {
            field = field.margin(m);
        }
        let r = ui.add(field);
        if escaped(ui, &r) {
            act.close = true;
        }
    }

    /// ▾: the recent patterns.
    fn history_button(&mut self, ui: &mut egui::Ui) {
        let history = self.search.history.clone();
        ui.add_enabled_ui(!history.is_empty(), |ui| {
            menus::button(ui, "▾", |ui| {
                for h in history {
                    let label: String = h.chars().take(80).collect();
                    if ui.button(RichText::new(label).monospace()).clicked() {
                        self.search.query.pattern = h;
                        self.search.focus_find = true;
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(tr("Clear history")).clicked() {
                    self.search.history.clear();
                }
            })
            .response
            .on_hover_text(tr("Search history (Up/Down in the field)"));
        });
    }

    fn ai_button(&mut self, ui: &mut egui::Ui) {
        if ui
            .button(RichText::new("AI").monospace())
            .on_hover_text(tr(
                "Write the pattern from a description or from the selected lines (AI)",
            ))
            .clicked()
        {
            self.open_ai_regex();
        }
    }

    fn open_time_range(&mut self) {
        self.range.open = true;
        if let Some(a) = &self.range.active {
            (self.range.from, self.range.to) = (a.from.clone(), a.to.clone());
        }
    }

    /// "in column N ×" while Filter looks at one column of a table.
    fn filter_column_note(&mut self, ui: &mut egui::Ui) {
        let table = self.docs.get(self.active).is_some_and(|d| d.table);
        if let (Some(c), true) = (self.search.filter_column, table) {
            ui.label(
                RichText::new(trf("in column {n}", &[("n", &(c + 1).to_string())]))
                    .color(super::theme::info_text(ui)),
            )
            .on_hover_text(tr(
                "Filter looks at this column only (set from a column header's menu)",
            ));
            if ui
                .small_button("×")
                .on_hover_text(tr("Filter in all columns"))
                .clicked()
            {
                self.search.filter_column = None;
            }
        }
    }

    /// The engine's message points at the error with a caret, so it is shown in full, in
    /// monospace, while typing.
    fn regex_error(&mut self, ui: &mut egui::Ui, codec: Codec) {
        if self.search.query.pattern.is_empty() {
            return;
        }
        if let Err(e) = self.search.matcher(codec) {
            let color = ui.visuals().error_fg_color;
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(RichText::new(regex_error_text(&e)).monospace().color(color));
                });
        }
    }

    fn active_codec(&self) -> Codec {
        self.docs
            .get(self.active)
            .map(|d| d.buf.codec)
            .unwrap_or(Codec::utf8())
    }

    fn find_all_running(&self) -> bool {
        self.docs
            .get(self.active)
            .and_then(|d| d.results.as_ref())
            .is_some_and(|r| r.is_running())
    }

    fn run_search_actions(&mut self, act: SearchActions) {
        if act.close {
            self.search.open = false;
        }
        if act.cancel {
            if let Some(r) = self.docs.get(self.active).and_then(|d| d.results.as_ref()) {
                r.cancel.cancel();
            }
        }
        if act.all {
            self.find_all();
        }
        if let Some(fwd) = act.next {
            self.find_next(fwd);
        }
        if act.replace {
            self.replace_current();
        }
        if act.replace_all {
            self.replace_all();
        }
        if act.preview {
            self.replace_preview();
        }
        if act.filter {
            self.start_filter();
        }
        if act.mark {
            self.add_mark_from_search();
        }
    }

    pub(super) fn results_panel(&mut self, ui: &mut egui::Ui) {
        let font = FontId::monospace(self.settings.font_size.min(14.0));
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let Some(r) = &d.results else { return };
        let (n, capped, done, elapsed, end, server, error) = {
            let g = r.data.lock().unwrap();
            (
                g.matches.len(),
                g.capped,
                g.done,
                g.elapsed,
                g.end,
                g.server,
                g.error.clone(),
            )
        };
        let mut close = false;
        let mut jump = None;
        let mut lines_action: Option<SendTo> = None;
        let mut values_action: Option<ValuesTo> = None;
        let (mut send_buttons, mut send_items) = ([None; 2], Vec::new());
        ui.horizontal(|ui| {
            let mut s = trf("{n} matches", &[("n", &super::filter_panel::fmt_count(n as u64))]);
            if capped {
                s.push_str(&trf(" (capped at {n} — more exist)", &[("n", &super::filter_panel::fmt_count(RESULT_CAP as u64))]));
            }
            ui.strong(s);
            if !done && server {
                // grep on the server says nothing until it finds something.
                ui.add(egui::Spinner::new());
                ui.label(tr("searching on the server"));
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            } else if !done {
                ui.add(egui::ProgressBar::new(r.progress.fraction()).desired_width(160.0).text(format!("{} {:.0}%", tr("searching"), r.progress.fraction() * 100.0)));
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            } else if let Some(e) = &error {
                ui.colored_label(ui.visuals().error_fg_color, e).on_hover_text(e);
            } else if let (Some(t), true) = (elapsed, server) {
                let note = if end == Some(SearchEnd::Cancelled) { tr(" (cancelled)") } else { "" };
                ui.label(format!("{} {:.2}s{note}", tr("on the server in"), t.as_secs_f64()));
            } else if let Some(t) = elapsed {
                let mb = (r.range.end - r.range.start) as f64 / (1024.0 * 1024.0);
                let note = if end == Some(SearchEnd::Cancelled) { tr(" (cancelled)") } else { "" };
                ui.label(format!("{} {:.2}s ({:.0} MB/s){note}", tr("in"), t.as_secs_f64(), mb / t.as_secs_f64().max(1e-6)));
            }
            if r.version != d.version {
                ui.colored_label(super::theme::warn_text(ui), tr("stale (document changed)"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").clicked() {
                    close = true;
                }
                ui.add_enabled_ui(done && r.version == d.version && n > 0, |ui| {
                    // Right to left: they read "Top values…  Matches ▾  Matching lines ▾".
                    let (b, to) = send_menu(ui, tr("Matching lines"), tr("Every line with a match: save to a file, copy or open in a new tab"), &mut send_items);
                    (send_buttons[0], lines_action) = (Some(b), to);
                    let (b, to) = send_menu(ui, tr("Matches"), tr("Only the matched text (or a group of it), one per line: save to a file, copy or open in a new tab"), &mut send_items);
                    (send_buttons[1], values_action) = (Some(b), to.map(ValuesTo::Lines));
                    if ui.add(egui::Button::new(tr("Top values…")).small()).on_hover_text(tr("Count the different matched texts (or a group of them), most frequent first")).clicked() {
                        values_action = Some(ValuesTo::Top);
                    }
                });
            });
        });
        let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font)) + 2.0;
        let stale = r.version != d.version;
        let data = r.data.clone();
        let buf = &d.buf;
        let caret = d.view.caret;
        // The match the caret is in (F4 steps through them) stays in view.
        let cur = (!stale)
            .then(|| {
                let g = data.lock().unwrap();
                let i = g
                    .matches
                    .partition_point(|&(s, _)| s <= caret)
                    .checked_sub(1)?;
                (caret <= g.matches[i].1).then_some(i)
            })
            .flatten();
        let mut list = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(y) = self
            .search
            .results_rows
            .offset(cur, row_h + ui.spacing().item_spacing.y)
        {
            list = list.vertical_scroll_offset(y);
        }
        let mut drawn = 0..0;
        let out = list.show_rows(ui, row_h, n, |ui, range| {
            drawn = range.clone();
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            let g = data.lock().unwrap();
            for i in range {
                let Some(&(s, e)) = g.matches.get(i) else {
                    break;
                };
                let (line, exact) = buf.line_of(s.min(buf.len()));
                let job = snippet_job(buf, s, e, line, exact, &font, ui.visuals(), stale);
                let sel = caret >= s && caret <= e;
                let resp = ui.selectable_label(sel, job);
                if resp.clicked() {
                    jump = Some((s, e));
                }
            }
        });
        self.search
            .results_rows
            .seen(drawn, out.inner_rect.height());
        if let Some((s, e)) = jump {
            if !stale {
                d.select(s, e);
                d.view.center();
            }
        }
        if close {
            if let Some(r) = d.results.take() {
                r.cancel.cancel();
            }
            self.search.show_results = false;
        }
        self.search.send_buttons = send_buttons;
        self.search.send_items = send_items;
        if let Some(to) = values_action {
            self.open_values(to);
        }
        if let Some(to) = lines_action {
            self.send_found_lines(to);
        }
    }

    /// The "Matching lines ▾" menu of Find All: every line with a match to a file, the
    /// clipboard or a new tab.
    pub(crate) fn send_found_lines(&mut self, to: SendTo) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        let Some(r) = &d.results else { return };
        let m = match Matcher::new(&r.query, d.buf.codec) {
            Ok(m) => Arc::new(m),
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        let (snap, id, name) = (d.buf.snapshot(), d.id, d.title.clone());
        // Filter finds matches inside this exact range, then expands each hit to a whole line.
        let spec = bigtext::filter::FilterSpec {
            range: Some((r.range.start, r.range.end)),
            ..Default::default()
        };
        let bytes = r.range.end.saturating_sub(r.range.start);
        match to {
            SendTo::File => {
                self.save_lines_dialog(snap, m, spec, Vec::new(), &name);
            }
            SendTo::Clipboard => self.copy_lines(snap, m, spec, Vec::new(), id),
            SendTo::NewTab => {
                let file = lines_file_name(d);
                let title = trf(
                    "Lines with “{pattern}” ({name})",
                    &[
                        (
                            "pattern",
                            &super::match_values::short_pattern(&r.query.pattern),
                        ),
                        ("name", &name),
                    ],
                );
                self.spawn_new_tab(
                    tr("Collecting lines").into(),
                    &file,
                    title,
                    move |w, progress, cancel| {
                        progress.set_total(bytes);
                        Ok(bigtext::filter::write_lines_to(
                            &snap,
                            &m,
                            spec,
                            &[],
                            w,
                            cancel,
                            Some(progress),
                        )?
                        .map(|n| {
                            trf(
                                "{n} lines",
                                &[("n", &super::filter_panel::fmt_count(n.lines))],
                            )
                        }))
                    },
                );
            }
        }
    }

    /// Matches to highlight in the visible range of the active document.
    pub(super) fn view_highlighter(&mut self) -> Option<Arc<Matcher>> {
        if !self.search.open || self.search.query.pattern.is_empty() {
            return None;
        }
        let codec = self.docs.get(self.active)?.buf.codec;
        self.search.matcher(codec).ok()
    }

    /// Everything painted behind the text of the active document, bottom to top: highlights
    /// (marks), the other occurrences of the selected text, and search matches.
    pub(crate) fn view_highlights(
        &mut self,
        dark: bool,
    ) -> impl Fn(&TextBuf, Range<u64>) -> Vec<(u64, u64, Color32)> {
        let found = self.view_highlighter();
        let marks = match self.docs.get(self.active).map(|d| d.buf.codec) {
            Some(c) => self.mark_matchers(c),
            None => Vec::new(),
        };
        let occ = self.occurrence_matcher();
        let pair = self.caret_pair();
        let pair_color = super::theme::role(
            if dark {
                Color32::from_rgba_unmultiplied(110, 170, 255, 85)
            } else {
                Color32::from_rgba_unmultiplied(40, 110, 230, 65)
            },
            super::theme::Tone::Info,
            dark,
        );
        // The file labels of a merged log, each in its file's colour.
        let tags: Vec<(Arc<Matcher>, usize)> = self
            .docs
            .get(self.active)
            .and_then(|d| d.merged.as_ref())
            .map(|t| t.matchers.iter().cloned().zip(0..).collect())
            .unwrap_or_default();
        let found_color = super::theme::role(
            if dark {
                Color32::from_rgba_unmultiplied(200, 160, 0, 90)
            } else {
                Color32::from_rgba_unmultiplied(255, 200, 0, 120)
            },
            super::theme::Tone::Found,
            dark,
        );
        let occ_color = if dark {
            Color32::from_white_alpha(30)
        } else {
            Color32::from_black_alpha(30)
        };
        move |b: &TextBuf, r: Range<u64>| {
            let mut v = Vec::new();
            let mut add = |m: &Matcher, color: Color32| {
                v.extend(
                    search::matches_in_view(b, m, r.clone(), 2000)
                        .into_iter()
                        .map(|(s, e)| (s, e, color)),
                )
            };
            for (m, c) in &tags {
                add(m, super::marks::fill(*c, dark));
            }
            for (m, c) in &marks {
                add(m, super::marks::fill(*c, dark));
            }
            if let Some(m) = &occ {
                add(m, occ_color);
            }
            if let Some(m) = &found {
                add(m, found_color);
            }
            // The bracket or tag pair at the caret.
            let ranges = match pair {
                Some(bigtext::brackets::Pair::Brackets(a, b)) => [(a, a + 1), (b, b + 1)],
                Some(bigtext::brackets::Pair::Tags(a, b)) => [a, b],
                None => [(0, 0); 2],
            };
            v.extend(
                ranges
                    .into_iter()
                    .filter(|&(s, e)| e > s && e > r.start && s < r.end)
                    .map(|(s, e)| (s, e, pair_color)),
            );
            v
        }
    }

    /// Matcher for the other occurrences of a short selection on one line (whole words when the
    /// selection is a word), as editors highlight them after a double click.
    fn occurrence_matcher(&mut self) -> Option<Arc<Matcher>> {
        let d = self.docs.get(self.active)?;
        let (s, e) = d.selection();
        if s == e || e - s > 200 || d.hex || !d.is_ready() {
            return None;
        }
        let codec = d.buf.codec;
        let text = codec.decode_lossy(&d.buf.read(s..e)?);
        if text.contains(['\n', '\r'])
            || text.trim().is_empty()
            || (self.search.open && self.search.query.pattern == text)
        {
            return None;
        }
        if let Some((t, c, m)) = &self.occurrences {
            if *t == text && *c == codec {
                return m.clone();
            }
        }
        let word = text.chars().all(|c| c.is_alphanumeric() || c == '_');
        let q = Query {
            pattern: text.clone(),
            case_sensitive: true,
            whole_word: word,
            ..Default::default()
        };
        let m = Matcher::new(&q, codec).ok().map(Arc::new);
        self.occurrences = Some((text, codec, m.clone()));
        m
    }
}

/// Whether Escape was pressed in the find bar's field `r`; the key is used up, so the text view
/// that gets the focus back keeps its selection. egui takes the focus away on Escape before the
/// field is drawn, so a field that has just lost it is where Escape was pressed.
fn escaped(ui: &egui::Ui, r: &egui::Response) -> bool {
    (r.has_focus() || r.lost_focus())
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
}

/// Selects all of `text` in the text field `id` (from the next frame it is drawn).
pub(super) fn select_all(ctx: &egui::Context, id: egui::Id, text: &str) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(text.chars().count()),
        )));
    state.store(ctx, id);
}

/// A regex error without blank lines and the generic first line, its indentation removed
/// evenly so the caret still points at the right character.
fn regex_error_text(e: &str) -> String {
    let lines: Vec<&str> = e
        .lines()
        .filter(|l| !l.trim().is_empty() && l.trim() != "error parsing regex")
        .collect();
    let indent = lines
        .iter()
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| &l[indent.min(l.len())..])
        .collect::<Vec<_>>()
        .join("\n")
}

#[allow(clippy::too_many_arguments)]
fn snippet_job(
    buf: &TextBuf,
    s: u64,
    e: u64,
    line: u64,
    exact: bool,
    font: &FontId,
    v: &egui::Visuals,
    stale: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let weak = TextFormat {
        font_id: font.clone(),
        color: v.weak_text_color(),
        ..Default::default()
    };
    let normal = TextFormat {
        font_id: font.clone(),
        color: if stale {
            v.weak_text_color()
        } else {
            v.text_color()
        },
        ..Default::default()
    };
    let hl = TextFormat {
        font_id: font.clone(),
        color: v.strong_text_color(),
        background: v.selection.bg_fill,
        ..Default::default()
    };
    job.append(
        &format!("{}{:>8}  ", if exact { " " } else { "~" }, line + 1),
        0.0,
        weak,
    );
    let codec = buf.codec;
    let e_vis = e.min(s + 200);
    // Start the leading context on a character boundary so no partial character is shown.
    let pre_start = buf.snap_char(s.saturating_sub(60));
    let (pre, mid, post) = match (
        buf.read(pre_start..s),
        buf.read(s..e_vis),
        buf.read(e_vis..(e_vis + 120).min(buf.len())),
    ) {
        (Some(a), Some(b), Some(c)) => (a.into_owned(), b.into_owned(), c.into_owned()),
        _ => {
            job.append("…", 0.0, normal);
            return job;
        }
    };
    // Cut context at line breaks.
    let pre = match codec.rfind_nl(&pre, pre_start) {
        Some(i) => pre[i + codec.unit()..].to_vec(),
        None => pre,
    };
    let post = match codec.find_nl(&post, e_vis) {
        Some(i) => post[..i].to_vec(),
        None => post,
    };
    let clean = |b: &[u8]| -> String {
        codec
            .decode_lossy(b)
            .chars()
            .map(|c| {
                if c.is_control() {
                    if c == '\t' {
                        ' '
                    } else {
                        '·'
                    }
                } else {
                    c
                }
            })
            .collect()
    };
    let pre_s = clean(&pre);
    job.append(&pre_s, 0.0, normal.clone());
    job.append(&clean(&mid), 0.0, hl);
    if e_vis < e {
        job.append("…", 0.0, normal.clone());
    }
    job.append(&clean(&post), 0.0, normal);
    let _ = rows::TAB_WIDTH;
    job
}

/// A small "name ▾" button with a menu that sends something to a file, the clipboard or a new
/// tab: the button's place and the item picked. The open menu's items go in `items`.
fn send_menu(
    ui: &mut egui::Ui,
    name: &str,
    tip: &str,
    items: &mut Vec<(SendTo, egui::Rect)>,
) -> (egui::Rect, Option<SendTo>) {
    let mut to = None;
    let button = egui::Button::new(format!("{name} ▾")).small();
    let r = menus::custom_button(ui, button, |ui| {
        for (label, t) in [
            (tr("Save to a file…"), SendTo::File),
            (tr("Copy"), SendTo::Clipboard),
            (tr("Open in a new tab"), SendTo::NewTab),
        ] {
            let b = ui.button(label);
            items.push((t, b.rect));
            if b.clicked() {
                to = Some(t);
                ui.close();
            }
        }
    })
    .response;
    let rect = r.rect;
    r.on_hover_text(tip);
    (rect, to)
}

/// The name of a temporary file for some of `d`'s lines. It keeps the document's extension, so
/// the lines are coloured the same way (a .log stays a log), but not a table's: the lines have
/// no header row.
fn lines_file_name(d: &Document) -> String {
    let ext = d
        .path
        .as_deref()
        .filter(|p| !super::document::table_by_default(p))
        .and_then(|p| p.extension())
        .map(|e| e.to_string_lossy().into_owned());
    match ext {
        Some(e) if !e.is_empty() => format!("lines.{e}"),
        _ => "lines.txt".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search_app(text: &str, pattern: &str) -> BigTextApp {
        let mut app = crate::app::test_app();
        let mut doc = Document::untitled(1, 1);
        doc.insert_text(text);
        doc.select(0, 0);
        app.docs = vec![doc];
        app.active = 0;
        app.search.query = Query {
            pattern: pattern.into(),
            regex: true,
            ..Default::default()
        };
        app
    }

    fn next(app: &mut BigTextApp) -> (u64, u64) {
        app.find_next(true);
        if app.docs[0].find_job.is_some() {
            let Msg::Found {
                doc,
                version,
                found,
                wrapped,
            } = app.rx.recv_timeout(Duration::from_secs(5)).unwrap()
            else {
                panic!("expected a find result");
            };
            app.on_found(doc, version, found, wrapped);
        }
        app.docs[0].last_found.expect("expected a match")
    }

    fn set_results(app: &mut BigTextApp, data: ResultsData) {
        let d = &mut app.docs[0];
        d.results = Some(SearchResults {
            query: app.search.query.clone(),
            version: d.version,
            range: 0..d.buf.len(),
            data: Arc::new(Mutex::new(data)),
            cancel: CancelToken::new(),
            progress: Progress::new(d.buf.len()),
        });
    }

    #[test]
    fn find_next_ignores_incomplete_results() {
        for (end, error, matches) in [
            (SearchEnd::Cancelled, None, vec![]),
            (SearchEnd::Cancelled, None, vec![(0, 3)]),
            (SearchEnd::Unavailable, None, vec![]),
            (SearchEnd::Completed, Some("server error".into()), vec![]),
        ] {
            let mut app = search_app("hit\nhit", "hit");
            app.docs[0].select(0, 3);
            set_results(
                &mut app,
                ResultsData {
                    done: true,
                    end: Some(end),
                    error,
                    matches,
                    ..Default::default()
                },
            );
            assert_eq!(next(&mut app), (4, 7));
        }
    }

    #[test]
    fn complete_results_step_through_anchors_without_a_worker() {
        let mut app = search_app("a\nb", "^");
        set_results(
            &mut app,
            ResultsData {
                done: true,
                end: Some(SearchEnd::Completed),
                matches: vec![(0, 0), (2, 2)],
                ..Default::default()
            },
        );
        for pos in [0, 2, 0] {
            app.find_next(true);
            assert!(app.docs[0].find_job.is_none());
            assert_eq!(app.docs[0].last_found, Some((pos, pos)));
        }
    }

    #[test]
    fn find_next_steps_over_an_anchor_only_after_finding_it() {
        let mut app = search_app("a\nb", "^");
        assert_eq!(next(&mut app), (0, 0));
        assert_eq!(next(&mut app), (2, 2));
        assert_eq!(next(&mut app), (0, 0));
        app.search.query.pattern = r"\A".into();
        assert_eq!(next(&mut app), (0, 0));
        assert!(app.search.status.is_empty());
        assert_eq!(next(&mut app), (0, 0));
        assert_eq!(app.search.status, tr("Wrapped around"));
    }

    #[test]
    fn matching_lines_searches_the_selection_and_copies_whole_lines() {
        let mut app = search_app("hit outside\nin hit line\nhit outside", "hit");
        app.docs[0].select(5, 18);
        app.search.in_selection = true;
        app.find_all();
        app.docs[0].select(0, 0);
        app.send_found_lines(SendTo::Clipboard);
        let Msg::Copied { result, .. } = app.rx.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("expected copied lines");
        };
        assert_eq!(result.unwrap(), "in hit line\n");
    }

    #[test]
    fn regex_error_keeps_the_caret_under_the_error() {
        let q = Query {
            pattern: "ab(cd".into(),
            regex: true,
            ..Default::default()
        };
        let e = Matcher::new(&q, Codec::utf8()).err().unwrap();
        let t = regex_error_text(&e);
        let lines: Vec<&str> = t.lines().collect();
        let pat = lines.iter().position(|l| l.contains("ab(cd")).expect(&t);
        let caret = lines[pat + 1];
        assert_eq!(caret.trim(), "^", "{t}");
        assert_eq!(caret.find('^'), lines[pat].find('('), "{t}");
    }
}
