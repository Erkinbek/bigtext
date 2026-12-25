//! Save / Save As, streaming replace-all and the finalize protocol that swaps files on disk.
//!
//! Protocol: (1) a worker streams a snapshot to a temp file and fsyncs it; (2) the UI drops its
//! `Arc<Source>` and cancels jobs holding snapshots; (3) a finalize worker waits until the old
//! source is gone, atomically replaces the target, and reopens it. If anything fails the
//! original is reopened unchanged and the user's edits are re-attached to it.

use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use bigtext::csv::Dialect;
use bigtext::encoding::{Encoding, LineEnding};
use bigtext::file::{self, Source};
use bigtext::index::LineIndex;
use bigtext::jobs::{self, human_bytes, CancelToken, Progress};
use bigtext::replace::{self, Collected, ReplaceStats, Template};
use bigtext::save::{self, SaveError, Transform};
use bigtext::search::Matcher;
use bigtext::text::{Batch, Rebased};

use super::ai_panel::State as AiState;
use super::document::{Banner, DocState, FileStamp};
use super::i18n::{tr, trf};
use super::{open_worker, same_path, BigTextApp, Confirm, ConfirmAction, Msg, Opened};

/// Replacements up to this count are applied as undoable piece-table edits.
pub const UNDO_THRESHOLD: usize = 50_000;
/// Deleted text a document keeps in memory after a save, so that undo can bring it back.
const UNDO_KEPT_MAX: u64 = 256 << 20;

pub struct SaveJob {
    pub cancel: CancelToken,
    pub progress: Progress,
    pub label: String,
}

/// A Replace preview being found: for one version of a document, with the search and the
/// replacement as they were when it started.
pub struct PreviewJob {
    seq: u64,
    doc: u64,
    version: u64,
    query: bigtext::search::Query,
    with: String,
    cancel: CancelToken,
}

#[derive(Clone)]
pub enum WriteSpec {
    Identity,
    /// Line breaks converted; `true`: lone CRs become line breaks too.
    Eol(LineEnding, bool),
    Replace {
        matcher: Arc<Matcher>,
        template: Template,
        range: std::ops::Range<u64>,
    },
    DeleteColumns {
        dialect: Dialect,
        cols: Vec<usize>,
    },
    /// Saved in another encoding; with `eol`, line breaks converted as in `Eol`.
    Transcode {
        enc: Encoding,
        bom: bool,
        eol: Option<(LineEnding, bool)>,
    },
    Csv {
        dialect: Dialect,
        rewrite: bigtext::csv::Rewrite,
    },
    /// Delete the lines a filter shows (or, with `keep`, all the others).
    Lines {
        sel: Arc<super::lines_edit::LineSel>,
        keep: bool,
    },
    /// A text operation over a range too large to change in memory.
    TextOp {
        op: bigtext::textops::Op,
        range: std::ops::Range<u64>,
    },
    /// A column filled from a line to the end of the file.
    ColumnEdit {
        from: u64,
        cells: (u32, u32),
        gen: bigtext::column_edit::ColumnGen,
    },
    /// The lines sorted on disk.
    Sort {
        spec: bigtext::extsort::SortSpec,
        eol: Vec<u8>,
    },
}

/// What a write to disk does, for its progress label and the message when it is done.
#[derive(Clone, PartialEq)]
pub enum WriteKind {
    Save,
    Replace,
    /// These columns (sorted) were deleted.
    DeleteColumns(Vec<usize>),
    /// Saved in another encoding.
    Transcode(Encoding),
    /// A CSV table was rewritten (sorted, columns moved).
    Csv(bigtext::csv::Rewrite),
    /// Lines were deleted.
    Lines,
    TextOp(bigtext::textops::Op),
    ColumnEdit,
    Sort,
}

/// The precise write the user requested. Dialogs carry it through unchanged.
#[derive(Clone)]
pub struct WriteRequest {
    pub doc: u64,
    pub target: PathBuf,
    version: u64,
    spec: WriteSpec,
    backup: bool,
    close: bool,
    expected: Option<TargetStamp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TargetStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
    id: Option<(u64, u64)>,
}

fn target_stamp(path: &std::path::Path) -> Result<Option<TargetStamp>, String> {
    match std::fs::metadata(path) {
        Ok(meta) => Ok(Some(TargetStamp {
            len: meta.len(),
            modified: meta.modified().ok(),
            id: file::file_id(path),
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(super::friendly_io(&e, path)),
    }
}

pub struct TempWritten {
    expected: Option<TargetStamp>,
    close: bool,
    pub doc: u64,
    pub temp: PathBuf,
    pub target: PathBuf,
    pub backup: bool,
    pub prefix: Option<Vec<u64>>,
    pub stats: ReplaceStats,
    pub kind: WriteKind,
    pub elapsed: Duration,
    /// The undo history for the file as saved; `None` when it does not outlive this write.
    pub history: Option<Rebased>,
}

pub struct Finalized {
    close: bool,
    pub doc: u64,
    pub prefix: Option<Vec<u64>>,
    pub result: Result<Opened, (String, Result<Opened, String>)>,
    pub stats: ReplaceStats,
    pub kind: WriteKind,
    pub elapsed: Duration,
    /// The document's file as it was opened, which a failed save puts the edits back on.
    pub opened: FileStamp,
    pub history: Option<Rebased>,
}

/// What a save writes: the text as it is, with other line breaks, or in another encoding.
fn save_spec(d: &super::document::Document, encoding: Option<(Encoding, bool)>) -> WriteSpec {
    match (encoding, d.eol_on_save) {
        (Some((enc, bom)), eol) => WriteSpec::Transcode {
            enc,
            bom,
            eol: eol.map(|le| (le, d.eol_lone_cr)),
        },
        (None, Some(le)) => WriteSpec::Eol(le, d.eol_lone_cr),
        (None, None) => WriteSpec::Identity,
    }
}

impl BigTextApp {
    pub(crate) fn save(&mut self, save_as: bool) {
        self.request_save(save_as, None, false);
    }

    pub(super) fn save_and_close(&mut self) {
        self.request_save(false, None, true);
    }

    /// Save, or Save As when `save_as`; with `encoding` (and whether to write a byte order
    /// mark) the document is re-encoded, always through the Save As dialog.
    pub(crate) fn save_with(&mut self, save_as: bool, encoding: Option<(Encoding, bool)>) {
        self.request_save(save_as, encoding, false);
    }

    fn request_save(&mut self, save_as: bool, encoding: Option<(Encoding, bool)>, close: bool) {
        let Some(d) = self.docs.get(self.active) else {
            return;
        };
        if !d.is_ready() || d.save_job.is_some() {
            return;
        }
        let save_as = save_as || encoding.is_some();
        let target = match (&d.path, save_as) {
            // An unpacked copy lives in the temp folder: Save means Save As.
            (Some(p), false) if !d.temporary => p.clone(),
            _ => {
                let name = d
                    .unpacked_from
                    .as_deref()
                    .map(bigtext::decompress::inner_name)
                    .unwrap_or_else(|| d.title.clone());
                let mut dlg = crate::app::native_dialog::file()
                    .set_title(super::i18n::tr("Save As"))
                    .set_file_name(name);
                if let Some(dir) = d
                    .unpacked_from
                    .as_ref()
                    .or(d.path.as_ref())
                    .and_then(|p| p.parent())
                {
                    dlg = dlg.set_directory(file::display_path(dir));
                }
                match dlg.save_file() {
                    Some(p) => p,
                    None => return,
                }
            }
        };
        self.prepare_write(
            d.id,
            target,
            save_spec(d, encoding),
            self.settings.backup_on_save,
            close,
        );
    }

    pub(crate) fn start_write(&mut self, id: u64, target: PathBuf, spec: WriteSpec, backup: bool) {
        self.prepare_write(id, target, spec, backup, false);
    }

    fn prepare_write(
        &mut self,
        id: u64,
        target: PathBuf,
        spec: WriteSpec,
        backup: bool,
        close: bool,
    ) {
        let Some(d) = self.docs.iter().find(|d| d.id == id) else {
            return;
        };
        let expected = match target_stamp(&target) {
            Ok(stamp) => stamp,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        // A save dialog may return an alias of the canonical path recorded
        // on open (for example /var and /private/var on macOS).
        let target = match d.path.as_ref() {
            Some(path)
                if expected.is_some()
                    && !same_path(path, &target)
                    && std::fs::canonicalize(&target).is_ok_and(|p| same_path(&p, path)) =>
            {
                path.clone()
            }
            _ => target,
        };
        let same = d.path.as_deref().is_some_and(|p| same_path(p, &target));
        let src = &d.buf.source;
        let changed = same
            && expected.is_some_and(|m| {
                m.len != src.len() || src.modified().is_some_and(|t| m.modified != Some(t))
            });
        let request = WriteRequest {
            doc: id,
            version: d.version,
            target,
            spec,
            backup,
            close,
            expected,
        };
        if changed {
            self.confirm = Some(super::Confirm {
                title: tr("File changed on disk").into(),
                message: trf("{file} changed on disk after it was opened (another program wrote to it). Saving replaces it with the text shown here, and what the other program wrote is lost.", &[("file", &d.title)]),
                action: super::ConfirmAction::SaveOverChanged(Box::new(request)),
                checkbox: None,
            });
            return;
        }
        self.begin_write(request, true);
    }

    pub(super) fn begin_write(&mut self, request: WriteRequest, check: bool) {
        let WriteRequest {
            doc: id,
            version,
            target,
            spec,
            backup,
            close,
            expected,
        } = request;
        // A comparison holding the file (or its backup) open would hold up replacing it.
        let holds = self.diff.as_ref().is_some_and(|r| {
            let running = !r.data.lock().unwrap().done;
            (r.doc == id && (running || !matches!(r.other, super::extras::DiffOther::File(_))))
                || r.other.path().is_some_and(|p| same_path(p, &target))
        });
        if holds {
            if let Some(r) = self.diff.take() {
                r.cancel.cancel();
            }
        }
        let Some((busy, temporary)) = self.docs.iter().find(|d| d.id == id).map(|d| {
            let same = d.path.as_deref().is_some_and(|p| same_path(p, &target));
            (d.save_job.is_some(), d.temporary && same)
        }) else {
            return;
        };
        // One write at a time: a second one (Ctrl+S while a "replace on disk" question was
        // open) could end up on disk instead of the first.
        if busy {
            return;
        }
        // An unpacked copy, standard input or a remote file is a file in the temp folder that
        // goes with its tab: a result written there would be thrown away on close.
        if temporary {
            self.error = Some(tr("This is a temporary copy (unpacked, standard input or remote). Save it as a file first (File → Save As), then do this in that file.").into());
            return;
        }
        let Some(d) = self.docs.iter_mut().find(|d| d.id == id) else {
            return;
        };
        if !d.is_ready() || d.version != version {
            self.error = Some(tr("The file changed on disk.").into());
            return;
        }
        let same_file = d.path.as_deref().is_some_and(|p| same_path(p, &target));
        let prefix = match spec {
            WriteSpec::Identity if same_file => {
                Some(d.buf.index.prefix_checkpoints(d.buf.pristine_prefix()))
            }
            _ => None,
        };
        let kind = match &spec {
            WriteSpec::Replace { .. } => WriteKind::Replace,
            WriteSpec::DeleteColumns { cols, .. } => WriteKind::DeleteColumns(cols.clone()),
            WriteSpec::Transcode { enc, .. } => WriteKind::Transcode(*enc),
            WriteSpec::Csv { rewrite, .. } => WriteKind::Csv(rewrite.clone()),
            WriteSpec::Lines { .. } => WriteKind::Lines,
            WriteSpec::TextOp { op, .. } => WriteKind::TextOp(*op),
            WriteSpec::ColumnEdit { .. } => WriteKind::ColumnEdit,
            WriteSpec::Sort { .. } => WriteKind::Sort,
            WriteSpec::Identity | WriteSpec::Eol(..) => WriteKind::Save,
        };
        let cancel = CancelToken::new();
        let progress = Progress::new(d.buf.len());
        let label = match kind {
            WriteKind::Save | WriteKind::Transcode(_) => "Saving",
            WriteKind::Replace => "Replacing",
            WriteKind::DeleteColumns(_) => "Deleting columns",
            WriteKind::Csv(_) => "Rewriting",
            WriteKind::Lines => "Deleting lines",
            WriteKind::TextOp(op) => op.name(),
            WriteKind::ColumnEdit => "Column editor",
            WriteKind::Sort => "Sorting",
        };
        d.save_job = Some(SaveJob {
            cancel: cancel.clone(),
            progress: progress.clone(),
            label: super::i18n::tr(label).into(),
        });
        // Other writes change the text on disk: the steps are not for that.
        let history = matches!(spec, WriteSpec::Identity)
            .then(|| d.history())
            .flatten();
        let snap = d.buf.snapshot();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        jobs::spawn("save", move || {
            let t = Instant::now();
            if check {
                // About the document's size (twice that when it becomes UTF-16).
                let need = match &spec {
                    WriteSpec::Transcode { enc, .. } if enc.unit() == 2 => {
                        snap.len().saturating_mul(2)
                    }
                    _ => snap.len(),
                };
                let dir = target
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_default();
                if let Some(free) = bigtext::sysinfo::free_space(&dir) {
                    if need > free {
                        let resume = super::Resume::Write(Box::new(WriteRequest {
                            doc: id,
                            version,
                            target,
                            spec,
                            backup,
                            close,
                            expected,
                        }));
                        let _ = tx.send(Msg::LowSpace(Box::new(super::LowSpace {
                            need,
                            free,
                            dir,
                            resume,
                        })));
                        waker();
                        return;
                    }
                }
            }
            let transform = match &spec {
                WriteSpec::Identity => Transform::Identity,
                WriteSpec::Eol(le, lone) => Transform::Eol(*le, *lone),
                WriteSpec::Replace {
                    matcher,
                    template,
                    range,
                } => Transform::Replace {
                    matcher,
                    template,
                    range: range.clone(),
                },
                WriteSpec::DeleteColumns { dialect, cols } => Transform::DeleteColumns {
                    dialect: *dialect,
                    cols,
                },
                WriteSpec::Transcode { enc, bom, eol } => Transform::Transcode {
                    enc: *enc,
                    bom: *bom,
                    eol: *eol,
                },
                WriteSpec::Csv { dialect, rewrite } => Transform::Csv {
                    dialect: *dialect,
                    rewrite,
                },
                WriteSpec::Lines { sel, keep } => Transform::Lines {
                    keep: &|l: &[u8]| sel.shows(l) == *keep,
                },
                WriteSpec::TextOp { op, range } => Transform::TextOp {
                    op: *op,
                    range: range.clone(),
                },
                WriteSpec::ColumnEdit { from, cells, gen } => Transform::ColumnEdit {
                    from: *from,
                    cells: *cells,
                    gen,
                },
                WriteSpec::Sort { spec, eol } => Transform::Sort { spec: *spec, eol },
            };
            let r = save::write_temp(&snap, &target, transform, &cancel, &progress);
            let history = history
                .filter(|_| r.is_ok())
                .map(|h| snap.rebase_history(&h, UNDO_KEPT_MAX, &cancel));
            drop(snap);
            let msg = match r {
                Ok((temp, stats)) => Msg::TempWritten(Box::new(TempWritten {
                    doc: id,
                    temp,
                    expected,
                    close,
                    target,
                    backup,
                    prefix,
                    stats,
                    kind,
                    elapsed: t.elapsed(),
                    history,
                })),
                Err(SaveError::Cancelled) => Msg::JobFailed { doc: id, msg: None },
                Err(SaveError::Io(e)) => Msg::JobFailed {
                    doc: id,
                    msg: Some(e),
                },
            };
            let _ = tx.send(msg);
            waker();
        });
    }

    pub(super) fn on_temp_written(&mut self, tw: TempWritten) {
        let waker = self.waker.clone();
        let tx = self.tx.clone();
        let Some(d) = self.docs.iter_mut().find(|d| d.id == tw.doc) else {
            let _ = std::fs::remove_file(&tw.temp);
            return;
        };
        // Keep the live buffer and undo history when a writer raced the streaming pass.
        if target_stamp(&tw.target) != Ok(tw.expected) {
            let _ = std::fs::remove_file(&tw.temp);
            self.on_job_failed(tw.doc, Some(tr("The file changed on disk.").into()));
            return;
        }
        // Release everything that maps the old file, keeping the edits for a failure rollback.
        d.cancel_jobs();
        d.watch_cancel.cancel();
        let opened = FileStamp::of(&d.buf.source);
        let weak: Weak<Source> = Arc::downgrade(&d.buf.source);
        d.buf = d
            .buf
            .with_source(Arc::new(Source::empty()), LineIndex::new(0));
        d.state = DocState::Finalizing(match tw.kind {
            WriteKind::Save | WriteKind::Transcode(_) => tr("Saving…").into(),
            WriteKind::Replace => tr("Replacing on disk…").into(),
            WriteKind::DeleteColumns(_) => tr("Deleting columns on disk…").into(),
            WriteKind::Csv(_) => tr("Rewriting on disk…").into(),
            WriteKind::Lines => tr("Deleting lines on disk…").into(),
            WriteKind::TextOp(op) => trf("{op} on disk…", &[("op", tr(op.name()))]),
            WriteKind::ColumnEdit => tr("Filling the column on disk…").into(),
            WriteKind::Sort => tr("Sorting on disk…").into(),
        });
        let original = d.path.clone();
        jobs::spawn("finalize", move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while weak.strong_count() > 0 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            // Waiting for snapshots to release can take seconds. Check once more
            // immediately before the atomic replacement.
            let commit = if target_stamp(&tw.target) == Ok(tw.expected) {
                save::finalize(&tw.temp, &tw.target, tw.backup)
            } else {
                let _ = std::fs::remove_file(&tw.temp);
                Err(tr("The file changed on disk.").to_owned())
            };
            let result = match commit {
                Ok(()) => open_worker(
                    &tw.target,
                    match tw.kind {
                        WriteKind::Transcode(enc) => Some(enc),
                        _ => None,
                    },
                    bigtext::file::OpenMode::Auto,
                )
                .map_err(|e| {
                    (
                        trf("Saved, but reopening failed: {e}", &[("e", &e)]),
                        Err(e),
                    )
                }),
                Err(e) => {
                    let reopened = match &original {
                        Some(p) => open_worker(p, None, bigtext::file::OpenMode::Auto),
                        None => Err("no original file".into()),
                    };
                    Err((e, reopened))
                }
            };
            let _ = tx.send(Msg::Finalized(Box::new(Finalized {
                doc: tw.doc,
                close: tw.close,
                prefix: tw.prefix,
                result,
                stats: tw.stats,
                kind: tw.kind,
                elapsed: tw.elapsed,
                opened,
                history: tw.history,
            })));
            waker();
        });
    }

    pub(super) fn on_finalized(&mut self, f: Finalized) {
        let waker = self.waker.clone();
        let mut close = None;
        let mut error = None;
        let mut notice = None;
        let mut saved = false;
        let Some(d) = self.docs.iter_mut().find(|d| d.id == f.doc) else {
            return;
        };
        d.save_job = None;
        if f.kind == WriteKind::Replace && f.result.is_ok() && f.stats.count > 0 {
            self.ai.finish_replace(f.doc, AiState::Applied);
        }
        match f.result {
            Ok(o) => {
                let target = o.path.clone();
                let same = d.path.as_deref().is_some_and(|p| same_path(p, &target));
                // Saved as a real file: the unpacked copy is not needed any more.
                if !same && d.temporary {
                    d.temporary = false;
                    d.unpacked_from = None;
                    d.remote_addr = None;
                    d.remote_ssh = None;
                    if let Some(temp) = d.path.clone() {
                        jobs::spawn("remove-unpacked", move || {
                            bigtext::decompress::remove_temp(&temp)
                        });
                    }
                }
                d.title = target
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                d.path = Some(target);
                let codec = d.buf.codec;
                let mut det = o.detected;
                // Keep the user's encoding choice rather than re-sniffing it.
                if !matches!(f.kind, WriteKind::Transcode(_)) {
                    det.codec.enc = codec.enc;
                }
                let prefix = if same { f.prefix } else { None };
                let undo_limited = f.history.as_ref().is_some_and(|h| h.limited);
                match f.history {
                    Some(h) => d.install_saved(o.source, det, prefix, h, waker.clone()),
                    None => d.install(o.source, det, prefix, waker.clone()),
                }
                saved = true;
                d.eol_on_save = None;
                d.eol_lone_cr = false;
                let secs = f.elapsed.as_secs_f64();
                // A save that took a moment needs no time; a long one (a huge file) shows it.
                let quick = secs < 1.0;
                // Characters the target encoding could not hold: the only result that warns.
                let lossy = matches!(f.kind, WriteKind::Transcode(_)) && f.stats.count > 0;
                let text = match &f.kind {
                    WriteKind::Replace => trf("Replaced {n} matches; wrote {size} in {secs}s.", &[("n", &f.stats.count.to_string()), ("size", &human_bytes(f.stats.bytes_out)), ("secs", &format!("{secs:.2}"))]),
                    WriteKind::DeleteColumns(cols) => {
                        d.table_state.columns_deleted(cols);
                        trf("Deleted {cols} from all {n} lines; wrote {size} in {secs}s.", &[("cols", &super::columns::count_label(cols.len())), ("n", &f.stats.count.to_string()), ("size", &human_bytes(f.stats.bytes_out)), ("secs", &format!("{secs:.2}"))])
                    }
                    WriteKind::Sort => trf("Sorted into {n} lines; wrote {size} in {secs}s.", &[("n", &f.stats.count.to_string()), ("size", &human_bytes(d.buf.len())), ("secs", &format!("{secs:.2}"))]),
                    WriteKind::ColumnEdit => trf("Filled the column on {n} lines in {secs}s.", &[("n", &f.stats.count.to_string()), ("secs", &format!("{secs:.2}"))]),
                    WriteKind::TextOp(op) => trf("{op}: wrote {size} in {secs}s.", &[("op", tr(op.name())), ("size", &human_bytes(f.stats.bytes_out)), ("secs", &format!("{secs:.2}"))]),
                    WriteKind::Lines => trf("Kept {n} lines; wrote {size} in {secs}s.", &[("n", &f.stats.count.to_string()), ("size", &human_bytes(f.stats.bytes_out)), ("secs", &format!("{secs:.2}"))]),
                    WriteKind::Save if quick => trf("Saved {size}.", &[("size", &human_bytes(d.buf.len()))]),
                    WriteKind::Save => trf("Saved {size} in {secs}s.", &[("size", &human_bytes(d.buf.len())), ("secs", &format!("{secs:.2}"))]),
                    WriteKind::Csv(rw) => {
                        if matches!(rw, bigtext::csv::Rewrite::Derive { .. }) {
                            d.table_state.keep_layout();
                        }
                        if let bigtext::csv::Rewrite::Swap(a, b) = rw {
                            d.table_state.columns_swapped(*a, *b);
                        }
                        super::i18n::trf("Rewrote all {n} lines; wrote {size} in {secs}s.", &[("n", &f.stats.count.to_string()), ("size", &human_bytes(f.stats.bytes_out)), ("secs", &format!("{secs:.2}"))])
                    }
                    // A Unicode target counts the unreadable bytes, written as U+FFFD; another
                    // counts the characters it lacks, written as '?' (see Transform::Transcode).
                    WriteKind::Transcode(enc) if lossy && enc.is_unicode() => super::i18n::trf(
                        "Saved as {enc} ({size}). The file had {n} unreadable characters; they were written as “�”.",
                        &[("enc", enc.name()), ("size", &human_bytes(f.stats.bytes_out)), ("n", &f.stats.count.to_string())],
                    ),
                    WriteKind::Transcode(enc) if lossy => super::i18n::trf(
                        "Saved as {enc} ({size}). {n} characters do not exist in {enc} and were written as “?”.",
                        &[("enc", enc.name()), ("size", &human_bytes(f.stats.bytes_out)), ("n", &f.stats.count.to_string())],
                    ),
                    WriteKind::Transcode(enc) if quick => super::i18n::trf("Saved as {enc} ({size}).", &[("enc", enc.name()), ("size", &human_bytes(f.stats.bytes_out))]),
                    WriteKind::Transcode(enc) => super::i18n::trf("Saved as {enc} ({size}) in {secs}s.", &[("enc", enc.name()), ("size", &human_bytes(f.stats.bytes_out)), ("secs", &format!("{secs:.2}"))]),
                };
                // What went fine goes to the status bar and fades; a loss stays over the text.
                d.banner = None;
                if lossy {
                    self.announcement = Some(text.clone());
                    d.banner = Some(Banner::Info(text));
                } else if undo_limited {
                    notice = Some(format!(
                        "{text} {}",
                        tr("The oldest undo steps were dropped: they need too much memory.")
                    ));
                } else {
                    notice = Some(text);
                }
                if f.close {
                    close = Some(d.id);
                }
                super::watch(d, self.tx.clone(), waker);
            }
            Err((msg, reopened)) => {
                // Only on the file as it was: if another program wrote to it meanwhile, the
                // unedited text would be other bytes. The document then fails as when the file
                // cannot be reopened, and its last journal stays (see `journal_tick`).
                let reattached = reopened.and_then(|o| {
                    if d.rebind(o.source, f.opened, waker.clone()) {
                        Ok(())
                    } else {
                        Err(tr("The file changed on disk.").to_string())
                    }
                });
                match reattached {
                    Ok(()) => {}
                    // Text that is all typed (an untitled document) needs no file: it stays
                    // editable, so the user can save it somewhere else.
                    Err(_) if d.buf.pieces().all(|p| p.buf == bigtext::text::Buf::Add) => {
                        d.state = DocState::Ready;
                    }
                    Err(e) => d.state = DocState::Failed(format!("{msg}\n{e}")),
                }
                error = Some(msg);
                super::watch(d, self.tx.clone(), waker);
            }
        }
        if saved {
            self.journal_saved(f.doc);
        }
        if let Some(e) = error {
            self.error = Some(e);
        }
        if let Some(t) = notice {
            self.notify(t, None);
        }
        if let Some(id) = close {
            self.close_tab(id, true);
        }
    }

    pub(super) fn on_job_failed(&mut self, doc: u64, msg: Option<String>) {
        self.ai
            .finish_replace(doc, AiState::Failed(tr("Stopped.").into()));
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == doc) {
            d.save_job = None;
            if msg.is_none() {
                d.banner = Some(Banner::Info(
                    tr("Cancelled. The file on disk was not modified.").into(),
                ));
            }
        }
        if let Some(m) = msg {
            self.error = Some(m);
        }
    }

    // ------------------------------------------------------------------------------------------
    // Replace.

    fn replace_setup(&mut self) -> Option<(u64, Arc<Matcher>, Template, std::ops::Range<u64>)> {
        let d = self.docs.get(self.active)?;
        if !d.is_ready() {
            return None;
        }
        if d.read_only {
            self.search.status = tr("Document is read-only").into();
            return None;
        }
        let m = match self.search.matcher(d.buf.codec) {
            Ok(m) => m,
            Err(e) => {
                self.search.status = e;
                return None;
            }
        };
        let tpl = Template::new(&self.search.replace_with, self.search.query.regex);
        let range = if self.search.in_selection {
            if !d.has_selection() {
                self.search.status = tr("Select some text first.").into();
                return None;
            }
            let (s, e) = d.selection();
            s..e
        } else {
            0..d.buf.len()
        };
        Some((d.id, m, tpl, range))
    }

    pub(super) fn replace_current(&mut self) {
        let Some((_, m, tpl, _)) = self.replace_setup() else {
            return;
        };
        let d = &mut self.docs[self.active];
        let (s, e) = d.selection();
        let is_match =
            s != e && bigtext::search::matches_in_view(&d.buf, &m, s..e, 64).contains(&(s, e));
        if is_match && d.editable() {
            let snap = d.buf.snapshot();
            let bytes = match tpl.expand(&snap, &m, s, e) {
                Ok(bytes) => bytes,
                Err(e) => {
                    self.error = Some(e.to_string());
                    return;
                }
            };
            drop(snap);
            d.edit(s..e, &bytes, super::document::EditKind::Other);
        }
        self.find_next(true);
    }

    pub(crate) fn replace_all(&mut self) {
        let Some((id, m, tpl, range)) = self.replace_setup() else {
            return;
        };
        let d = &mut self.docs[self.active];
        if d.save_job.is_some() {
            return;
        }
        let cancel = CancelToken::new();
        let progress = Progress::new(range.end - range.start);
        d.save_job = Some(SaveJob {
            cancel: cancel.clone(),
            progress: progress.clone(),
            label: tr("Counting matches").into(),
        });
        let snap = d.buf.snapshot();
        let version = d.version;
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        jobs::spawn("replace-collect", move || {
            let msg = match replace::collect(
                &snap,
                &m,
                &tpl,
                range.clone(),
                UNDO_THRESHOLD,
                &cancel,
                Some(&progress),
            ) {
                Collected::Edits(edits) => {
                    let count = edits.len();
                    Msg::ReplaceBatch {
                        doc: id,
                        version,
                        batch: snap.build_batch(&edits),
                        count,
                    }
                }
                Collected::TooMany => Msg::ReplaceTooMany {
                    doc: id,
                    version,
                    matcher: m,
                    template: tpl,
                    range,
                },
                Collected::Failed(e) => Msg::JobFailed {
                    doc: id,
                    msg: Some(e.to_string()),
                },
                Collected::Cancelled => Msg::JobFailed { doc: id, msg: None },
            };
            let _ = tx.send(msg);
            waker();
        });
    }

    pub(super) fn on_replace_batch(&mut self, doc: u64, version: u64, batch: Batch, count: usize) {
        let Some(d) = self.docs.iter_mut().find(|d| d.id == doc) else {
            return;
        };
        d.save_job = None;
        if !d.editable() || d.version != version || d.buf.add_len() != batch.add_len() {
            self.search.status = tr("Document changed during replace; nothing replaced").into();
            return;
        }
        if count == 0 {
            self.search.status = tr("No matches").into();
            return;
        }
        let (s, _) = d.selection();
        let swap = d.buf.apply_batch(batch);
        d.record(swap, (s, s));
        self.ai.finish_replace(doc, AiState::Applied);
        self.search.status = trf(
            "Replaced {n} matches (undo with Ctrl+Z)",
            &[("n", &count.to_string())],
        );
    }

    pub(super) fn on_replace_too_many(
        &mut self,
        doc: u64,
        version: u64,
        matcher: Arc<Matcher>,
        template: Template,
        range: std::ops::Range<u64>,
    ) {
        let Some(d) = self.docs.iter_mut().find(|d| d.id == doc) else {
            return;
        };
        d.save_job = None;
        if d.version != version {
            return;
        }
        if d.path.is_none() {
            self.error = Some(trf("More than {n} matches. Save the document to a file first; large replacements are streamed to disk.", &[("n", &UNDO_THRESHOLD.to_string())]));
            return;
        }
        self.pending_replace = Some(super::PendingReplace {
            doc,
            version,
            matcher,
            template,
            range,
        });
        self.confirm = Some(Confirm {
            title: tr("Replace All on disk").into(),
            message: format!(
                "{}{}",
                trf(
                    "More than {n} matches. Replace All will stream the result to a new file and atomically replace “{file}”. Undo will not be available.",
                    &[("n", &UNDO_THRESHOLD.to_string()), ("file", &d.title)]
                ),
                if d.is_modified() { tr(" Your unsaved edits are included.") } else { "" }
            ),
            action: ConfirmAction::ReplaceOnDisk { doc },
            checkbox: Some((tr("Keep a backup (.bak)").into(), true)),
        });
    }

    pub(crate) fn replace_on_disk(&mut self, doc: u64, backup: bool) {
        let Some(super::PendingReplace {
            doc: id,
            version,
            matcher,
            template,
            range,
        }) = self.pending_replace.take()
        else {
            return;
        };
        if id != doc {
            return;
        }
        let Some(d) = self.docs.iter().find(|d| d.id == doc) else {
            return;
        };
        // The range is offsets into the text as it was when the question was asked.
        if d.version != version {
            self.search.status = tr("Document changed during replace; nothing replaced").into();
            return;
        }
        let Some(path) = d.path.clone() else {
            return;
        };
        self.start_write(
            doc,
            path,
            WriteSpec::Replace {
                matcher,
                template,
                range,
            },
            backup,
        );
    }

    pub(super) fn replace_preview(&mut self) {
        let Some((id, m, tpl, range)) = self.replace_setup() else {
            return;
        };
        // One preview at a time: the one running (a slow regex over a huge file can take a
        // while) is not wanted any more.
        self.cancel_preview();
        self.preview_seq += 1;
        let d = &self.docs[self.active];
        let (snap, version, seq, cancel) = (
            d.buf.snapshot(),
            d.version,
            self.preview_seq,
            CancelToken::new(),
        );
        self.preview_job = Some(PreviewJob {
            seq,
            doc: id,
            version,
            query: self.search.query.clone(),
            with: self.search.replace_with.clone(),
            cancel: cancel.clone(),
        });
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        jobs::spawn("replace-preview", move || {
            let items = replace::preview(&snap, &m, &tpl, range, 200, &cancel);
            if cancel.is_cancelled() {
                return;
            }
            let lines = items
                .iter()
                .map(|(off, _, _)| snap.line_of(*off).0 + 1)
                .collect();
            let _ = tx.send(Msg::Preview {
                doc: id,
                version,
                seq,
                items,
                lines,
            });
            waker();
        });
    }

    fn cancel_preview(&mut self) {
        if let Some(j) = self.preview_job.take() {
            j.cancel.cancel();
        }
    }

    /// Stops the preview running when it is no longer wanted: its document was closed or
    /// changed, or the search or the replacement was edited (every frame).
    pub(super) fn preview_tick(&mut self) {
        let Some(j) = &self.preview_job else {
            return;
        };
        let wanted = self
            .docs
            .iter()
            .any(|d| d.id == j.doc && d.version == j.version)
            && j.query == self.search.query
            && j.with == self.search.replace_with;
        if !wanted {
            self.cancel_preview();
        }
    }

    /// Shows a preview that is the latest one started, for its document as it still is; an
    /// older one arriving late is dropped.
    pub(super) fn on_preview(
        &mut self,
        doc: u64,
        version: u64,
        seq: u64,
        items: Vec<(u64, String, String)>,
        lines: Vec<u64>,
    ) {
        if self.preview_job.as_ref().map(|j| j.seq) != Some(seq) {
            return;
        }
        self.preview_job = None;
        if self
            .docs
            .iter()
            .any(|d| d.id == doc && d.version == version)
        {
            self.preview = Some((doc, items, lines));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save in another encoding converts line breaks as the document's choices say, the
    /// lone-CR one included.
    #[test]
    fn save_in_another_encoding_keeps_the_line_break_choices() {
        let mut d = super::super::document::Document::loading(1, PathBuf::from("t.txt"));
        d.eol_on_save = Some(LineEnding::CrLf);
        d.eol_lone_cr = true;
        assert!(matches!(
            save_spec(&d, Some((Encoding::Utf16Le, true))),
            WriteSpec::Transcode {
                enc: Encoding::Utf16Le,
                bom: true,
                eol: Some((LineEnding::CrLf, true)),
            }
        ));
        assert!(matches!(
            save_spec(&d, None),
            WriteSpec::Eol(LineEnding::CrLf, true)
        ));
        d.eol_on_save = None;
        assert!(matches!(
            save_spec(&d, Some((Encoding::Utf8, false))),
            WriteSpec::Transcode { eol: None, .. }
        ));
    }

    use crate::app::document::{Document, EditKind};

    /// Saves "HELLO world" over a file of "hello world" where the final replace fails (the
    /// temporary file is gone), after `appended` was written to the file by another program.
    /// Gives the document's state, its text when it has one, and its typed bytes.
    fn failed_save(appended: &str) -> (DocState, Option<Vec<u8>>, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "hello world\n").unwrap();
        let mut app = crate::app::test_app();
        let o = open_worker(&path, None, file::OpenMode::Auto).unwrap();
        let mut d = Document::loading(99, o.path.clone());
        d.install(o.source, o.detected, None, app.waker.clone());
        d.edit(0..5, b"HELLO", EditKind::Other);
        app.docs.push(d);
        if !appended.is_empty() {
            use std::io::Write;
            let mut f = std::fs::File::options().append(true).open(&path).unwrap();
            f.write_all(appended.as_bytes()).unwrap();
        }
        app.on_temp_written(TempWritten {
            doc: 99,
            temp: dir.path().join("gone.tmp"),
            expected: target_stamp(&path).unwrap(),
            close: false,
            target: path.clone(),
            backup: false,
            prefix: None,
            stats: ReplaceStats::default(),
            kind: WriteKind::Save,
            elapsed: Duration::ZERO,
            history: None,
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            app.poll_messages();
            let d = app.docs.iter().find(|d| d.id == 99).unwrap();
            if !matches!(d.state, DocState::Finalizing(_)) {
                break;
            }
            assert!(Instant::now() < deadline, "the save did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        let d = app.docs.iter().find(|d| d.id == 99).unwrap();
        let snap = d.buf.snapshot();
        let text = d
            .is_ready()
            .then(|| snap.read(0..snap.len()).unwrap().to_vec());
        let mut add = Vec::new();
        d.buf.copy_add_bytes(0, d.buf.add_len(), &mut add);
        (d.state.clone(), text, add)
    }

    /// Runs a started save to its end.
    fn finish_save(app: &mut BigTextApp) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while app.docs[app.active].save_job.is_some() {
            app.poll_messages();
            assert!(Instant::now() < deadline, "the save did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.error.is_none(), "{:?}", app.error);
    }

    /// Cut everything, save, undo: the text is back and the file on disk is not touched; redo
    /// goes back to what was saved. Typing right after a save is a step of its own.
    #[test]
    fn undo_goes_back_past_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "one\r\ntwo\r\n").unwrap();
        let mut app = crate::app::test_app();
        let o = open_worker(&path, None, bigtext::file::OpenMode::Auto).unwrap();
        let mut d = Document::loading(98, path.clone());
        d.install(o.source, o.detected, None, app.waker.clone());
        app.docs.push(d);
        app.active = app.docs.len() - 1;
        let text = |app: &BigTextApp| {
            let snap = app.docs[app.active].buf.snapshot();
            let t = snap.read(0..snap.len()).unwrap().to_vec();
            String::from_utf8(t).unwrap()
        };
        let i = app.active;

        app.docs[i].select(0, 10);
        app.docs[i].delete_selection();
        app.save(false);
        finish_save(&mut app);
        assert_eq!(std::fs::read(&path).unwrap(), b"");
        assert!(!app.docs[i].is_modified());

        app.docs[i].undo();
        assert_eq!(text(&app), "one\r\ntwo\r\n");
        assert!(app.docs[i].is_modified());
        assert_eq!(app.docs[i].line_ending, LineEnding::CrLf);
        assert_eq!(app.docs[i].selection(), (0, 10));
        assert_eq!(std::fs::read(&path).unwrap(), b"");
        app.docs[i].redo();
        assert_eq!(text(&app), "");
        assert!(!app.docs[i].is_modified());

        app.docs[i].insert_text("a");
        app.save(false);
        finish_save(&mut app);
        app.docs[i].insert_text("b");
        app.docs[i].undo();
        assert_eq!(text(&app), "a");
        assert!(!app.docs[i].is_modified());
        app.docs[i].undo();
        app.docs[i].undo();
        assert_eq!(text(&app), "one\r\ntwo\r\n");
        // The text back on disk.
        app.save(false);
        finish_save(&mut app);
        assert_eq!(std::fs::read(&path).unwrap(), b"one\r\ntwo\r\n");
    }

    #[test]
    fn a_failed_save_puts_the_edits_back_on_the_file_as_it_was() {
        let (state, text, _) = failed_save("");
        assert_eq!(state, DocState::Ready);
        assert_eq!(text.as_deref(), Some(&b"HELLO world\n"[..]));
    }

    /// The edits are offsets into the file as it was opened: over a file another program wrote
    /// to meanwhile they would show (and save) other bytes, so they are not put back on it.
    #[test]
    fn a_failed_save_does_not_put_the_edits_on_a_file_that_changed() {
        let (state, text, typed) = failed_save("written by another program\n");
        assert!(matches!(state, DocState::Failed(_)), "{state:?} {text:?}");
        // The typed text is still there, for the journal.
        assert_eq!(typed, b"HELLO");
    }

    /// An app whose document is "one two one" with Replace "one" → `with` filled in.
    fn preview_app(with: &str) -> BigTextApp {
        let mut app = crate::app::test_app();
        let d = &mut app.docs[app.active];
        d.edit(0..0, b"one two one\n", EditKind::Other);
        app.search.query.pattern = "one".into();
        app.search.replace_with = with.into();
        app
    }

    fn preview_token(app: &BigTextApp) -> CancelToken {
        app.preview_job.as_ref().unwrap().cancel.clone()
    }

    /// Polls for 200 ms, and until no preview is running.
    fn settle_previews(app: &mut BigTextApp) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(200)
            || (app.preview_job.is_some() && start.elapsed() < Duration::from_secs(30))
        {
            app.poll_messages();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_new_replace_preview_cancels_the_running_one_and_drops_its_result() {
        let mut app = preview_app("1");
        app.replace_preview();
        let (first, first_seq) = (preview_token(&app), app.preview_seq);
        app.search.replace_with = "uno".into();
        app.replace_preview();
        assert!(first.is_cancelled());
        // What the first one found before it saw the cancel arrives late, after the second.
        let d = &app.docs[app.active];
        let late = Msg::Preview {
            doc: d.id,
            version: d.version,
            seq: first_seq,
            items: vec![(0, "one".into(), "1".into())],
            lines: vec![1],
        };
        settle_previews(&mut app);
        app.tx.send(late).unwrap();
        settle_previews(&mut app);
        let (_, items, _) = app.preview.as_ref().expect("no preview");
        let after: Vec<&str> = items.iter().map(|i| i.2.as_str()).collect();
        assert_eq!(after, ["uno", "uno"]);
    }

    #[test]
    fn a_running_replace_preview_stops_when_it_is_no_longer_wanted() {
        let mut app = preview_app("1");
        // The search changes.
        app.replace_preview();
        let token = preview_token(&app);
        app.search.query.pattern = "two".into();
        app.preview_tick();
        assert!(token.is_cancelled());
        // The replacement changes.
        app.replace_preview();
        let token = preview_token(&app);
        app.search.replace_with = "2".into();
        app.preview_tick();
        assert!(token.is_cancelled());
        // The document changes.
        app.replace_preview();
        let token = preview_token(&app);
        app.docs[app.active].edit(0..0, b"x", EditKind::Other);
        app.preview_tick();
        assert!(token.is_cancelled());
        // The document closes.
        app.replace_preview();
        let token = preview_token(&app);
        let doc = app.docs[app.active].id;
        app.close_tab(doc, true);
        app.preview_tick();
        assert!(token.is_cancelled());
        // None of them shows up.
        settle_previews(&mut app);
        assert!(app.preview.is_none());
    }

    /// Replace All on disk is asked about, then the document is edited (the find window is a
    /// window of its own, which the question does not cover): yes writes nothing, as the range
    /// points into the text as it was.
    #[test]
    fn replace_on_disk_writes_nothing_after_an_edit_under_its_question() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "one two one\n").unwrap();
        let ask = |edit: bool| {
            let mut app = preview_app("uno");
            let d = &mut app.docs[app.active];
            let o = open_worker(&path, None, file::OpenMode::Auto).unwrap();
            d.path = Some(o.path);
            d.install(o.source, o.detected, None, app.waker.clone());
            let version = d.version;
            let (id, m, tpl, range) = app.replace_setup().unwrap();
            app.on_replace_too_many(id, version, m, tpl, range);
            assert!(app.test_has_confirm());
            if edit {
                let d = &mut app.docs[app.active];
                d.edit(0..3, b"three", EditKind::Other);
            }
            app.replace_on_disk(id, false);
            app
        };
        // Without the edit the write starts.
        let app = ask(false);
        assert!(app.docs[app.active].save_job.is_some());
        let app = ask(true);
        assert!(app.docs[app.active].save_job.is_none());
        assert_eq!(
            app.search.status,
            tr("Document changed during replace; nothing replaced")
        );
    }

    fn local_doc() -> (tempfile::TempDir, BigTextApp, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local.txt");
        std::fs::write(&path, "abc\n").unwrap();
        let mut app = crate::app::test_app();
        let o = open_worker(&path, None, file::OpenMode::Auto).unwrap();
        let mut d = Document::loading(42, o.path);
        d.install(o.source, o.detected, None, app.waker.clone());
        app.docs = vec![d];
        app.active = 0;
        (dir, app, path)
    }

    fn append_external(path: &std::path::Path) {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(b"NEW\n")
            .unwrap();
    }

    fn finish_jobs(app: &mut BigTextApp) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while app.docs.iter().any(|d| d.reloading || d.save_job.is_some()) {
            assert!(Instant::now() < deadline);
            app.poll_messages();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn external_append_during_save_keeps_both_the_file_and_the_edits() {
        let (_dir, mut app, path) = local_doc();
        app.docs[0].edit(0..1, b"x", EditKind::Other);
        app.start_write(42, path.clone(), WriteSpec::Identity, false);
        let Msg::TempWritten(tw) = app.rx.recv_timeout(Duration::from_secs(10)).unwrap() else {
            panic!("no temp file")
        };
        append_external(&path);
        app.on_temp_written(*tw);
        assert!(app.error.is_some());
        assert_eq!(std::fs::read(path).unwrap(), b"abc\nNEW\n");
        let d = &app.docs[0];
        assert!(d.is_modified() && d.editable());
        assert_eq!(&*d.buf.read(0..4).unwrap(), b"xbc\n");
    }

    #[test]
    fn cancelling_close_then_confirming_a_transcode_keeps_the_tab_and_encoding() {
        let (_dir, mut app, path) = local_doc();
        app.docs[0].edit(0..1, b"x", EditKind::Other);
        append_external(&path);
        app.save_and_close();
        let ctx = egui::Context::default();
        let c = app.confirm.take().unwrap();
        app.apply_confirm(&ctx, 0, c);
        let spec = save_spec(&app.docs[0], Some((Encoding::Utf16Le, true)));
        app.start_write(42, path.clone(), spec, false);
        let c = app.confirm.take().unwrap();
        app.apply_confirm(&ctx, 1, c);
        finish_jobs(&mut app);
        assert_eq!(app.docs[0].id, 42);
        assert!(app.docs[0].is_ready());
        assert_eq!(std::fs::read(path).unwrap(), b"\xff\xfex\0b\0c\0\n\0");
    }

    #[test]
    fn saving_a_remote_copy_locally_clears_the_remote_search_target() {
        let (dir, mut app, _path) = local_doc();
        let d = &mut app.docs[0];
        d.temporary = true;
        d.remote_addr = Some("host:/log".into());
        d.remote_ssh = Some(bigtext::remote::SshFile {
            target: "host".into(),
            port: None,
            path: "/log".into(),
        });
        let target = dir.path().join("saved.txt");
        app.start_write(42, target.clone(), WriteSpec::Identity, false);
        finish_jobs(&mut app);
        let d = &app.docs[0];
        assert!(!d.temporary && d.remote_addr.is_none() && d.remote_ssh.is_none());
        assert_eq!(std::fs::read(target).unwrap(), b"abc\n");
    }

    #[test]
    fn reload_discards_only_edits_present_when_requested() {
        let (_dir, mut app, _path) = local_doc();
        app.docs[0].edit(0..1, b"x", EditKind::Other);
        super::super::reload(&mut app.docs[0], &app.tx, &app.waker, false);
        finish_jobs(&mut app);
        assert!(!app.docs[0].is_modified());
        assert_eq!(&*app.docs[0].buf.read(0..4).unwrap(), b"abc\n");
        for _ in 0..2 {
            super::super::reload(&mut app.docs[0], &app.tx, &app.waker, true);
        }
        app.docs[0].edit(0..1, b"y", EditKind::Other);
        finish_jobs(&mut app);
        assert!(app.docs[0].is_modified());
        assert_eq!(&*app.docs[0].buf.read(0..4).unwrap(), b"ybc\n");
    }

    #[test]
    fn repeating_replace_in_selection_does_not_expand_to_the_whole_file() {
        let mut app = preview_app("1");
        app.search.in_selection = true;
        app.docs[app.active].select(0, 3);
        app.replace_all();
        finish_jobs(&mut app);
        assert!(!app.docs[app.active].has_selection());
        app.replace_all();
        assert!(app.docs[app.active].save_job.is_none());
        let b = &app.docs[app.active].buf;
        assert_eq!(&*b.read(0..b.len()).unwrap(), b"1 two one\n");
    }
}
