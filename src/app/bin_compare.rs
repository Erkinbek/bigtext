//! File → Compare binary files… (issue #33): the document, in the hex view, compared byte by
//! byte with another file ([`bigtext::bindiff`]). The other file is shown beside it, scrolling
//! with it, the bytes that differ are marked on both sides, F7 / Shift+F7 go through the
//! differences, and a panel below lists them.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bigtext::bindiff::{self, Stop, Summary};
use bigtext::file::{self, OpenMode, Source};
use bigtext::jobs::{self, CancelToken, Progress};

use super::i18n::{tr, trf};
use super::BigTextApp;

/// Most differences kept for the list and F7; the counts go on past them.
const CAP: usize = 1_000_000;

/// What the comparison's worker found so far.
#[derive(Default)]
pub struct BinData {
    /// The other file, once open.
    pub other: Option<Arc<Source>>,
    pub ranges: Vec<Range<u64>>,
    /// The counts, when it is done.
    pub summary: Option<Summary>,
    pub done: bool,
    pub error: Option<String>,
    pub elapsed: Option<Duration>,
}

pub struct BinCompare {
    /// The document compared (A), and its version then.
    pub doc: u64,
    pub version: u64,
    /// The file it is compared with (B).
    pub other: PathBuf,
    pub data: Arc<Mutex<BinData>>,
    pub cancel: CancelToken,
    pub progress: Progress,
}

/// Whether the file at `path` looks binary by its first 64 KB (as an opened file's banner says).
pub fn looks_binary(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = Vec::with_capacity(64 * 1024);
    let Ok(f) = std::fs::File::open(path) else {
        return false;
    };
    if f.take(64 * 1024).read_to_end(&mut head).is_err() {
        return false;
    }
    let whole = head.len() < 64 * 1024;
    bigtext::encoding::detect(&head, whole).looks_binary
}

impl BigTextApp {
    /// File → Compare binary files…: with a document in the hex view, the file to compare it
    /// with; else the two-sided window, set to compare bytes.
    pub(crate) fn compare_bytes_dialog(&mut self) {
        if !self
            .docs
            .get(self.active)
            .is_some_and(|d| d.is_ready() && d.hex)
        {
            self.compare_texts.bytes = true;
            self.compare_texts.open = true;
            return;
        }
        if let Some(other) = super::native_dialog::file()
            .set_title(tr("Compare binary files…").trim_end_matches('…'))
            .pick_file()
        {
            self.start_bin_compare(other);
        }
    }

    /// Compares the active document byte by byte with `other`, in the hex view.
    pub(crate) fn start_bin_compare(&mut self, other: PathBuf) {
        if let Some(r) = self.bin_compare.take() {
            r.cancel.cancel();
        }
        // One comparison at a time: the panel and F7 belong to this one.
        if let Some(r) = self.diff.take() {
            r.cancel.cancel();
        }
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        d.show_hex();
        let a = d.buf.snapshot();
        let data = Arc::new(Mutex::new(BinData::default()));
        let cancel = CancelToken::new();
        let progress = Progress::default();
        self.bin_compare = Some(BinCompare {
            doc: d.id,
            version: d.version,
            other: other.clone(),
            data: data.clone(),
            cancel: cancel.clone(),
            progress: progress.clone(),
        });
        let waker = self.waker.clone();
        jobs::spawn("bin-compare", move || {
            let t = Instant::now();
            let b = match Source::open(&other, OpenMode::Auto) {
                Ok(b) => Arc::new(b),
                Err(e) => {
                    let mut g = data.lock().unwrap();
                    g.error = Some(super::friendly_io(&e, &other));
                    g.done = true;
                    drop(g);
                    waker();
                    return;
                }
            };
            data.lock().unwrap().other = Some(b.clone());
            waker();
            let mut batch = Vec::new();
            let mut kept = 0usize;
            let mut last_wake = Instant::now();
            let r = bindiff::compare(&a, &*b, &cancel, Some(&progress), |r| {
                if kept >= CAP {
                    return false;
                }
                kept += 1;
                batch.push(r);
                if last_wake.elapsed() > Duration::from_millis(50) {
                    data.lock().unwrap().ranges.append(&mut batch);
                    last_wake = Instant::now();
                    waker();
                }
                true
            });
            let mut g = data.lock().unwrap();
            g.ranges.append(&mut batch);
            match r {
                Ok(s) => g.summary = Some(s),
                Err(Stop::ReadFailed) => {
                    g.error = Some(tr("Reading one of the files failed.").into())
                }
                Err(Stop::Cancelled) => {}
            }
            g.done = true;
            g.elapsed = Some(t.elapsed());
            drop(g);
            waker();
        });
    }

    /// Starts a byte comparison waiting for its document to be ready.
    pub(super) fn run_pending_bin(&mut self) {
        let Some((id, other)) = self.bin_pending.clone() else {
            return;
        };
        let Some(i) = self.docs.iter().position(|d| d.id == id) else {
            self.bin_pending = None;
            return;
        };
        if self.docs[i].is_ready() {
            self.bin_pending = None;
            self.active = i;
            self.start_bin_compare(other);
        }
    }

    /// F7 / Shift+F7 in a byte comparison; false when there is none.
    pub(crate) fn step_bin(&mut self, forward: bool) -> bool {
        let Some(r) = &self.bin_compare else {
            return false;
        };
        let (doc, data) = (r.doc, r.data.clone());
        let g = data.lock().unwrap();
        let n = g.ranges.len();
        let Some(i) = self.docs.iter().position(|d| d.id == doc) else {
            return false;
        };
        self.active = i;
        if n == 0 {
            return true;
        }
        let caret = self.docs[i].view.caret;
        let k = if forward {
            g.ranges.iter().position(|r| r.start > caret).unwrap_or(0)
        } else {
            g.ranges
                .iter()
                .rposition(|r| r.start < caret)
                .unwrap_or(n - 1)
        };
        let at = g.ranges[k].clone();
        let more = g.summary.as_ref().is_some_and(|s| s.ranges > n as u64);
        drop(g);
        self.goto_bin_range(at);
        let mut msg = trf(
            "Difference {i} of {n}",
            &[("i", &(k + 1).to_string()), ("n", &n.to_string())],
        );
        if more {
            msg.push_str(tr(" (capped, more exist)"));
        }
        self.notify(msg, None);
        true
    }

    /// Puts the caret on the first byte of `r` in the compared document.
    fn goto_bin_range(&mut self, r: Range<u64>) {
        let Some(doc) = self.bin_compare.as_ref().map(|b| b.doc) else {
            return;
        };
        let Some(d) = self.docs.iter_mut().find(|d| d.id == doc) else {
            return;
        };
        let len = d.buf.len();
        d.hex = true;
        if r.start < len {
            d.view.caret = r.start;
            d.view.anchor = r.start;
            d.view.center_caret = true;
        } else {
            // Only the other file has these bytes: show them, with the caret on the last byte.
            d.view.caret = len.saturating_sub(1);
            d.view.anchor = d.view.caret;
            d.view.hex_top = (r.start / 16).saturating_sub(4);
        }
    }

    /// Ends the comparison of a document that closes (or of any, with `None`).
    pub(crate) fn end_bin_compare(&mut self, doc: Option<u64>) {
        if self
            .bin_compare
            .as_ref()
            .is_some_and(|r| doc.is_none_or(|d| d == r.doc))
        {
            if let Some(r) = self.bin_compare.take() {
                r.cancel.cancel();
            }
        }
    }

    pub(super) fn bin_compare_panel(&mut self, ui: &mut egui::Ui) {
        let Some(r) = &self.bin_compare else { return };
        let font = egui::FontId::monospace(self.settings.font_size.min(13.0));
        let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font)) + 2.0;
        let data = r.data.clone();
        let (n, done, err, elapsed, summary, other) = {
            let g = data.lock().unwrap();
            (
                g.ranges.len(),
                g.done,
                g.error.clone(),
                g.elapsed,
                g.summary.clone(),
                g.other.clone(),
            )
        };
        let a_doc = self.docs.iter().find(|d| d.id == r.doc);
        let outdated = a_doc.is_some_and(|d| d.version != r.version);
        let (mut close, mut rerun, mut step, mut jump) = (false, false, None, None);
        let secs = format!("{:.2}", elapsed.unwrap_or_default().as_secs_f64());
        ui.horizontal(|ui| {
            ui.strong(trf(
                "Bytes compared with {file}",
                &[("file", &file::display_path(&r.other))],
            ));
            if let Some(e) = &err {
                ui.colored_label(ui.visuals().error_fg_color, e);
            } else if !done {
                let f = r.progress.fraction();
                ui.add(egui::ProgressBar::new(f).desired_width(160.0).text(format!(
                    "{} {:.0}%",
                    tr("comparing"),
                    f * 100.0
                )));
                ui.ctx().request_repaint_after(Duration::from_millis(50));
                if ui.small_button(tr("Cancel")).clicked() {
                    r.cancel.cancel();
                }
            } else if let Some(s) = &summary {
                if s.same() {
                    ui.label(trf("files are identical ({secs}s)", &[("secs", &secs)]));
                } else {
                    let mut t = trf(
                        "{n} difference(s), {size} in all ({secs}s)",
                        &[
                            ("n", &s.ranges.to_string()),
                            ("size", &jobs::human_bytes(s.differing)),
                            ("secs", &secs),
                        ],
                    );
                    if s.ranges > n as u64 {
                        t.push_str(tr(" (capped, more exist)"));
                    }
                    ui.label(t);
                }
                if s.len_a != s.len_b {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        trf(
                            "The sizes differ: A {a} bytes, B {b} bytes",
                            &[("a", &s.len_a.to_string()), ("b", &s.len_b.to_string())],
                        ),
                    );
                }
            }
            if outdated && done {
                ui.colored_label(ui.visuals().warn_fg_color, tr("(outdated, run again)"));
                if ui.small_button(tr("Run again")).clicked() {
                    rerun = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").clicked() {
                    close = true;
                }
                if ui
                    .small_button("◀")
                    .on_hover_text(tr("Previous difference (Shift+F7)"))
                    .clicked()
                {
                    step = Some(false);
                }
                if ui
                    .small_button("▶")
                    .on_hover_text(tr("Next difference (F7)"))
                    .clicked()
                {
                    step = Some(true);
                }
            });
        });
        let a_buf = a_doc.map(|d| &d.buf);
        let digits = if summary
            .as_ref()
            .is_some_and(|s| s.len_a.max(s.len_b) > 0xFF_FFFF_FFFF)
        {
            16
        } else {
            10
        };
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, n, |ui, rows| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                let g = data.lock().unwrap();
                for i in rows {
                    let Some(rg) = g.ranges.get(i).cloned() else {
                        break;
                    };
                    let shown = rg.start..rg.end.min(rg.start + 8);
                    // A side's first bytes of the difference; "—" where that file has ended.
                    let a_hex = match a_buf.map(|b| (b.len(), b)) {
                        Some((len, _)) if shown.start >= len => "—".into(),
                        Some((_, b)) => b
                            .read(shown.clone())
                            .map(|x| preview(&x, rg.end - rg.start))
                            .unwrap_or_else(|| "…".into()),
                        None => String::new(),
                    };
                    let b_hex = match &other {
                        Some(s) if shown.start >= s.len() => "—".into(),
                        Some(s) => s
                            .get(shown.start..shown.end.min(s.len()), false)
                            .map(|x| preview(&x, rg.end - rg.start))
                            .unwrap_or_else(|| "…".into()),
                        None => String::new(),
                    };
                    let label = format!(
                        "{:0w$X}  {:>10}   A: {a_hex:<26} B: {b_hex}",
                        rg.start,
                        jobs::human_bytes(rg.end - rg.start),
                        w = digits
                    );
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(label).font(font.clone()))
                                .frame(false),
                        )
                        .on_hover_text(tr("Go to these bytes"))
                        .clicked()
                    {
                        jump = Some(rg);
                    }
                }
            });
        if close {
            self.end_bin_compare(None);
        } else if rerun {
            let (doc, other) = (r.doc, r.other.clone());
            if let Some(i) = self.docs.iter().position(|d| d.id == doc) {
                self.active = i;
                self.start_bin_compare(other);
            }
        } else if let Some(f) = step {
            self.step_bin(f);
        } else if let Some(rg) = jump {
            if let Some(i) = self.docs.iter().position(|d| Some(d.id) == self.bin_doc()) {
                self.active = i;
            }
            self.goto_bin_range(rg);
        }
    }

    fn bin_doc(&self) -> Option<u64> {
        self.bin_compare.as_ref().map(|r| r.doc)
    }
}

/// The first bytes of a difference `len` long as hex, with "…" when it has more.
fn preview(shown: &[u8], len: u64) -> String {
    let mut s = bindiff::hex_preview(shown, 8);
    if len > shown.len() as u64 && !s.ends_with('…') {
        s.push_str(" …");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_says_when_a_difference_is_longer_than_shown() {
        assert_eq!(preview(b"\x01\x02", 2), "01 02");
        assert_eq!(preview(b"\x01\x02", 40), "01 02 …");
    }
}
