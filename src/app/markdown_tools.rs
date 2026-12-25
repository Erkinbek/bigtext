//! Markdown editing actions, formatting toolbar, HTML export, and preview interaction handling.

use std::path::PathBuf;

use egui::{Color32, RichText, Stroke, StrokeKind, Ui, Vec2};

use bigtext::file;
use bigtext::markdown;
use bigtext::text::rows;

use super::document::{Document, EditKind};
use super::i18n::{tr, trf};
use super::BigTextApp;
use crate::menus;
use crate::view::md_view::{MdAction, MdMode};

/// Formatting operations applied to the active Markdown document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdEdit {
    Bold,
    Italic,
    Strike,
    InlineCode,
    Heading(u8),
    BulletList,
    OrderedList,
    TaskList,
    Quote,
    CodeBlock,
    Link,
    Image,
    Table,
    FormatTable,
    HorizontalRule,
}

/// Applies `op` to `doc` with full undo/redo support.
pub fn apply_md_edit(doc: &mut Document, op: MdEdit) -> Result<(), &'static str> {
    if !doc.editable() {
        return Err("read-only");
    }
    let eol = match doc.line_ending {
        bigtext::encoding::LineEnding::CrLf => "\r\n",
        bigtext::encoding::LineEnding::Cr => "\r",
        _ => "\n",
    };
    match op {
        MdEdit::Bold => wrap_selection(doc, "**", "bold"),
        MdEdit::Italic => wrap_selection(doc, "*", "italic"),
        MdEdit::Strike => wrap_selection(doc, "~~", "strikethrough"),
        MdEdit::InlineCode => wrap_selection(doc, "`", "code"),
        MdEdit::Heading(level) => {
            let (ls, le) = current_line_range(doc)?;
            let raw = read_utf8(doc, ls..le)?;
            let replaced = markdown::toggle_heading_line(&raw, level);
            let bytes = doc.buf.codec.encode(&replaced);
            doc.edit(ls..le, &bytes, EditKind::Other);
            let end = ls + bytes.len() as u64;
            doc.set_caret(end, false);
            Ok(())
        }
        MdEdit::BulletList => toggle_selected_lines(doc, "- ", false),
        MdEdit::OrderedList => toggle_selected_lines(doc, "", true),
        MdEdit::TaskList => toggle_selected_lines(doc, "- [ ] ", false),
        MdEdit::Quote => toggle_selected_lines(doc, "> ", false),
        MdEdit::CodeBlock => {
            let (s, e) = doc.selection();
            let selected = if e > s && e - s <= 1024 * 1024 {
                read_utf8(doc, s..e)?
            } else {
                String::new()
            };
            let body = if selected.is_empty() {
                "code"
            } else {
                &selected
            };
            let snippet = format!("```{eol}{body}{eol}```");
            let bytes = doc.buf.codec.encode(&snippet);
            doc.edit(s..e, &bytes, EditKind::Other);
            if selected.is_empty() {
                let inner_start = s + 3 + eol.len() as u64;
                doc.select(inner_start, inner_start + body.len() as u64);
            } else {
                doc.set_caret(s + bytes.len() as u64, false);
            }
            Ok(())
        }
        MdEdit::Link => {
            let (s, e) = doc.selection();
            let selected = if e > s && e - s <= 4096 {
                read_utf8(doc, s..e)?
            } else {
                String::new()
            };
            let (snippet, sel_s, sel_e) = if selected.is_empty() {
                ("[link text](https://)".to_string(), 1usize, 10usize)
            } else if selected.starts_with("http://") || selected.starts_with("https://") {
                let sn = format!("[link text]({selected})");
                (sn, 1usize, 10usize)
            } else {
                let sn = format!("[{selected}](https://)");
                let url_s = selected.len() + 3;
                let url_e = url_s + 8;
                (sn, url_s, url_e)
            };
            let bytes = doc.buf.codec.encode(&snippet);
            doc.edit(s..e, &bytes, EditKind::Other);
            doc.select(s + sel_s as u64, s + sel_e as u64);
            Ok(())
        }
        MdEdit::Image => {
            let (s, e) = doc.selection();
            let selected = if e > s && e - s <= 4096 {
                read_utf8(doc, s..e)?
            } else {
                String::new()
            };
            let (snippet, sel_s, sel_e) = if selected.is_empty() {
                ("![alt text](image.png)".to_string(), 2usize, 10usize)
            } else {
                let sn = format!("![{selected}](image.png)");
                let path_s = selected.len() + 4;
                let path_e = path_s + 9;
                (sn, path_s, path_e)
            };
            let bytes = doc.buf.codec.encode(&snippet);
            doc.edit(s..e, &bytes, EditKind::Other);
            doc.select(s + sel_s as u64, s + sel_e as u64);
            Ok(())
        }
        MdEdit::Table => {
            let (s, e) = doc.selection();
            let snippet = format!(
                "| Column 1 | Column 2 | Column 3 |{eol}| --- | --- | --- |{eol}| Value 1 | Value 2 | Value 3 |{eol}"
            );
            let bytes = doc.buf.codec.encode(&snippet);
            doc.edit(s..e, &bytes, EditKind::Other);
            doc.select(s + 2, s + 10);
            Ok(())
        }
        MdEdit::FormatTable => format_table_at_caret(doc),
        MdEdit::HorizontalRule => {
            let (s, e) = doc.selection();
            let snippet = format!("{eol}---{eol}");
            let bytes = doc.buf.codec.encode(&snippet);
            doc.edit(s..e, &bytes, EditKind::Other);
            doc.set_caret(s + bytes.len() as u64, false);
            Ok(())
        }
    }
}

/// Writes a task's checkbox at `offset`, in the document's encoding. The preview may be a parse
/// behind the text, so nothing is written unless a checkbox is still there.
fn toggle_task(doc: &mut Document, offset: u64, checked: bool) {
    let unit = doc.buf.codec.unit() as u64;
    if !doc.editable() || offset < unit || offset + 2 * unit > doc.buf.len() {
        return;
    }
    let is_box = read_utf8(doc, offset - unit..offset + 2 * unit)
        .is_ok_and(|s| matches!(s.as_str(), "[ ]" | "[x]" | "[X]"));
    if is_box {
        let mark = doc.buf.codec.encode(if checked { "x" } else { " " });
        doc.edit(offset..offset + unit, &mark, EditKind::Other);
        // The box ticked in the preview is in sight already.
        if doc.md.mode == MdMode::Preview {
            doc.view.scroll_to_caret = false;
        }
    }
}

/// The preview has no caret, so a jump (a match, a line of the command line, a bookmark) scrolls
/// it to the block with the caret, once that part of the file is parsed.
fn follow_caret(doc: &mut Document) {
    if doc.md.mode != MdMode::Preview
        || !doc.is_ready()
        || doc.hex
        || doc.table
        || !doc.view.scroll_to_caret
    {
        return;
    }
    // The text view starts there too, and a large file is parsed around it.
    if let Ok(seg) = rows::seg_containing(&doc.buf, doc.view.caret) {
        doc.view.top = seg.start;
    }
    if doc.md.is_current(doc.version, doc.view.top) {
        doc.md.scroll_to(doc.view.caret);
        doc.view.scroll_to_caret = false;
    }
}

fn read_utf8(doc: &Document, range: std::ops::Range<u64>) -> Result<String, &'static str> {
    let b = doc.buf.read(range).ok_or("unavailable")?;
    Ok(doc.buf.codec.decode_lossy(&b))
}

fn current_line_range(doc: &Document) -> Result<(u64, u64), &'static str> {
    let seg = rows::seg_containing(&doc.buf, doc.view.caret).map_err(|_| "unavailable")?;
    let start = seg.start.max(doc.min_caret());
    Ok((start, seg.content_end.max(start)))
}

fn wrap_selection(doc: &mut Document, marker: &str, placeholder: &str) -> Result<(), &'static str> {
    let (s, e) = doc.selection();
    if e - s > 256 * 1024 {
        return Err("too large");
    }
    let selected = if e > s {
        read_utf8(doc, s..e)?
    } else {
        String::new()
    };
    let (replaced, inner_s, inner_e) = markdown::toggle_inline_wrap(&selected, marker, placeholder);
    let bytes = doc.buf.codec.encode(&replaced);
    doc.edit(s..e, &bytes, EditKind::Other);
    // Compute byte offsets for UTF-8 (or approximate for multi-byte codecs).
    let pre_len = doc.buf.codec.encode(&replaced[..inner_s]).len() as u64;
    let body_len = doc.buf.codec.encode(&replaced[inner_s..inner_e]).len() as u64;
    doc.select(s + pre_len, s + pre_len + body_len);
    Ok(())
}

fn toggle_selected_lines(
    doc: &mut Document,
    prefix: &str,
    ordered: bool,
) -> Result<(), &'static str> {
    let (s, e) = doc.selection();
    let first = rows::seg_containing(&doc.buf, s).map_err(|_| "unavailable")?;
    let end_off = if e > s { e.saturating_sub(1) } else { s };
    let last = rows::seg_containing(&doc.buf, end_off).map_err(|_| "unavailable")?;
    let range_s = first.start.max(doc.min_caret());
    let range_e = last.content_end.max(range_s);
    if range_e - range_s > 1024 * 1024 {
        return Err("too large");
    }
    let raw = read_utf8(doc, range_s..range_e)?;
    // Preserve CRLF if present.
    let has_crlf = raw.contains("\r\n");
    let normalized = if has_crlf {
        raw.replace("\r\n", "\n")
    } else {
        raw
    };
    let mut replaced = markdown::toggle_lines_prefix(&normalized, prefix, ordered);
    if has_crlf {
        replaced = replaced.replace('\n', "\r\n");
    }
    let bytes = doc.buf.codec.encode(&replaced);
    doc.edit(range_s..range_e, &bytes, EditKind::Other);
    doc.set_caret(range_s + bytes.len() as u64, false);
    Ok(())
}

fn format_table_at_caret(doc: &mut Document) -> Result<(), &'static str> {
    // Expand upward and downward from the caret across contiguous pipe-table lines.
    let cur = rows::seg_containing(&doc.buf, doc.view.caret).map_err(|_| "unavailable")?;
    let mut top = cur.start.max(doc.min_caret());
    let mut bottom = cur.content_end;
    let mut scanned = 0usize;

    let is_pipe_line = |buf: &bigtext::text::TextBuf, start: u64, end: u64| -> bool {
        if end <= start || end - start > 64 * 1024 {
            return false;
        }
        let Some(b) = buf.read(start..end) else {
            return false;
        };
        let s = buf.codec.decode_lossy(&b);
        let t = s.trim();
        !t.is_empty() && t.contains('|')
    };

    if !is_pipe_line(&doc.buf, top, bottom) {
        return Err("no table");
    }
    // Scan up.
    while top > doc.min_caret() && scanned < 500 {
        let prev_off = top.saturating_sub(1);
        let Ok(prev) = rows::seg_containing(&doc.buf, prev_off) else {
            break;
        };
        let p_start = prev.start.max(doc.min_caret());
        if !is_pipe_line(&doc.buf, p_start, prev.content_end) {
            break;
        }
        top = p_start;
        scanned += 1;
    }
    // Scan down.
    let len = doc.buf.len();
    let mut next_seg_end = cur.next;
    while next_seg_end < len && scanned < 1000 {
        let Ok(next) = rows::seg_containing(&doc.buf, next_seg_end) else {
            break;
        };
        if !is_pipe_line(&doc.buf, next.start, next.content_end) {
            break;
        }
        bottom = next.content_end;
        next_seg_end = next.next;
        if next.next <= next.start {
            break;
        }
        scanned += 1;
    }

    let raw = read_utf8(doc, top..bottom)?;
    let has_crlf = raw.contains("\r\n");
    let mut formatted = markdown::format_table(&raw).ok_or("no table")?;
    if has_crlf {
        formatted = formatted.replace('\n', "\r\n");
    }
    let bytes = doc.buf.codec.encode(&formatted);
    doc.edit(top..bottom, &bytes, EditKind::Other);
    doc.set_caret(top, false);
    Ok(())
}

impl BigTextApp {
    /// Whether the Markdown formatting and preview toolbar is shown above the editor.
    pub(crate) fn md_bar_visible(&self) -> bool {
        self.docs.get(self.active).is_some_and(|d| {
            d.is_ready()
                && !d.hex
                && !d.table
                && (d.is_markdown() || d.md.mode != MdMode::Off || self.settings.md_bar)
        })
    }

    /// Sets the active document's Markdown view mode (turning off hex/table views when entering
    /// preview or split mode).
    pub(crate) fn set_md_mode(&mut self, mode: MdMode) {
        if let Some(d) = self.docs.get_mut(self.active) {
            d.md.mode = mode;
            if mode != MdMode::Off {
                d.hex = false;
                d.table = false;
            }
            self.persist_state();
        }
        self.md_parse_tick();
    }

    /// Starts a non-blocking worker parse when the active Markdown view or toolbar needs an
    /// updated AST / heading outline. Never performs file I/O or parsing on the UI thread.
    pub(crate) fn md_parse_tick(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active) {
            follow_caret(d);
        }
        let need = self.docs.get(self.active).is_some_and(|d| {
            d.is_ready()
                && !d.hex
                && !d.table
                && (d.md.mode != MdMode::Off || d.is_markdown() || self.settings.md_bar)
                && d.md.needs_parse(d.version, d.view.top)
        });
        if !need {
            return;
        }
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let (doc_id, version, anchor) = (d.id, d.version, d.view.top);
        let cancel = d.md.start_parse(version, anchor);
        let snap = d.buf.snapshot();
        let (tx, waker) = (self.tx.clone(), self.waker.clone());
        bigtext::jobs::spawn("md-parse", move || {
            if let Some(parsed) = markdown::parse_window_cancel(&snap, anchor, &cancel) {
                if !cancel.is_cancelled() {
                    let _ = tx.send(super::Msg::MdParsed {
                        doc: doc_id,
                        version,
                        anchor,
                        parsed: std::sync::Arc::new(parsed),
                    });
                    waker();
                }
            }
        });
    }

    /// Installs a completed background Markdown parse onto its document.
    pub(crate) fn on_md_parsed(
        &mut self,
        doc: u64,
        version: u64,
        anchor: u64,
        parsed: std::sync::Arc<markdown::ParsedDoc>,
    ) {
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == doc) {
            d.md.apply_parsed(version, anchor, parsed);
        }
    }

    /// Toggles full-screen Markdown preview (`Ctrl+Shift+M`).
    pub(crate) fn toggle_md_preview(&mut self) {
        let next = match self.docs.get(self.active).map(|d| d.md.mode) {
            Some(MdMode::Preview) => MdMode::Off,
            Some(_) => MdMode::Preview,
            None => return,
        };
        self.set_md_mode(next);
    }

    /// Toggles side-by-side Markdown split preview (`Ctrl+Alt+M`).
    pub(crate) fn toggle_md_split(&mut self) {
        let next = match self.docs.get(self.active).map(|d| d.md.mode) {
            Some(MdMode::Split) => MdMode::Off,
            Some(_) => MdMode::Split,
            None => return,
        };
        self.set_md_mode(next);
    }

    /// Handles actions emitted by the Markdown preview widget.
    pub(crate) fn on_md_actions(&mut self, ctx: &egui::Context, actions: Vec<MdAction>) {
        for act in actions {
            match act {
                MdAction::ToggleTask { offset, checked } => {
                    if let Some(d) = self.docs.get_mut(self.active) {
                        toggle_task(d, offset, checked);
                    }
                }
                MdAction::JumpSource(offset) => {
                    if let Some(d) = self.docs.get_mut(self.active) {
                        d.goto_offset(offset);
                        d.md.scroll_to(offset);
                        if d.md.mode == MdMode::Preview {
                            d.md.mode = MdMode::Split;
                        }
                    }
                }
                MdAction::OpenUrl(url) => {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
                MdAction::OpenLocalFile(rel) => {
                    let target = self.resolve_md_link(&rel);
                    if let Some(path) = target {
                        if path.exists() && path.is_file() {
                            self.open_path(path);
                        } else {
                            self.notify(
                                trf(
                                    "Linked file not found: {file}",
                                    &[("file", &file::display_path(&path))],
                                ),
                                None,
                            );
                        }
                    }
                }
                MdAction::CopyCode(code) => {
                    ctx.copy_text(code);
                    self.notify(tr("Code block copied.").to_string(), None);
                }
            }
        }
    }

    fn resolve_md_link(&self, rel: &str) -> Option<PathBuf> {
        // Strip optional `#anchor` fragment from a file link like `README.md#usage`.
        let clean = rel.split('#').next().unwrap_or(rel).trim();
        if clean.is_empty() {
            return None;
        }
        let p = PathBuf::from(clean);
        if p.is_absolute() {
            return Some(p);
        }
        let base = self
            .docs
            .get(self.active)
            .and_then(|d| d.unpacked_from.as_ref().or(d.path.as_ref()))
            .and_then(|p| p.parent())?;
        Some(base.join(p))
    }

    /// Exports the active document as a standalone styled HTML5 file on a worker thread via a
    /// temporary file and atomic rename (never blocking the UI thread or loading whole huge files).
    pub(crate) fn export_markdown_html(&mut self) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        if !d.is_ready() {
            return;
        }
        let snap = d.buf.snapshot();
        let total = snap.len();
        let title = d.title.clone();
        let stem = d
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| d.title.clone());
        let mut dlg = super::native_dialog::file()
            .set_title(tr("Export Markdown as HTML"))
            .set_file_name(format!("{stem}.html"))
            .add_filter("HTML", &["html", "htm"]);
        if let Some(dir) = d
            .unpacked_from
            .as_ref()
            .or(d.path.as_ref())
            .and_then(|p| p.parent())
        {
            dlg = dlg.set_directory(file::display_path(dir));
        }
        let Some(path) = dlg.save_file() else { return };
        let shown = file::display_path(&path);
        self.spawn_task(tr("Exporting HTML").to_string(), move |progress, cancel| {
            progress.set_total(total);
            super::tasks::write_via_temp(&path, |w| {
                let done = markdown::write_html_streaming(&snap, &title, progress, cancel, w)?;
                Ok(done.then(|| trf("HTML saved to {file}.", &[("file", &shown)])))
            })
        });
    }

    /// Draws the Markdown toolbar under the tab bar: mode switcher (Source | Split | Preview),
    /// rich formatting buttons, Heading Outline dropdown, Sync scroll toggle, and Export HTML.
    pub(crate) fn md_bar(&mut self, ui: &mut Ui) {
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let mode = d.md.mode;
        let editable = d.editable() && mode != MdMode::Preview;
        let mut sync_scroll = d.md.sync_scroll;
        let headings = &d.md.parsed.headings;

        let mut new_mode: Option<MdMode> = None;
        let mut edit_op: Option<MdEdit> = None;
        let mut jump_heading: Option<u64> = None;
        let mut do_export_html = false;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.visuals_mut().button_frame = false;

            // Mode switcher: Source | Split | Preview.
            if pill(
                ui,
                tr("Source"),
                tr("Edit Markdown source"),
                mode == MdMode::Off,
            ) {
                new_mode = Some(MdMode::Off);
            }
            if pill(
                ui,
                tr("Split"),
                tr("Side-by-side Markdown editor and live preview (Ctrl+Alt+M)"),
                mode == MdMode::Split,
            ) {
                new_mode = Some(MdMode::Split);
            }
            if pill(
                ui,
                tr("Preview"),
                tr("Rendered Markdown preview (Ctrl+Shift+M)"),
                mode == MdMode::Preview,
            ) {
                new_mode = Some(MdMode::Preview);
            }

            bar_sep(ui);

            // Inline & block formatting tools.
            ui.add_enabled_ui(editable, |ui| {
                if fmt_btn(ui, RichText::new("B").strong(), tr("Bold")) {
                    edit_op = Some(MdEdit::Bold);
                }
                if fmt_btn(ui, RichText::new("I").italics(), tr("Italic")) {
                    edit_op = Some(MdEdit::Italic);
                }
                if fmt_btn(ui, RichText::new("S").strikethrough(), tr("Strikethrough")) {
                    edit_op = Some(MdEdit::Strike);
                }
                if fmt_btn(ui, RichText::new("`c`").monospace(), tr("Inline code")) {
                    edit_op = Some(MdEdit::InlineCode);
                }

                menus::button(ui, "H ▾", |ui| {
                    for lv in 1u8..=6 {
                        let label = format!("{}  H{lv}", "#".repeat(lv as usize));
                        if ui.button(label).clicked() {
                            edit_op = Some(MdEdit::Heading(lv));
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(tr("Heading"));

                bar_sep(ui);

                if fmt_btn(ui, RichText::new("•"), tr("Bullet list")) {
                    edit_op = Some(MdEdit::BulletList);
                }
                if fmt_btn(ui, RichText::new("1."), tr("Numbered list")) {
                    edit_op = Some(MdEdit::OrderedList);
                }
                if fmt_btn(ui, RichText::new("☑"), tr("Task list")) {
                    edit_op = Some(MdEdit::TaskList);
                }
                if fmt_btn(ui, RichText::new("”"), tr("Blockquote")) {
                    edit_op = Some(MdEdit::Quote);
                }
                if fmt_btn(ui, RichText::new("{}").monospace(), tr("Code block")) {
                    edit_op = Some(MdEdit::CodeBlock);
                }

                bar_sep(ui);

                if fmt_btn(ui, RichText::new(tr("Link")), tr("Insert link")) {
                    edit_op = Some(MdEdit::Link);
                }
                if fmt_btn(ui, RichText::new(tr("Image")), tr("Insert image")) {
                    edit_op = Some(MdEdit::Image);
                }
                menus::button(ui, format!("{} ▾", tr("Table")), |ui| {
                    if ui.button(tr("Insert table")).clicked() {
                        edit_op = Some(MdEdit::Table);
                        ui.close();
                    }
                    if ui.button(tr("Format table")).clicked() {
                        edit_op = Some(MdEdit::FormatTable);
                        ui.close();
                    }
                })
                .response
                .on_hover_text(tr("Markdown table"));
                if fmt_btn(ui, RichText::new("—"), tr("Horizontal rule")) {
                    edit_op = Some(MdEdit::HorizontalRule);
                }
            });

            bar_sep(ui);

            // Heading Outline (TOC) dropdown.
            let outline_label = if headings.is_empty() {
                format!("{} ▾", tr("Outline"))
            } else {
                format!("{} ({}) ▾", tr("Outline"), headings.len())
            };
            ui.add_enabled_ui(!headings.is_empty(), |ui| {
                menus::button(ui, outline_label, |ui| {
                    for h in headings {
                        let indent = "  ".repeat(h.level.saturating_sub(1) as usize);
                        let text = format!("{indent}{}", h.text);
                        let rt = if h.level <= 2 {
                            RichText::new(text).strong()
                        } else {
                            RichText::new(text)
                        };
                        if ui.button(rt).clicked() {
                            jump_heading = Some(h.offset);
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text(tr("Table of contents"));
            });

            if mode == MdMode::Split {
                bar_sep(ui);
                if pill(
                    ui,
                    tr("Sync"),
                    tr("Keep the preview scrolled with the editor"),
                    sync_scroll,
                ) {
                    sync_scroll = !sync_scroll;
                }
            }

            bar_sep(ui);

            if fmt_btn(
                ui,
                RichText::new(tr("HTML…")),
                tr("Export Markdown as HTML"),
            ) {
                do_export_html = true;
            }
        });

        if let Some(d) = self.docs.get_mut(self.active) {
            d.md.sync_scroll = sync_scroll;
        }
        if let Some(m) = new_mode {
            if m != mode {
                self.set_md_mode(m);
            }
        }
        if let Some(op) = edit_op {
            if let Some(d) = self.docs.get_mut(self.active) {
                if let Err("no table") = apply_md_edit(d, op) {
                    self.notify(
                        tr("Put the caret inside a Markdown table to format it.").to_string(),
                        None,
                    );
                }
            }
        }
        if let Some(off) = jump_heading {
            if let Some(d) = self.docs.get_mut(self.active) {
                d.goto_offset(off);
                d.md.scroll_to(off);
            }
        }
        if do_export_html {
            self.export_markdown_html();
        }
    }
}

fn bar_sep(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 22.0), egui::Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range().shrink(4.0),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}

fn pill(ui: &mut Ui, label: &str, tip: &str, active: bool) -> bool {
    let bg = if active {
        ui.visuals().selection.bg_fill
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    let btn = egui::Button::new(RichText::new(label).color(fg))
        .fill(bg)
        .stroke(if active {
            Stroke::new(
                1.0,
                ui.visuals().selection.stroke.color.linear_multiply(0.35),
            )
        } else {
            Stroke::NONE
        });
    let r = ui.add(btn).on_hover_text(tip);
    if !active && r.hovered() {
        ui.painter().rect_stroke(
            r.rect,
            egui::CornerRadius::same(3),
            ui.visuals().widgets.hovered.bg_stroke,
            StrokeKind::Inside,
        );
    }
    r.clicked()
}

fn fmt_btn(ui: &mut Ui, label: RichText, tip: &str) -> bool {
    let r = ui.add(egui::Button::new(label)).on_hover_text(tip);
    r.clicked()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bigtext::file::{OpenMode, Source};

    use super::*;

    fn md_doc(content: &str) -> (tempfile::TempDir, Document) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, content).unwrap();
        let src = Arc::new(Source::open(&path, OpenMode::Auto).unwrap());
        let det = bigtext::encoding::detect(&src.read(0..src.len()).unwrap(), true);
        let mut d = Document::loading(1, path);
        d.install(src, det, None, bigtext::jobs::noop_waker());
        (dir, d)
    }

    fn text(d: &Document) -> String {
        let b = d.buf.read(0..d.buf.len()).unwrap();
        d.buf.codec.decode_lossy(&b)
    }

    #[test]
    fn outline_scrolls_to_the_last_heading_in_a_short_window() {
        let content = (0..40)
            .map(|i| format!("# Section {i}\n"))
            .collect::<String>();
        let (_dir, mut doc) = md_doc(&content);
        doc.md.parsed = Arc::new(markdown::parse(&content));
        let mut app = crate::app::test_app();
        app.docs = vec![doc];
        let mut panel =
            menus::tests::TestPanel::new(egui::vec2(1500.0, 200.0), |ui| app.md_bar(ui));
        let open = panel.open(&format!("{} (40) ▾", tr("Outline")));
        let first = panel.label(&open, "Section 0").unwrap();
        assert!(panel.label(&open, "Section 39").is_none());
        let bottom = panel.scroll_down(first.center());
        assert!(panel.label(&bottom, "Section 0").is_none());
        let last = panel.label(&bottom, "Section 39").unwrap();
        panel.click(last.center());
        assert!(!panel.is_open());
        assert_eq!(
            app.docs[0].view.caret,
            content.find("# Section 39").unwrap() as u64
        );
    }

    #[test]
    fn heading_and_table_menus_scroll_and_apply_the_selected_edit() {
        for (button, first, last) in [
            ("H ▾".to_owned(), "#  H1", "######  H6"),
            (
                format!("{} ▾", tr("Table")),
                tr("Insert table"),
                tr("Format table"),
            ),
        ] {
            let (_dir, mut doc) = md_doc("| A | Column |\n|---|---:|\n| 1234 | 5 |\n");
            doc.md.mode = MdMode::Off;
            let mut app = crate::app::test_app();
            app.docs = vec![doc];
            let mut panel =
                menus::tests::TestPanel::new(egui::vec2(1500.0, 68.0), |ui| app.md_bar(ui));
            let open = panel.open(&button);
            let start = panel.label(&open, first).unwrap();
            assert!(panel.label(&open, last).is_none());
            let bottom = panel.scroll_down(start.center());
            let end = panel.label(&bottom, last).unwrap();
            panel.click(end.center());
            assert!(!panel.is_open());
            let expected = if button == "H ▾" {
                "###### "
            } else {
                "| A    | Column |"
            };
            assert!(text(&app.docs[0]).starts_with(expected));
        }
    }

    #[test]
    fn formatting_edits_and_undo() {
        let (_t, mut d) = md_doc("hello world\nsecond line");
        assert!(d.is_markdown());
        assert_eq!(d.md.mode, MdMode::Preview);

        // Bold wrap & unwrap.
        d.select(0, 5);
        apply_md_edit(&mut d, MdEdit::Bold).unwrap();
        assert_eq!(text(&d), "**hello** world\nsecond line");
        d.select(0, 9);
        apply_md_edit(&mut d, MdEdit::Bold).unwrap();
        assert_eq!(text(&d), "hello world\nsecond line");

        // Heading toggle.
        d.set_caret(3, false);
        apply_md_edit(&mut d, MdEdit::Heading(2)).unwrap();
        assert_eq!(text(&d), "## hello world\nsecond line");
        apply_md_edit(&mut d, MdEdit::Heading(2)).unwrap();
        assert_eq!(text(&d), "hello world\nsecond line");

        // Task list across two lines.
        d.select(0, text(&d).len() as u64);
        apply_md_edit(&mut d, MdEdit::TaskList).unwrap();
        assert_eq!(text(&d), "- [ ] hello world\n- [ ] second line");
        d.undo();
        assert_eq!(text(&d), "hello world\nsecond line");
    }

    #[test]
    fn a_jump_scrolls_the_preview_once_it_is_parsed() {
        let (_t, mut d) = md_doc("# One\n\ntext\n\n# Two\n\nneedle\n");
        let at = text(&d).find("needle").unwrap() as u64;
        d.select(at, at + 6);
        follow_caret(&mut d);
        assert_eq!(d.md.scroll_to_offset, None);
        assert_eq!(d.view.top, at);
        let version = d.version;
        d.md.start_parse(version, at);
        let parsed = Arc::new(markdown::parse_window(&d.buf, at));
        d.md.apply_parsed(version, at, parsed);
        follow_caret(&mut d);
        assert_eq!(d.md.scroll_to_offset, Some(at + 6));
        assert!(!d.view.scroll_to_caret);
    }

    #[test]
    fn a_task_is_ticked_in_the_documents_encoding() {
        use bigtext::encoding::{Codec, Encoding, NlByte};
        let text_in = "Список дел\n\n- [ ] первое\n- [x] второе\n";
        for (enc, bom) in [
            (Encoding::Utf8, vec![]),
            (Encoding::Windows1251, vec![]),
            (Encoding::Utf16Le, vec![0xFF, 0xFE]),
        ] {
            let codec = Codec::new(enc, NlByte::Lf, bom.len());
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("todo.md");
            let mut bytes: Vec<u8> = bom;
            bytes.extend(codec.encode(text_in));
            std::fs::write(&path, &bytes).unwrap();
            let src = Arc::new(Source::open(&path, OpenMode::Auto).unwrap());
            let mut det = bigtext::encoding::detect(&bytes, true);
            det.codec = codec;
            let mut d = Document::loading(1, path);
            d.install(src, det, None, bigtext::jobs::noop_waker());
            let parsed = markdown::parse_window(&d.buf, 0);
            let boxes: Vec<u64> = parsed
                .blocks
                .iter()
                .filter_map(|b| match &b.kind {
                    markdown::BlockKind::List { items, .. } => Some(items),
                    _ => None,
                })
                .flatten()
                .map(|i| i.task.as_ref().unwrap().check_offset)
                .collect();
            toggle_task(&mut d, boxes[0], true);
            toggle_task(&mut d, boxes[1], false);
            // No checkbox there: nothing is written.
            toggle_task(&mut d, boxes[0] + 2 * codec.unit() as u64, true);
            let want = "Список дел\n\n- [x] первое\n- [ ] второе\n";
            assert!(text(&d).ends_with(want), "{enc:?}: {}", text(&d));
        }
    }

    #[test]
    fn smart_enter_continues_and_exits_markdown_lists() {
        // A line break in the file tells which one Enter writes.
        let (_t, mut d) = md_doc("list\n- item 1");
        d.set_caret(13, false);
        d.newline();
        assert_eq!(text(&d), "list\n- item 1\n- ");
        // Hitting Enter again on the empty `- ` clears it.
        d.newline();
        assert_eq!(text(&d), "list\n- item 1\n");
    }

    #[test]
    fn format_table_edit_aligns_columns() {
        let (_t, mut d) = md_doc("intro\n\n| A | Column |\n|---|---:|\n| 1234 | 5 |\n\noutro");
        let off = text(&d).find("| A").unwrap() as u64;
        d.set_caret(off + 2, false);
        apply_md_edit(&mut d, MdEdit::FormatTable).unwrap();
        assert_eq!(
            text(&d),
            "intro\n\n| A    | Column |\n| ---- | -----: |\n| 1234 |      5 |\n\noutro"
        );
    }
}
