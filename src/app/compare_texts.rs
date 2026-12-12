//! File → Compare two texts… (issue #33): two sides, each a pasted or typed text or a file.
//! Compare opens side A as a tab with B beside it, in the comparison File → Compare with… makes
//! (F7 / Shift+F7, Save as .diff…). A pasted text goes into a temporary file, deleted on exit.
//!
//! Set to compare bytes (File → Compare binary files…, or by itself when a file opened on a
//! side looks binary), each side is a file, and they open in the hex view side by side
//! ([`super::bin_compare`]).

use std::path::PathBuf;

use bigtext::file;
use bigtext::jobs;

use super::i18n::{tr, trf};
use super::BigTextApp;

/// A text longer than this is not shown in its box any more: drawing it would slow the window.
const SHOWN_MAX: usize = 1 << 20;

/// One side: a file, or else the text typed or pasted.
#[derive(Default)]
pub struct Side {
    pub text: String,
    pub file: Option<PathBuf>,
}

impl Side {
    pub fn filled(&self) -> bool {
        self.file.is_some() || !self.text.is_empty()
    }

    /// Filled for this kind of comparison: comparing bytes takes files.
    fn ready(&self, bytes: bool) -> bool {
        if bytes {
            self.file.is_some()
        } else {
            self.filled()
        }
    }
}

#[derive(Default)]
pub struct CompareTexts {
    pub open: bool,
    pub sides: [Side; 2],
    /// Temporary copies of pasted texts to delete on exit: side B's, and side A's whose tab a
    /// later comparison closed (an open side A tab is temporary, deleted with the others).
    pub temps: Vec<PathBuf>,
    /// The tab of the last comparison's pasted side A, replaced by the next one if untouched.
    last_tab: Option<u64>,
    /// The ids of the two text boxes (the Paste buttons focus them; so does the self-test).
    pub ids: Option<[egui::Id; 2]>,
    /// Compare the bytes of two files, in the hex view, instead of their lines.
    pub bytes: bool,
}

impl BigTextApp {
    pub(super) fn compare_texts_window(&mut self, ctx: &egui::Context) {
        if !self.compare_texts.open {
            return;
        }
        let mut open = true;
        let mut start = false;
        let mut pick = None;
        let mut paste = None;
        let pasted = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        let bytes = self.compare_texts.bytes;
        let title = if bytes {
            tr("Compare binary files")
        } else {
            tr("Compare two texts")
        };
        egui::Window::new(title)
            .id(egui::Id::new("compare-texts-window"))
            .open(&mut open)
            .collapsible(false)
            .default_width(820.0)
            .show(ctx, |ui| {
                ui.label(if bytes {
                    tr("Open a file on each side. They open side by side in the hex view with the differing bytes marked, and F7 / Shift+F7 go through the differences.")
                } else {
                    tr("Paste or type a text on each side, or open a file. They open side by side, and F7 / Shift+F7 go through the differences.")
                });
                ui.checkbox(&mut self.compare_texts.bytes, tr("Compare the bytes (hex view)"))
                    .on_hover_text(tr("Byte by byte at the same offsets, for programs, images, archives and other binary files"));
                ui.add_space(4.0);
                let ids = [ui.make_persistent_id("compare-a"), ui.make_persistent_id("compare-b")];
                self.compare_texts.ids = Some(ids);
                ui.columns(2, |cols| {
                    for (i, ui) in cols.iter_mut().enumerate() {
                        let side = &mut self.compare_texts.sides[i];
                        ui.horizontal(|ui| {
                            ui.strong(["A", "B"][i]);
                            if ui.button(tr("Open…")).clicked() {
                                pick = Some(i);
                            }
                            if !bytes
                                && ui
                                    .button(tr("Paste"))
                                    .on_hover_text(tr("Put the text on the clipboard on this side"))
                                    .clicked()
                            {
                                paste = Some(i);
                            }
                            if side.filled() && ui.button(tr("Clear")).clicked() {
                                *side = Side::default();
                            }
                        });
                        if let Some(f) = &side.file {
                            ui.label(file::display_path(f));
                        } else if bytes {
                            ui.weak(tr("No file yet"));
                        } else if side.text.len() > SHOWN_MAX {
                            let lines = side.text.matches('\n').count() + 1;
                            ui.label(trf(
                                "{n} lines, {size}",
                                &[
                                    ("n", &lines.to_string()),
                                    ("size", &jobs::human_bytes(side.text.len() as u64)),
                                ],
                            ));
                        } else {
                            let edit = egui::ScrollArea::vertical()
                                .id_salt(("compare-scroll", i))
                                .max_height(320.0)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut side.text)
                                            .id(ids[i])
                                            .code_editor()
                                            .desired_rows(16)
                                            .desired_width(f32::INFINITY)
                                            .hint_text(tr("Paste or type the text here")),
                                    )
                                })
                                .inner;
                            // A paste that fills the second side starts the comparison.
                            start |= edit.changed() && pasted;
                        }
                    }
                });
                if let Some(i) = paste {
                    // The clipboard comes as a paste into the side's box in the next frame.
                    self.compare_texts.sides[i] = Side::default();
                    ui.memory_mut(|m| m.request_focus(ids[i]));
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                ui.add_space(4.0);
                let bytes = self.compare_texts.bytes;
                let both = self.compare_texts.sides.iter().all(|s| s.ready(bytes));
                let b = ui
                    .add_enabled(both, egui::Button::new(tr("Compare")))
                    .on_disabled_hover_text(if bytes {
                        tr("Open a file on each side first.")
                    } else {
                        tr("Fill in both sides first.")
                    });
                start |= b.clicked();
            });
        if let Some(i) = pick {
            if let Some(f) = super::native_dialog::file()
                .set_title(tr("Open…"))
                .pick_file()
            {
                // Lines of a binary file make no sense: its bytes are compared instead.
                self.compare_texts.bytes |= super::bin_compare::looks_binary(&f);
                self.compare_texts.sides[i].file = Some(f);
                start = true;
            }
        }
        self.compare_texts.open &= open;
        let bytes = self.compare_texts.bytes;
        if start && self.compare_texts.sides.iter().all(|s| s.ready(bytes)) {
            if bytes {
                self.start_compare_bytes();
            } else {
                self.start_compare_texts();
            }
        }
    }

    /// Opens side A's file in the hex view and compares its bytes with side B's, beside it.
    pub(crate) fn start_compare_bytes(&mut self) {
        let [Some(a), Some(b)] = self.compare_texts.sides.each_ref().map(|s| s.file.clone()) else {
            return;
        };
        self.open_path_raw(a);
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        self.bin_pending = Some((d.id, b));
        self.compare_texts.open = false;
    }

    /// Opens side A as a tab and compares it with side B, beside it.
    pub(crate) fn start_compare_texts(&mut self) {
        // Each side's file, and whether it is a temporary copy of a pasted text.
        let mut paths: [(PathBuf, bool); 2] = Default::default();
        for (i, name) in ["A.txt", "B.txt"].into_iter().enumerate() {
            let side = &self.compare_texts.sides[i];
            if let Some(f) = &side.file {
                paths[i] = (f.clone(), false);
                continue;
            }
            let p = bigtext::decompress::temp_file(name);
            let written = match p.parent() {
                Some(dir) => std::fs::create_dir_all(dir),
                None => Ok(()),
            }
            .and_then(|()| std::fs::write(&p, &side.text));
            if let Err(e) = written {
                self.error = Some(super::friendly_io(&e, &p));
                return;
            }
            paths[i] = (p, true);
        }
        let [(a, a_temp), (b, b_temp)] = paths;
        if b_temp {
            self.compare_texts.temps.push(b.clone());
        }
        // The last comparison's pasted side A makes room, unless it was edited. Its file goes
        // on exit, when nothing maps it any more.
        if let Some(id) = self.compare_texts.last_tab.take() {
            let old = self
                .docs
                .iter()
                .find(|d| d.id == id && d.temporary && !d.is_modified())
                .and_then(|d| d.path.clone());
            if let Some(path) = old {
                if self.diff.as_ref().is_some_and(|r| r.doc == id) {
                    self.diff = None;
                }
                self.close_tab(id, true);
                self.compare_texts.temps.push(path);
            }
        }
        self.open_path(a);
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if a_temp {
            d.temporary = true;
            self.compare_texts.last_tab = Some(d.id);
        }
        let id = d.id;
        self.side_by_side = true;
        self.diff_pending = Some((id, b));
        self.compare_texts.open = false;
    }

    /// On exit: ends the comparison, so that nothing maps its files any more, and deletes the
    /// temporary copies of side B. One open as a tab (Swap A↔B) is a temporary tab, deleted
    /// with the others.
    pub(super) fn remove_compare_temps(&mut self) {
        if let Some(r) = self.diff.take() {
            r.cancel.cancel();
        }
        for t in std::mem::take(&mut self.compare_texts.temps) {
            if !self
                .docs
                .iter()
                .any(|d| d.path.as_deref() == Some(t.as_path()))
            {
                bigtext::decompress::remove_temp(&t);
            }
        }
    }

    /// Whether `path` is a temporary copy of a pasted side B (opened as a tab by Swap A↔B, it
    /// is temporary too).
    pub(super) fn is_compare_temp(&self, path: &std::path::Path) -> bool {
        self.compare_texts.temps.iter().any(|t| t == path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparing_bytes_takes_a_file_on_each_side() {
        let text = Side {
            text: "x".into(),
            file: None,
        };
        assert!(text.ready(false) && !text.ready(true));
        let f = Side {
            text: String::new(),
            file: Some("a.bin".into()),
        };
        assert!(f.ready(true) && f.ready(false));
    }

    #[test]
    fn a_side_is_filled_by_a_file_or_a_text() {
        assert!(!Side::default().filled());
        assert!(Side {
            text: "x".into(),
            file: None
        }
        .filled());
        assert!(Side {
            text: String::new(),
            file: Some("a.log".into())
        }
        .filled());
    }
}
