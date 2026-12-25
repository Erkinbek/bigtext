//! Application shell: tabs, menus, dialogs, status bar and background-job plumbing.

pub mod ai_panel;
pub mod ai_regex;
pub mod ai_settings;
pub mod alerts;
pub mod archive;
pub mod bin_compare;
pub mod bookmarks;
pub mod case_window;
pub mod clipboard;
pub mod column_chart;
pub mod column_editor;
pub mod columnar_window;
pub mod columns;
pub mod commands;
pub mod compare_logs;
pub mod compare_texts;
#[cfg(test)]
mod compat_tests;
pub mod convert;
pub mod copy_as;
pub mod csv_tools;
pub mod derive_column;
pub mod document;
pub mod export;
pub mod extras;
pub mod fields_panel;
pub mod file_ops;
pub mod filter_panel;
pub mod find_in_files;
pub mod fold;
pub mod folder_tree;
pub mod follow_id;
pub mod fonts;
pub mod form;
pub mod gaps_panel;
pub mod goto;
pub mod i18n;
mod i18n_de;
mod i18n_es;
mod i18n_pt;
mod i18n_texts;
mod i18n_tr;
mod i18n_zh;
mod i18n_zh_tw;
pub mod join_tables;
pub mod json_crumb;
pub mod json_diff_panel;
pub mod json_fields_window;
pub mod json_panel;
pub mod json_validate;
pub mod keynav;
pub mod levels;
pub mod lines_edit;
pub mod log_formats;
pub mod log_report;
pub mod log_sources;
pub mod markdown_tools;
pub mod marks;
pub mod match_bracket;
pub mod match_count;
pub mod match_values;
pub mod merge_logs;
pub mod multi_cursor;
pub mod native_dialog;
pub mod nav;
pub mod notify;
pub mod only_in;
pub mod ops;
pub mod patterns_window;
pub mod pivot;
pub mod portable;
pub mod problems_panel;
pub mod properties;
pub mod quick_open;
pub mod raise;
pub mod recovery;
pub mod remote;
pub mod run_command;
pub mod saved_searches;
pub mod search_panel;
pub mod sessions;
pub mod share;
pub mod shell;
pub mod sql_dump;
pub mod status_bar;
pub mod symbols;
pub mod table_compare;
pub mod tabs;
pub mod tasks;
pub mod text_menu;
pub mod text_tools;
pub mod theme;
pub mod time_link;
pub mod time_range;
pub mod timeline;
pub mod toolbar;
pub mod traces;
pub mod update;
pub mod welcome;
pub mod window_place;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::Key;

use bigtext::encoding::{self, Detected, Encoding};
use bigtext::file::{self, OpenMode, Source};
use bigtext::jobs::{self, human_bytes, CancelToken, Waker};
use bigtext::replace::Template;
use bigtext::search::Matcher;
use bigtext::text::Batch;

use crate::view::{hex_view, md_view, table_view, text_view};
use document::{Banner, DocState, Document, Restore};

/// What the command line asks for.
#[derive(Default)]
pub struct StartOptions {
    /// Files with the line to open them at.
    pub files: Vec<(PathBuf, Option<u64>)>,
    pub find: Option<bigtext::search::Query>,
    pub follow: bool,
    /// `--hex`: the files open in the hex view.
    pub hex: bool,
    /// Temporary file that standard input is copied into.
    pub stdin: Option<PathBuf>,
    /// The desktop's permission to bring the running window to the front (Wayland).
    pub activation: Option<String>,
}

pub struct Opened {
    pub source: Arc<Source>,
    pub detected: Detected,
    pub elapsed: Duration,
    /// Canonical path (resolved on the worker; can be slow on network drives).
    pub path: PathBuf,
    pub read_only: bool,
    /// The compressed file that `path` was unpacked from.
    pub unpacked: Option<PathBuf>,
    /// The archive's file it is, when `unpacked` is an archive.
    pub member: Option<String>,
    /// The encoding of the byte order mark the file starts with.
    pub bom: Option<Encoding>,
    /// An unpacked copy opened while the rest is still being unpacked.
    pub growing: bool,
    /// `unpacked` is a Parquet or Arrow file and `path` the copy of its rows.
    pub columnar: Option<bigtext::columnar::Kind>,
}

/// The Replace preview: the document id, each match as (offset, text before, text after), and the
/// line number of each match.
type ReplacePreview = (u64, Vec<(u64, String, String)>, Vec<u64>);

pub enum Msg {
    Opened {
        doc: u64,
        result: Result<Opened, String>,
    },
    Copied {
        doc: u64,
        result: Result<String, String>,
        /// For a cut: the range copied and the document version then, so only that text is
        /// deleted, and only if the document did not change meanwhile.
        cut: Option<(std::ops::Range<u64>, u64)>,
    },
    Found {
        doc: u64,
        version: u64,
        found: Option<(u64, u64)>,
        wrapped: bool,
    },
    /// The number of the match `sel` among the counted ones (`match_count`).
    MatchNumber {
        doc: u64,
        version: u64,
        sel: (u64, u64),
        number: Option<u64>,
    },
    TempWritten(Box<ops::TempWritten>),
    Finalized(Box<ops::Finalized>),
    JobFailed {
        doc: u64,
        msg: Option<String>,
    },
    ReplaceBatch {
        doc: u64,
        version: u64,
        batch: Batch,
        count: usize,
    },
    ReplaceTooMany {
        doc: u64,
        version: u64,
        matcher: Arc<Matcher>,
        template: Template,
        range: std::ops::Range<u64>,
    },
    Preview {
        doc: u64,
        version: u64,
        /// Which preview it is (`BigTextApp::preview_seq`).
        seq: u64,
        items: Vec<(u64, String, String)>,
        lines: Vec<u64>,
    },
    FileChanged(Box<FileChange>),
    LowSpace(Box<LowSpace>),
    /// A document's recovery journal was written (or failed to be).
    Journaled {
        doc: u64,
        version: u64,
        add_len: u64,
        ok: bool,
    },
    LinesRemoved(Box<lines_edit::LinesRemoved>),
    /// Files another launch handed over.
    OpenRequest(Box<StartOptions>),
    LinesTooMany {
        doc: u64,
        version: u64,
        sel: Arc<lines_edit::LineSel>,
        keep: bool,
    },
    /// An archive's files, for the picker: (tab, archive, files).
    ArchiveListed(Box<(u64, PathBuf, Vec<bigtext::decompress::Member>)>),
    Update(update::Event),
    ColumnsDeleted(Box<columns::ColumnsDeleted>),
    TaskDone {
        id: u64,
        outcome: tasks::TaskOutcome,
    },
    TextOp(Box<text_tools::TextOpDone>),
    CsvRewritten(Box<csv_tools::CsvRewritten>),
    TimeFound {
        doc: u64,
        version: u64,
        result: Result<u64, bigtext::timestamp::TimeError>,
    },
    Aligned(Box<time_link::Aligned>),
    JsonCrumb(Box<json_crumb::CrumbMsg>),
    Folds(Box<fold::FoldMsg>),
    Unpacked(Box<Unpacked>),
    LevelFound(Box<levels::LevelFound>),
    CursorFound(Box<multi_cursor::CursorFound>),
    BracketJump(Box<match_bracket::BracketJump>),
    Json(Box<json_panel::JsonDone>),
    MdParsed {
        doc: u64,
        version: u64,
        anchor: u64,
        parsed: Arc<bigtext::markdown::ParsedDoc>,
    },
    TimeRange(Box<time_range::RangeDone>),
    /// A remote file opened to be read in place (or why it could not be).
    RemoteOpened {
        doc: u64,
        src: remote::Source,
        result: Result<Box<remote::RemoteOpened>, remote::RemoteFail>,
    },
    /// Something a worker could not do, for the error dialog.
    Error(String),
    /// A click on an alert's system notification.
    AlertClicked,
}

pub struct Settings {
    pub font_size: f32,
    /// The theme shown; while `theme_system` is on, the system's dark or light one.
    pub theme: theme::Theme,
    /// Follows the system's dark or light mode (the default until a theme is chosen).
    pub theme_system: bool,
    /// Colour-blind-safe colours.
    pub cvd: bool,
    /// Interface scale in per cent (menus and dialogs; the text has its own size).
    pub scale: u16,
    pub show_perf: bool,
    pub backup_on_save: bool,
    pub syntax: bool,
    /// Highlight patterns (View → Highlights).
    pub marks: Vec<marks::Mark>,
    /// Font file of the text (None: the built-in font).
    pub font_path: Option<PathBuf>,
    /// Where unpacked copies go (`None`: the system temp folder).
    pub unpack_dir: Option<PathBuf>,
    /// The log level bar above log files.
    pub level_bar: bool,
    /// Saved searches (the ★ menu of the search bar).
    pub saved: Vec<saved_searches::SavedSearch>,
    /// Log formats of the user's (File → Log formats): a name and a regular expression with
    /// named groups, in this order.
    pub log_formats: Vec<(String, String)>,
    /// View → Show spaces and tabs, in text and in code (off: indent guides only).
    pub show_ws: bool,
    pub show_ws_code: bool,
    /// View → Show line breaks and end of file.
    pub show_breaks: bool,
    /// View → Theme → Code colours.
    pub code_theme: theme::CodeTheme,
    /// Filter view: lines shown before and after each match, and whole log entries.
    pub filter_context: u32,
    pub filter_entries: bool,
    /// Keys whose values are ids (None: the defaults).
    pub id_keys: Option<Vec<String>>,
    /// The fields the status bar shows.
    pub status: status_bar::StatusFields,
    /// Zen mode: no menu, tab, level or status bar (not kept across starts).
    pub zen: bool,
    /// Line numbers in the text and table views.
    pub show_gutter: bool,
    /// View → Wrap at: rows wrap at this column (`None`: the window's width).
    pub wrap_column: Option<u16>,
    /// View → Ruler at column.
    pub ruler: Option<u16>,
    /// View → Column ruler: a scale of columns above the text.
    pub column_ruler: bool,
    /// View → Right-to-left text in reading order (`bigtext::text::bidi`).
    pub bidi: bool,
    /// View → Toolbar: a row of buttons under the menu.
    pub toolbar: bool,
    /// View → Compact find bar: the search as one row over the text (off: a window).
    pub find_bar: bool,
    /// View → CSV toolbar: delimiters and table tools, also over text (always over a table).
    pub csv_bar: bool,
    /// View → Markdown toolbar: preview modes and formatting tools, also over non-Markdown files.
    pub md_bar: bool,
    /// The CSV toolbar's Custom delimiter (`None`: not chosen yet).
    pub custom_delim: Option<u8>,
    /// The JSON path at the caret in the status bar.
    pub json_crumb: bool,
    /// Edit → External tools.
    pub tools: Vec<run_command::Tool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum GotoMode {
    Line,
    Offset,
    Time,
}

struct GotoDialog {
    text: String,
    mode: GotoMode,
    error: Option<String>,
    focus: bool,
    /// A running go-to-time search.
    busy: Option<CancelToken>,
}

impl GotoDialog {
    fn new(mode: GotoMode) -> Option<GotoDialog> {
        Some(GotoDialog {
            text: String::new(),
            mode,
            error: None,
            focus: true,
            busy: None,
        })
    }
}

struct Confirm {
    title: String,
    message: String,
    action: ConfirmAction,
    checkbox: Option<(String, bool)>,
}

#[derive(Clone)]
enum ConfirmAction {
    CloseTab(u64),
    Exit,
    /// Save over a file another program changed since it was opened.
    SaveOverChanged(Box<ops::WriteRequest>),
    CopyLarge {
        doc: u64,
        cut: bool,
    },
    ReplaceOnDisk {
        doc: u64,
    },
    DeleteColumns {
        doc: u64,
        dialect: bigtext::csv::Dialect,
        cols: Vec<usize>,
        on_disk: bool,
    },
    CsvRewrite {
        doc: u64,
        dialect: bigtext::csv::Dialect,
        rewrite: bigtext::csv::Rewrite,
        on_disk: bool,
    },
    LowSpace(Box<LowSpace>),
    LinesOnDisk {
        doc: u64,
        sel: Arc<lines_edit::LineSel>,
        keep: bool,
    },
    TextOpOnDisk {
        doc: u64,
        op: bigtext::textops::Op,
        range: std::ops::Range<u64>,
    },
    ColumnEditOnDisk {
        doc: u64,
        from: u64,
        cells: (u32, u32),
        gen: bigtext::column_edit::ColumnGen,
    },
    SortOnDisk {
        doc: u64,
        spec: bigtext::extsort::SortSpec,
        eol: Vec<u8>,
    },
    /// A file or folder of the side bar to the Recycle Bin.
    Trash(PathBuf),
}

#[derive(Default)]
pub struct FrameStats {
    times: VecDeque<f32>,
    pub last_ms: f32,
}

impl FrameStats {
    fn push(&mut self, ms: f32) {
        self.last_ms = ms;
        self.times.push_back(ms);
        if self.times.len() > 240 {
            self.times.pop_front();
        }
    }
    pub fn avg(&self) -> f32 {
        if self.times.is_empty() {
            0.0
        } else {
            self.times.iter().sum::<f32>() / self.times.len() as f32
        }
    }
    pub fn max(&self) -> f32 {
        self.times.iter().copied().fold(0.0, f32::max)
    }
}

pub struct BigTextApp {
    pub docs: Vec<Document>,
    pub active: usize,
    next_id: u64,
    untitled: usize,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    waker: Waker,
    pub settings: Settings,
    goto: Option<GotoDialog>,
    confirm: Option<Confirm>,
    error: Option<String>,
    pub frame: FrameStats,
    pub process_start: Instant,
    pub first_frame: Option<Duration>,
    pub bench: Option<crate::bench_ui::BenchUi>,
    pub self_test: Option<crate::self_test::SelfTest>,
    exit_confirmed: bool,
    exit_after_jobs: bool,
    /// The window title last sent to the system.
    window_title: String,
    pub show_about: bool,
    pub recent: Vec<PathBuf>,
    /// Session state is saved and restored (off for benchmarks and the self-test).
    pub persist: bool,
    pub diff: Option<extras::DiffResults>,
    pub search: search_panel::SearchUi,
    pending_replace: Option<PendingReplace>,
    preview: Option<ReplacePreview>,
    /// The Replace preview being found, and the number of the latest one started.
    preview_job: Option<ops::PreviewJob>,
    preview_seq: u64,
    pub update: update::UpdateUi,
    /// The page over an empty start and the note after an update.
    pub welcome: welcome::Welcome,
    pub tasks: Vec<tasks::Task>,
    next_task: u64,
    pub notice: Option<tasks::Notice>,
    pub marks: marks::MarksUi,
    pub export: export::ExportUi,
    pub csv: csv_tools::CsvUi,
    pub merge: merge_logs::MergeUi,
    /// Edit → Run command on selection.
    pub run_cmd: run_command::RunCommandUi,
    pub saved_ui: saved_searches::SavedUi,
    pairs: match_bracket::PairCache,
    /// View → JSON structure is shown.
    pub json_open: bool,
    /// Document ids, most recently used first (for Ctrl+Tab).
    mru: Vec<u64>,
    pub switcher: Option<tabs::TabSwitcher>,
    pub sessions: sessions::SessionsUi,
    pub portable: portable::PortableUi,
    pub ids: follow_id::IdUi,
    pub fields: fields_panel::FieldsUi,
    pub gaps: gaps_panel::GapsUi,
    pub range: time_range::TimeRangeUi,
    pub patterns: patterns_window::PatternsUi,
    /// AI → Ask BigText.
    pub ai: ai_panel::AiUi,
    /// The search bar's AI button: a pattern from a description.
    pub ai_regex: ai_regex::RegexUi,
    pub log_report: log_report::ReportUi,
    pub log_sources: log_sources::SourcesUi,
    pub alerts: alerts::AlertsUi,
    /// File → Log formats.
    pub log_formats: log_formats::LogFormatsUi,
    /// Edit → Bookmarks.
    pub bookmarks: bookmarks::BookmarksUi,
    /// Search → Compare logs.
    pub compare_logs: compare_logs::CompareLogsUi,
    pub case: case_window::CaseUi,
    pub traces: traces::TracesUi,
    pub columnar: columnar_window::ColumnarUi,
    pub sql_dump: sql_dump::DumpUi,
    pub share: share::ShareUi,
    pub nav: nav::NavHistory,
    pub values: Option<match_values::ValuesDialog>,
    pub problems: problems_panel::ProblemsUi,
    pub join: Option<join_tables::JoinDialog>,
    pub table_compare: Option<table_compare::CompareTablesDialog>,
    pub pivot: Option<pivot::PivotDialog>,
    pub derive: Option<derive_column::DeriveDialog>,
    pub chart: column_chart::ChartUi,
    pub json_check: json_validate::JsonCheckUi,
    pub json_fields: json_fields_window::JsonFieldsUi,
    pub json_diff: json_diff_panel::JsonDiffUi,
    /// A comparison to start once its document is ready: (document, other file).
    pub diff_pending: Option<(u64, PathBuf)>,
    pub diff_switches: extras::DiffSwitches,
    /// View → Compare side by side.
    pub side_by_side: bool,
    pub only_in_dialog: Option<only_in::OnlyInDialog>,
    pub only_in: Option<only_in::OnlyInResults>,
    pub archive_picker: Option<archive::ArchivePicker>,
    /// Help → Unpacked copies folder… is open.
    pub unpack_dir_open: bool,
    pub properties: Option<properties::PropertiesUi>,
    pub recovery: recovery::RecoveryState,
    pub text_result: Option<text_tools::TextResult>,
    /// The entries of the text's right-click menu, while it is open.
    pub context_entries: Vec<text_menu::Entry>,
    pub column_editor: Option<column_editor::ColumnEditor>,
    /// Listening for other launches (dropped on exit, removing the lock).
    instance: Option<crate::instance::Server>,
    /// A later launch handed over its files: [`eframe::App::logic`] brings the window back.
    to_front: Arc<AtomicBool>,
    raiser: raise::Raiser,
    pub(crate) tab_bar_seen: tabs::TabBarSeen,
    pub(crate) status_seen: status_bar::StatusSeen,
    pub clips: clipboard::ClipHistory,
    pub files: find_in_files::FilesUi,
    /// File → Open folder: the side bar's tree.
    pub folder: folder_tree::FolderUi,
    /// Search → Go to file and the folder's files it chooses from.
    pub quick_open: Option<quick_open::QuickOpen>,
    pub file_index: quick_open::FileIndex,
    /// The side bar's New file, Rename and Move to the trash.
    pub file_ops: file_ops::FileOps,
    /// File → Open remote file or URL, and the remote files followed.
    pub remote: remote::RemoteUi,
    /// Search → Go to symbol.
    pub symbols: Option<symbols::SymbolsUi>,
    pub timeline: timeline::TimelineUi,
    pub keymap: commands::Keymap,
    pub palette: Option<commands::Palette>,
    pub shortcuts_ui: commands::ShortcutsUi,
    pub fonts: fonts::FontsUi,
    /// Matcher for the occurrences of the selected text, by the text it was built for.
    occurrences: Option<(String, bigtext::encoding::Codec, Option<Arc<Matcher>>)>,
    /// Document to search once it is open (command line --find).
    pending_find: Option<u64>,
    /// What was chosen for files that are not open, most recently used first.
    pub file_opts: Vec<extras::FileOpts>,
    /// The latest announcement for screen readers (a live region says it when it changes).
    pub announcement: Option<String>,
    /// Find All was running in the last frame.
    results_running: bool,
    /// The window is full screen (as the system reported it this frame).
    pub fullscreen: bool,
    /// File → Compare two texts….
    pub compare_texts: compare_texts::CompareTexts,
    /// File → Compare binary files…: the hex view beside another file, and the comparison
    /// waiting for its document to open.
    pub bin_compare: Option<bin_compare::BinCompare>,
    pub bin_pending: Option<(u64, PathBuf)>,
    /// The window's place to save on exit (`window_place::track_window`).
    pub window_place: Option<window_place::WindowPlace>,
    /// The latest Go to this time in all tabs (older answers are dropped).
    align_seq: u64,
    /// The latest time lookup of a linked view, and the job doing it.
    link_seq: u64,
    link_job: Option<(CancelToken, Instant)>,
    /// The mode View → Link scrolling links with.
    pub link_mode: time_link::LinkMode,
}

/// The narrowest View → Wrap at column.
pub const WRAP_MIN: u16 = 4;

/// Turns I/O errors into messages a user can act on.
pub fn friendly_io(e: &std::io::Error, path: &Path) -> String {
    let p = file::display_path(path);
    match (e.kind(), e.raw_os_error()) {
        (_, Some(32)) | (_, Some(33)) => {
            i18n::trf("“{p}” is in use by another process.", &[("p", &p)])
        }
        (std::io::ErrorKind::PermissionDenied, _) => i18n::trf(
            "Access denied: “{p}”. Check permissions or the read-only attribute.",
            &[("p", &p)],
        ),
        (std::io::ErrorKind::NotFound, _) => i18n::trf("File not found: “{p}”.", &[("p", &p)]),
        _ => format!("{p}: {e}"),
    }
}

/// An unpack or a save that would not fit on its drive, waiting for the user.
#[derive(Clone)]
pub struct LowSpace {
    /// Bytes needed (estimated for unpacking) and free.
    pub need: u64,
    pub free: u64,
    pub dir: PathBuf,
    pub resume: Resume,
}

/// What to do again after a low-space warning.
#[derive(Clone)]
pub enum Resume {
    Open {
        doc: u64,
        path: PathBuf,
        member: Option<String>,
        forced: Option<Encoding>,
        size: Option<u64>,
    },
    Write(Box<ops::WriteRequest>),
}

/// What the watcher saw happen to a document's file.
pub struct FileChange {
    pub doc: u64,
    pub deleted: bool,
    pub grown: bool,
    pub shrunk: bool,
    /// The path names another file now (the log was rotated).
    pub rotated: bool,
    /// Where the old content most likely went.
    pub rotated_to: Option<PathBuf>,
}

/// What opening a folder returns instead of a file: it goes to the side bar.
const FOLDER: &str = "\u{1}folder";

/// The widest a side panel (folder, structure, fields) may get: 60% of the width left beside it,
/// so the text keeps room whatever the panel holds or how far it is dragged.
fn side_panel_max(ui: &egui::Ui) -> f32 {
    (ui.available_width() * 0.6).max(120.0)
}

fn open_worker(path: &Path, forced: Option<Encoding>, mode: OpenMode) -> Result<Opened, String> {
    let t = Instant::now();
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = canonical.as_path();
    if std::fs::metadata(path).is_ok_and(|m| m.is_dir()) {
        return Err(FOLDER.into());
    }
    let src = Source::open(path, mode).map_err(|e| friendly_io(&e, path))?;
    let read_only = std::fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    let n = src.len().min(1 << 20);
    let whole = n == src.len();
    let (det, bom) = {
        let sample = src.read(0..n).map_err(|e| friendly_io(&e, path))?;
        let bom = Encoding::ALL
            .into_iter()
            .find(|e| !e.bom().is_empty() && sample.starts_with(e.bom()));
        let det = match forced {
            Some(enc) => encoding::detect_with(&sample, whole, enc, 0),
            None => encoding::detect(&sample, whole),
        };
        (det, bom)
    };
    Ok(Opened {
        source: Arc::new(src),
        detected: det,
        elapsed: t.elapsed(),
        path: canonical.clone(),
        read_only,
        unpacked: None,
        member: None,
        bom,
        growing: false,
        columnar: None,
    })
}

/// Opens `path`, unpacking it into a temporary file first when it is compressed.
/// What went wrong unpacking `path`.
fn unpack_error(path: &Path, e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::InvalidData | std::io::ErrorKind::NotFound => {
            format!("{}: {e}", file::display_path(path))
        }
        _ => i18n::trf(
            "Could not unpack into {dir}: {e}",
            &[
                ("dir", &file::display_path(&bigtext::decompress::temp_dir())),
                ("e", &e.to_string()),
            ],
        ),
    }
}

/// Unpacks the archive's file `member` (and a compressed file inside it) and opens the copy.
fn open_member(
    path: &Path,
    member: &str,
    forced: Option<Encoding>,
    cancel: &CancelToken,
    progress: &jobs::Progress,
) -> Result<Opened, String> {
    use bigtext::decompress as dc;
    let archive = dc::detect_archive(path).ok_or_else(|| {
        i18n::trf(
            "{file} is not an archive any more.",
            &[("file", &file::display_path(path))],
        )
    })?;
    let cancelled = || i18n::tr("Unpacking was cancelled.").to_string();
    let mut temp = dc::unpack_member(path, archive, member, cancel, progress)
        .map_err(|e| unpack_error(path, e))?
        .ok_or_else(cancelled)?;
    if let Some(kind) = dc::detect(&temp) {
        let inner = dc::unpack(&temp, kind, cancel, progress);
        dc::remove_temp(&temp);
        temp = inner
            .map_err(|e| unpack_error(path, e))?
            .ok_or_else(cancelled)?;
    }
    match open_worker(&temp, forced, OpenMode::Auto) {
        Ok(mut o) => {
            o.unpacked = Some(path.to_path_buf());
            o.member = Some(member.to_string());
            Ok(o)
        }
        Err(e) => {
            dc::remove_temp(&temp);
            Err(e)
        }
    }
}

/// How live unpacking ended.
pub struct Unpacked {
    pub doc: u64,
    pub temp: PathBuf,
    /// The unpacked size, `None` when cancelled.
    pub result: Result<Option<u64>, String>,
}

/// Unpacks the compressed file `path` into a temporary copy that opens as soon as its first
/// megabyte is there; the rest arrives as a followed log's does, and `Msg::Unpacked` tells how it
/// ended. A file done before that opens as usual.
#[allow(clippy::too_many_arguments)]
fn open_unpacking(
    doc: u64,
    path: &Path,
    kind: bigtext::decompress::Kind,
    forced: Option<Encoding>,
    cancel: &CancelToken,
    progress: &jobs::Progress,
    tx: &Sender<Msg>,
    waker: &Waker,
) {
    let temp = bigtext::decompress::temp_path_for(path);
    open_live(doc, path, &temp, None, forced, tx, waker, |ready| {
        bigtext::decompress::unpack_live(path, kind, &temp, cancel, progress, ready)
    });
}

/// The rows of the Parquet or Arrow file `path` (as `opts` says) written into a temporary copy
/// that opens as soon as its first megabyte is there, like an unpacked file.
#[allow(clippy::too_many_arguments)]
fn open_columnar(
    doc: u64,
    path: &Path,
    kind: bigtext::columnar::Kind,
    opts: &bigtext::columnar::Options,
    cancel: &CancelToken,
    progress: &jobs::Progress,
    tx: &Sender<Msg>,
    waker: &Waker,
) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rows".into());
    let ext = match opts.output {
        bigtext::columnar::Output::Csv => "csv",
        bigtext::columnar::Output::Jsonl => "jsonl",
    };
    let temp = bigtext::decompress::temp_file(&format!("{name}.{ext}"));
    open_live(doc, path, &temp, Some(kind), None, tx, waker, |ready| {
        bigtext::columnar::write_rows_live(path, kind, opts, &temp, cancel, progress, ready)
    });
}

/// Opens `temp` while `produce` writes it from `path` (unpacking it, or writing a Parquet
/// file's rows): as soon as its first megabyte is there (`produce` calls `ready`), the rest
/// arriving as a followed log's does; `Msg::Unpacked` tells how it ended. A copy done before
/// that opens as usual.
#[allow(clippy::too_many_arguments)]
fn open_live(
    doc: u64,
    path: &Path,
    temp: &Path,
    columnar: Option<bigtext::columnar::Kind>,
    forced: Option<Encoding>,
    tx: &Sender<Msg>,
    waker: &Waker,
    produce: impl FnOnce(Box<dyn FnOnce() + '_>) -> std::io::Result<Option<u64>>,
) {
    use bigtext::decompress as dc;
    let temp = temp.to_path_buf();
    let opened = std::cell::Cell::new(false);
    let result = produce(Box::new(|| {
        let r = open_worker(&temp, forced, OpenMode::Chunked).map(|mut o| {
            o.unpacked = Some(path.to_path_buf());
            o.columnar = columnar;
            o.growing = true;
            o
        });
        opened.set(r.is_ok());
        if r.is_ok() {
            let _ = tx.send(Msg::Opened { doc, result: r });
            waker();
        }
    }));
    let opened = opened.get();
    let failed = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::InvalidData
        | std::io::ErrorKind::InvalidInput
        | std::io::ErrorKind::Unsupported => format!(
            "{}: {}",
            file::display_path(path),
            columnar_window::tr_columnar(&e.to_string())
        ),
        _ => i18n::trf(
            "Could not unpack into {dir}: {e}",
            &[
                ("dir", &file::display_path(&dc::temp_dir())),
                ("e", &e.to_string()),
            ],
        ),
    };
    if opened {
        let result = result.map_err(failed);
        let _ = tx.send(Msg::Unpacked(Box::new(Unpacked { doc, temp, result })));
    } else {
        let r = match result {
            Ok(Some(_)) => open_worker(&temp, forced, OpenMode::Auto).map(|mut o| {
                o.unpacked = Some(path.to_path_buf());
                o.columnar = columnar;
                o
            }),
            Ok(None) if columnar.is_some() => Err(i18n::tr("Reading was cancelled.").into()),
            Ok(None) => Err(i18n::tr("Unpacking was cancelled.").into()),
            Err(e) => Err(failed(e)),
        };
        if r.is_err() {
            dc::remove_temp(&temp);
        }
        let _ = tx.send(Msg::Opened { doc, result: r });
    }
    waker();
}

fn open_or_unpack(
    path: &Path,
    forced: Option<Encoding>,
    cancel: &CancelToken,
    progress: &jobs::Progress,
) -> Result<Opened, String> {
    let Some(kind) = bigtext::decompress::detect(path) else {
        return open_worker(path, forced, OpenMode::Auto);
    };
    match bigtext::decompress::unpack(path, kind, cancel, progress) {
        Ok(Some(temp)) => match open_worker(&temp, forced, OpenMode::Auto) {
            Ok(mut o) => {
                o.unpacked = Some(path.to_path_buf());
                Ok(o)
            }
            Err(e) => {
                bigtext::decompress::remove_temp(&temp);
                Err(e)
            }
        },
        Ok(None) => Err(i18n::tr("Unpacking was cancelled.").into()),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            Err(format!("{}: {e}", file::display_path(path)))
        }
        Err(e) => Err(i18n::trf(
            "Could not unpack into {dir}: {e}",
            &[
                ("dir", &file::display_path(&bigtext::decompress::temp_dir())),
                ("e", &e.to_string()),
            ],
        )),
    }
}

/// What a tab with the rows of a Parquet or Arrow file says about them.
fn columnar_banner(name: &str, kind: bigtext::columnar::Kind) -> String {
    i18n::trf(
        "A read-only copy of the rows of {name} ({format}). File → Parquet / Arrow file info… shows its columns, statistics and row groups.",
        &[("name", name), ("format", kind.name())],
    )
}

/// Lexical path comparison (no file-system access, so it is safe on the UI thread):
/// ignores the `\\?\` prefix, and case and separators on Windows.
pub fn same_path(a: &Path, b: &Path) -> bool {
    fn norm(p: &Path) -> String {
        let s = file::display_path(p);
        let s = std::path::absolute(&s)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(s);
        if cfg!(windows) {
            s.replace('/', "\\").to_lowercase()
        } else {
            s
        }
    }
    norm(a) == norm(b)
}

/// An app without a window, saved settings or journal folder, for tests.
#[cfg(test)]
pub(crate) fn test_app() -> BigTextApp {
    let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
    BigTextApp::new(&cc, StartOptions::default(), Instant::now(), false)
}

/// A Replace All on disk waiting for its confirmation.
struct PendingReplace {
    doc: u64,
    /// The document's version when it was asked: the range is offsets into that text.
    version: u64,
    matcher: Arc<Matcher>,
    template: Template,
    range: std::ops::Range<u64>,
}

impl BigTextApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        start: StartOptions,
        process_start: Instant,
        persist: bool,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        let waker: Waker = Arc::new(move || ctx.request_repaint());
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        // The built-in fonts with the interface's fallbacks; a saved text font or Chinese below
        // applies them again.
        let _ = fonts::apply_font(&cc.egui_ctx, None);
        let mut app = BigTextApp {
            docs: Vec::new(),
            active: 0,
            next_id: 1,
            untitled: 0,
            tx,
            rx,
            waker,
            settings: Settings {
                font_size: 14.0,
                theme: theme::Theme::Dark,
                theme_system: false,
                cvd: false,
                scale: 100,
                show_perf: false,
                backup_on_save: false,
                syntax: true,
                marks: Vec::new(),
                font_path: None,
                unpack_dir: None,
                level_bar: true,
                saved: Vec::new(),
                log_formats: Vec::new(),
                show_ws: false,
                show_ws_code: false,
                show_breaks: false,
                code_theme: Default::default(),
                filter_context: 0,
                filter_entries: false,
                id_keys: None,
                status: Default::default(),
                zen: false,
                show_gutter: true,
                wrap_column: None,
                ruler: None,
                column_ruler: false,
                bidi: true,
                toolbar: false,
                find_bar: false,
                csv_bar: false,
                md_bar: false,
                custom_delim: None,
                json_crumb: true,
                tools: Vec::new(),
            },
            goto: None,
            confirm: None,
            error: None,
            frame: FrameStats::default(),
            process_start,
            first_frame: None,
            bench: None,
            self_test: None,
            exit_confirmed: false,
            exit_after_jobs: false,
            window_title: String::new(),
            show_about: false,
            recent: Vec::new(),
            persist,
            diff: None,
            search: search_panel::SearchUi::default(),
            pending_replace: None,
            preview: None,
            preview_job: None,
            preview_seq: 0,
            update: update::UpdateUi::default(),
            welcome: welcome::Welcome::default(),
            tasks: Vec::new(),
            next_task: 0,
            notice: None,
            marks: marks::MarksUi::default(),
            export: export::ExportUi::default(),
            csv: csv_tools::CsvUi::default(),
            merge: merge_logs::MergeUi::default(),
            run_cmd: Default::default(),
            saved_ui: saved_searches::SavedUi::default(),
            pairs: match_bracket::PairCache::default(),
            json_open: false,
            mru: Vec::new(),
            switcher: None,
            sessions: sessions::SessionsUi::default(),
            portable: portable::PortableUi::default(),
            ids: follow_id::IdUi::default(),
            fields: fields_panel::FieldsUi::default(),
            gaps: gaps_panel::GapsUi::default(),
            range: time_range::TimeRangeUi::default(),
            patterns: patterns_window::PatternsUi::default(),
            ai: ai_panel::AiUi::default(),
            ai_regex: ai_regex::RegexUi::default(),
            log_report: log_report::ReportUi::default(),
            log_sources: log_sources::SourcesUi::default(),
            alerts: alerts::AlertsUi::default(),
            log_formats: log_formats::LogFormatsUi::default(),
            bookmarks: bookmarks::BookmarksUi::default(),
            compare_logs: compare_logs::CompareLogsUi::default(),
            case: case_window::CaseUi::default(),
            traces: traces::TracesUi::default(),
            columnar: columnar_window::ColumnarUi::default(),
            sql_dump: sql_dump::DumpUi::default(),
            share: share::ShareUi::default(),
            nav: nav::NavHistory::default(),
            values: None,
            problems: problems_panel::ProblemsUi::default(),
            join: None,
            table_compare: None,
            pivot: None,
            derive: None,
            chart: column_chart::ChartUi::default(),
            json_check: json_validate::JsonCheckUi::default(),
            json_fields: json_fields_window::JsonFieldsUi::default(),
            json_diff: json_diff_panel::JsonDiffUi::default(),
            diff_pending: None,
            diff_switches: extras::DiffSwitches::default(),
            side_by_side: false,
            only_in_dialog: None,
            only_in: None,
            archive_picker: None,
            unpack_dir_open: false,
            properties: None,
            recovery: recovery::RecoveryState::new(),
            text_result: None,
            context_entries: Vec::new(),
            column_editor: None,
            instance: None,
            to_front: Arc::new(AtomicBool::new(false)),
            raiser: if persist {
                raise::Raiser::new(cc)
            } else {
                raise::Raiser::default()
            },
            tab_bar_seen: tabs::TabBarSeen::default(),
            status_seen: status_bar::StatusSeen::default(),
            clips: clipboard::ClipHistory::default(),
            files: find_in_files::FilesUi::default(),
            folder: folder_tree::FolderUi::default(),
            quick_open: None,
            file_index: Default::default(),
            file_ops: Default::default(),
            remote: Default::default(),
            symbols: None,
            timeline: timeline::TimelineUi::default(),
            keymap: commands::Keymap::default(),
            palette: None,
            shortcuts_ui: commands::ShortcutsUi::default(),
            fonts: fonts::FontsUi::default(),
            occurrences: None,
            pending_find: None,
            file_opts: Vec::new(),
            announcement: None,
            results_running: false,
            fullscreen: false,
            window_place: None,
            compare_texts: Default::default(),
            bin_compare: None,
            bin_pending: None,
            align_seq: 0,
            link_seq: 0,
            link_job: None,
            link_mode: Default::default(),
        };
        app.search.query.case_sensitive = true;
        if persist {
            let mut state = extras::load();
            app.window_place = state.window;
            if state.unreadable {
                // Saving the defaults now would lose every saved search, key and highlight.
                app.persist = false;
                app.error = Some(
                    i18n::tr("BigText could not read its settings file, so it starts with the default settings and does not save over the file in this session.").into(),
                );
            }
            // Until a theme is chosen, the system's dark or light mode.
            app.settings.theme_system = true;
            app.update.restore(&state);
            app.welcome.enabled = true;
            app.welcome
                .after_start(state.loaded, state.seen_version.as_deref());
            update::cleanup_in_background();
            jobs::spawn("cleanup-unpacked", bigtext::decompress::cleanup_old);
            app.settings.marks = std::mem::take(&mut state.marks);
            app.search.history = std::mem::take(&mut state.history);
            app.settings.level_bar = state.level_bar.unwrap_or(true);
            app.settings.saved = std::mem::take(&mut state.saved);
            app.settings.log_formats = std::mem::take(&mut state.log_formats);
            app.apply_log_formats();
            app.file_opts = std::mem::take(&mut state.file_opts);
            app.settings.status = state.status.unwrap_or_default();
            app.settings.show_gutter = state.gutter.unwrap_or(true);
            app.settings.wrap_column = state.wrap_column.flatten();
            app.settings.ruler = state.ruler.flatten();
            app.settings.column_ruler = state.column_ruler.unwrap_or(false);
            app.settings.bidi = state.bidi.unwrap_or(true);
            app.settings.toolbar = state.toolbar.unwrap_or(false);
            app.settings.find_bar = state.find_bar.unwrap_or(false);
            app.settings.csv_bar = state.csv_bar.unwrap_or(false);
            app.settings.md_bar = state.md_bar.unwrap_or(false);
            app.settings.custom_delim = state.custom_delim.flatten();
            app.settings.json_crumb = state.json_crumb.unwrap_or(true);
            if let Some(l) = &state.log_sources {
                app.log_sources.set_line(l);
            }
            if let Some(o) = &state.alert_options {
                app.alerts.set_options_line(o);
            }
            if let Some(r) = &state.alert_rules {
                app.alerts.set_rules_line(r);
            }
            app.alerts.recent = state
                .alert_recent
                .iter()
                .filter_map(|l| alerts::parse_query_line(l))
                .collect();
            app.settings.tools = std::mem::take(&mut state.tools);
            app.run_cmd.history = std::mem::take(&mut state.commands);
            app.run_cmd.shell = state
                .shell
                .as_deref()
                .map(run_command::ShellChoice::from_id)
                .unwrap_or_default();
            app.ai.cfg = ai_settings::AiConfig::from_lines(&state.ai);
            app.settings.show_ws = state.show_ws.unwrap_or(false);
            app.settings.show_ws_code = state.show_ws_code.unwrap_or(false);
            // Line breaks were shown with the whitespace, of other text or of code, before they had
            // their own switch: whoever had either on keeps seeing them.
            app.settings.show_breaks = state
                .show_breaks
                .unwrap_or(app.settings.show_ws || app.settings.show_ws_code);
            if let Some(root) = state.folder.take() {
                app.restore_folder(
                    root,
                    state.folder_open.unwrap_or(true),
                    std::mem::take(&mut state.folder_expanded),
                );
            }
            app.recovery.enabled = state.recovery.unwrap_or(true);
            app.settings.id_keys = state.id_keys.take();
            if let Some((n, e)) = state.filter_ctx {
                app.settings.filter_context = n.min(bigtext::filter::CONTEXT_MAX);
                app.settings.filter_entries = e;
            }
            // A font that is gone or broken is forgotten; the built-in one is used.
            if let Some(p) = state.font.take() {
                if fonts::apply_font(&cc.egui_ctx, Some(&p)).is_ok() {
                    app.settings.font_path = Some(p);
                }
            }
            // A first start speaks the system's language when BigText knows it.
            if let Some(l) = state
                .lang
                .as_deref()
                .and_then(i18n::Lang::from_code)
                .or_else(|| state.lang.is_none().then(i18n::system_lang).flatten())
            {
                i18n::set_lang(l);
                if l.is_chinese() {
                    let _ = fonts::apply_font(&cc.egui_ctx, app.settings.font_path.as_deref());
                }
            }
            for (id, k) in std::mem::take(&mut state.keys) {
                if let (Some(c), Some(k)) =
                    (commands::Cmd::from_id(&id), commands::key_from_string(&k))
                {
                    app.keymap.changed.insert(c, k);
                }
            }
            if start.files.is_empty() && start.stdin.is_none() {
                app.restore_session(state);
            } else {
                app.restore_look(&state);
                app.recent = state.recent;
                app.settings.font_size = state.font_size.unwrap_or(14.0).clamp(6.0, 72.0);
                app.settings.syntax = state.syntax.unwrap_or(true);
            }
            app.start_recovery(recovery::default_dir());
        }
        app.apply_look(&cc.egui_ctx);
        app.apply_start(start);
        if app.docs.is_empty() {
            app.new_doc();
        }
        app
    }

    /// Opens the files from the command line (at their lines, followed, searched).
    pub(crate) fn apply_start(&mut self, start: StartOptions) {
        let (follow, hex) = (start.follow, start.hex);
        let opened = |app: &mut BigTextApp, path: PathBuf, line: Option<u64>, end: bool| {
            app.open_path_at(path, line);
            let Some(d) = app.docs.get_mut(app.active) else {
                return;
            };
            d.follow |= follow;
            if hex {
                d.show_hex();
            }
            match (line, d.is_ready()) {
                (None, true) if end => d.set_caret(d.buf.len(), false),
                (None, false) if end => {
                    d.restore = Some(Restore {
                        end: true,
                        ..Default::default()
                    })
                }
                _ => {}
            }
        };
        for (path, line) in start.files {
            // user@host:/path, ssh://…, https://… (with --follow: the end of a remote log, followed).
            let addr = path.to_string_lossy().into_owned();
            if !path.exists() && remote::parse(&addr).is_some() {
                let how = if follow {
                    remote::How::Tail(1)
                } else {
                    remote::How::InPlace
                };
                match self.open_remote(&addr, how) {
                    Err(e) => self.error = Some(e),
                    Ok(_) if hex => {
                        if let Some(d) = self.docs.get_mut(self.active) {
                            d.show_hex();
                        }
                    }
                    Ok(_) => {}
                }
                continue;
            }
            opened(self, path, line, follow);
        }
        if let Some(path) = start.stdin {
            opened(self, path, None, true);
            if let Some(d) = self.docs.get_mut(self.active) {
                d.title = "stdin".into();
                d.temporary = true;
                d.read_only = true;
                d.follow = true;
            }
        }
        if let Some(q) = start.find {
            self.search.query = q;
            self.search.open = true;
            self.pending_find = self.docs.get(self.active).map(|d| d.id);
        }
    }

    /// Runs the command line's `--find` once its document has opened.
    fn run_pending_find(&mut self) {
        let Some(id) = self.pending_find else { return };
        match self.docs.iter().position(|d| d.id == id) {
            // After a --line go-to has its exact position (it can start as an estimate).
            Some(i) if self.docs[i].is_ready() && self.docs[i].view.pending_goto_line.is_none() => {
                self.pending_find = None;
                self.active = i;
                self.find_next(true);
            }
            Some(i) if matches!(self.docs[i].state, DocState::Failed(_)) => {
                self.pending_find = None
            }
            Some(_) => {}
            None => self.pending_find = None,
        }
    }

    fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn new_doc(&mut self) {
        self.untitled += 1;
        let id = self.alloc_id();
        self.docs.push(Document::untitled(id, self.untitled));
        self.active = self.docs.len() - 1;
    }

    /// Opens `path` (or goes to its tab) at line `line` (1-based) when given.
    pub(crate) fn open_path_at(&mut self, path: PathBuf, line: Option<u64>) {
        self.open_path(path);
        let (Some(n), Some(d)) = (line, self.docs.get_mut(self.active)) else {
            return;
        };
        if d.is_ready() {
            d.goto_line(n);
        } else {
            d.restore = Some(Restore {
                line: Some(n),
                ..Default::default()
            });
        }
    }

    pub fn open_path(&mut self, path: PathBuf) {
        self.open_path_id(path);
    }

    /// The tab opened or selected by this request. A case opens in its own window.
    fn open_path_id(&mut self, path: PathBuf) -> Option<u64> {
        // An investigation case opens in its window, not as text.
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(bigtext::case::EXTENSION))
            && path.is_file()
        {
            self.open_case_file(path);
            return None;
        }
        let canon = std::path::absolute(&path).unwrap_or(path);
        // An archive opens again for another of its files.
        let archive = bigtext::decompress::detect_archive(&canon).is_some();
        if let Some(i) = self.docs.iter().position(|d| {
            !archive
                && d.path
                    .as_deref()
                    .or(d.unpacked_from.as_deref())
                    .is_some_and(|p| same_path(p, &canon))
        }) {
            self.active = i;
            return Some(self.docs[i].id);
        }
        // Replace a pristine untitled tab.
        if self.docs.len() == 1
            && self.docs[0].path.is_none()
            && !self.docs[0].is_modified()
            && self.docs[0].buf.is_empty()
        {
            self.docs.clear();
        }
        let id = self.alloc_id();
        let mut d = Document::loading(id, canon.clone());
        // What was chosen for the file before; a remembered encoding opens it in one pass.
        d.pending_opts = if archive { None } else { self.opts_for(&canon) };
        let forced = d.pending_opts.as_ref().and_then(|o| o.enc);
        self.docs.push(d);
        self.active = self.docs.len() - 1;
        self.spawn_open(id, canon, forced);
        Some(id)
    }

    /// A remembered encoding gives way to the byte order mark the file now starts with (it was
    /// saved again): returns the file to open again, detecting.
    fn bom_wins(&mut self, doc: u64, result: &Result<Opened, String>) -> Option<PathBuf> {
        let o = result.as_ref().ok()?;
        let p = self.doc_mut(doc)?.pending_opts.as_mut()?;
        let enc = p.enc?;
        if o.bom.is_none_or(|b| b == enc) {
            return None;
        }
        p.enc = None;
        if o.unpacked.is_some() {
            let temp = o.path.clone();
            jobs::spawn("remove-unpacked", move || {
                bigtext::decompress::remove_temp(&temp)
            });
        }
        Some(o.unpacked.clone().unwrap_or_else(|| o.path.clone()))
    }

    /// Opens `path`, or the archive `path`'s file `member` without asking which.
    pub(crate) fn open_path_member(&mut self, path: PathBuf, member: Option<String>) {
        let Some(member) = member else {
            return self.open_path(path);
        };
        let canon = std::path::absolute(&path).unwrap_or(path);
        let same = |d: &Document| {
            d.member.as_deref() == Some(member.as_str())
                && d.unpacked_from
                    .as_deref()
                    .is_some_and(|p| same_path(p, &canon))
        };
        if let Some(i) = self.docs.iter().position(same) {
            self.active = i;
            return;
        }
        let id = self.alloc_id();
        let mut d = Document::loading(id, canon.clone());
        let archive = canon
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        d.title = format!(
            "{archive} › {}",
            bigtext::decompress::member_file_name(&member)
        );
        d.member = Some(member.clone());
        self.docs.push(d);
        self.active = self.docs.len() - 1;
        self.spawn_open_member(id, canon, Some(member));
    }

    fn spawn_open(&mut self, id: u64, path: PathBuf, forced: Option<Encoding>) {
        self.spawn_open_job(id, path, None, forced, None, true);
    }

    /// Opens `path` (an archive's file `member` of about `size` bytes) into the loading tab `id`;
    /// with `check`, an unpack that would not fit asks first.
    pub(crate) fn spawn_open_job(
        &mut self,
        id: u64,
        path: PathBuf,
        member: Option<String>,
        forced: Option<Encoding>,
        size: Option<u64>,
        check: bool,
    ) {
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let (progress, cancel) = (jobs::Progress::default(), CancelToken::new());
        let mut raw = false;
        if let Some(d) = self.doc_mut(id) {
            d.unpacking = Some((progress.clone(), cancel.clone()));
            raw = d.raw;
        }
        jobs::spawn("open", move || {
            if raw {
                // The bytes on disk, unpacked or not.
                let result = open_worker(&path, forced, OpenMode::Auto);
                let _ = tx.send(Msg::Opened { doc: id, result });
                waker();
                return;
            }
            let (mut member, mut size) = (member, size);
            // An archive lists its files first; one file opens without asking.
            if let (None, Some(a)) = (&member, bigtext::decompress::detect_archive(&path)) {
                match bigtext::decompress::list_members(&path, a, &cancel, &progress) {
                    Ok(Some(m)) if m.len() == 1 => {
                        member = Some(m[0].name.clone());
                        size = Some(m[0].size);
                    }
                    Ok(Some(m)) if !m.is_empty() => {
                        let _ = tx.send(Msg::ArchiveListed(Box::new((id, path, m))));
                        waker();
                        return;
                    }
                    r => {
                        let result = match r {
                            Ok(Some(_)) => Err(i18n::tr("The archive has no files.").into()),
                            Ok(None) => Err(i18n::tr("Unpacking was cancelled.").into()),
                            Err(e) => Err(unpack_error(&path, e)),
                        };
                        let _ = tx.send(Msg::Opened { doc: id, result });
                        waker();
                        return;
                    }
                }
            }
            if check {
                // The size of the copy, against the free space where it goes.
                let need = match &member {
                    Some(_) => size,
                    None => bigtext::decompress::detect(&path)
                        .map(|k| bigtext::decompress::estimate_unpacked(&path, k)),
                };
                let dir = bigtext::decompress::temp_dir();
                if let (Some(need), Some(free)) =
                    (need, need.and_then(|_| bigtext::sysinfo::free_space(&dir)))
                {
                    if need > free {
                        let resume = Resume::Open {
                            doc: id,
                            path,
                            member,
                            forced,
                            size,
                        };
                        let _ = tx.send(Msg::LowSpace(Box::new(LowSpace {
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
            let result = match &member {
                Some(m) => open_member(&path, m, forced, &cancel, &progress),
                None => {
                    // A Parquet or Arrow file opens as a table of its rows.
                    if let Some(kind) = bigtext::columnar::detect(&path) {
                        let opts = bigtext::columnar::Options::default();
                        return open_columnar(
                            id, &path, kind, &opts, &cancel, &progress, &tx, &waker,
                        );
                    }
                    match bigtext::decompress::detect(&path) {
                        Some(kind) => {
                            return open_unpacking(
                                id, &path, kind, forced, &cancel, &progress, &tx, &waker,
                            )
                        }
                        None => open_or_unpack(&path, forced, &cancel, &progress),
                    }
                }
            };
            let _ = tx.send(Msg::Opened { doc: id, result });
            waker();
        });
    }

    /// A new tab with the rows of the Parquet or Arrow file `path` as `opts` says (the info
    /// window's checked columns, as a table or as JSON Lines).
    pub(crate) fn open_columnar_copy(
        &mut self,
        path: PathBuf,
        kind: bigtext::columnar::Kind,
        opts: bigtext::columnar::Options,
        title: String,
    ) {
        let id = self.alloc_id();
        let mut d = Document::loading(id, path.clone());
        d.title = title;
        d.columnar_part = true;
        let (progress, cancel) = (jobs::Progress::default(), CancelToken::new());
        d.unpacking = Some((progress.clone(), cancel.clone()));
        self.docs.push(d);
        self.active = self.docs.len() - 1;
        let (tx, waker) = (self.tx.clone(), self.waker.clone());
        jobs::spawn("open-columnar", move || {
            open_columnar(id, &path, kind, &opts, &cancel, &progress, &tx, &waker);
        });
    }

    /// Unpacks and opens the archive's file `member` into the loading tab `id`.
    fn spawn_open_member(&mut self, id: u64, path: PathBuf, member: Option<String>) {
        self.spawn_open_job(id, path, member, None, None, true);
    }

    fn on_low_space(&mut self, l: LowSpace) {
        let (doc, file) = match &l.resume {
            Resume::Open { doc, path, .. } => (*doc, path.clone()),
            Resume::Write(r) => (r.doc, r.target.clone()),
        };
        if let Some(d) = self.doc_mut(doc) {
            d.unpacking = None;
            d.save_job = None;
        }
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sizes = [
            ("file", name.as_str()),
            ("need", &human_bytes(l.need)),
            ("free", &human_bytes(l.free)),
            ("dir", &file::display_path(&l.dir)),
        ];
        let message = match l.resume {
            Resume::Open { .. } => i18n::trf("Unpacking {file} needs about {need} (estimated), and {dir} has {free} free. Continue anyway, or put unpacked copies in another folder?", &sizes),
            Resume::Write(_) => i18n::trf("Writing {file} needs about {need}, and its drive has {free} free. Continue anyway?", &sizes),
        };
        self.confirm = Some(Confirm {
            title: i18n::tr("Not enough free space").into(),
            message,
            action: ConfirmAction::LowSpace(Box::new(l)),
            checkbox: None,
        });
    }

    /// Carries on after a low-space warning (checking again with `check`).
    fn resume(&mut self, r: Resume, check: bool) {
        match r {
            Resume::Open {
                doc,
                path,
                member,
                forced,
                size,
            } => self.spawn_open_job(doc, path, member, forced, size, check),
            Resume::Write(r) => self.begin_write(*r, check),
        }
    }

    /// Puts unpacked copies in `dir` from now on (`None`: the system temp folder).
    pub(crate) fn set_unpack_folder(&mut self, dir: Option<PathBuf>) {
        bigtext::decompress::set_unpack_dir(dir.clone());
        self.settings.unpack_dir = dir;
        self.persist_state();
    }

    pub fn active_doc(&mut self) -> Option<&mut Document> {
        self.docs.get_mut(self.active)
    }

    fn doc_mut(&mut self, id: u64) -> Option<&mut Document> {
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            return Some(&mut self.docs[i]);
        }
        // The other file of a side-by-side comparison.
        self.diff
            .as_mut()
            .and_then(|r| r.side.as_mut())
            .map(|s| &mut *s.doc)
            .filter(|d| d.id == id)
    }

    fn poll_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Opened { doc, result } => {
                    if let Some(path) = self.bom_wins(doc, &result) {
                        drop(result);
                        self.spawn_open(doc, path, None);
                        continue;
                    }
                    let waker = self.waker.clone();
                    let tx = self.tx.clone();
                    let mut folder = None;
                    if let Some(d) = self.doc_mut(doc) {
                        let unpacking = d.unpacking.take();
                        let reload = std::mem::take(&mut d.reloading);
                        // A save or an edit after the reload started takes precedence.
                        // Edits already present at an explicit "discard edits" are intentional.
                        if reload && (d.version != d.reload_version || d.save_job.is_some()) {
                            d.reload_prefix = None;
                            d.banner_after_reload = None;
                            d.reload_to_end = false;
                            if d.is_ready() && d.is_modified() {
                                d.banner = Some(Banner::ChangedOnDisk {
                                    deleted: result.is_err(),
                                    grown: result
                                        .as_ref()
                                        .is_ok_and(|o| o.source.len() > d.buf.source.len()),
                                });
                            }
                            continue;
                        }
                        match result {
                            Err(e) if reload => {
                                d.reload_prefix = None;
                                d.banner_after_reload = None;
                                d.reload_to_end = false;
                                d.banner = Some(Banner::Info(e));
                            }
                            Ok(o) => {
                                d.open_elapsed = Some(o.elapsed);
                                d.read_only = d.read_only || o.read_only;
                                d.path = Some(o.path.clone());
                                if let Some(m) = &o.member {
                                    let archive = o
                                        .unpacked
                                        .as_deref()
                                        .and_then(|p| p.file_name())
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    d.title = format!(
                                        "{archive} › {}",
                                        bigtext::decompress::member_file_name(m)
                                    );
                                    d.member = Some(m.clone());
                                }
                                if let (Some(orig), Some(kind)) = (&o.unpacked, o.columnar) {
                                    let name = orig
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    d.banner = Some(Banner::Info(if o.growing {
                                        d.growing = unpacking.clone();
                                        i18n::trf("Reading {name}: its first rows are shown and the rest appear as they are read (read-only).", &[("name", &name)])
                                    } else {
                                        columnar_banner(&name, kind)
                                    }));
                                    d.columnar = Some(kind);
                                }
                                if let Some(orig) =
                                    o.unpacked.clone().filter(|_| o.columnar.is_none())
                                {
                                    d.read_only = true;
                                    d.banner = Some(Banner::Info(if o.growing {
                                        d.growing = unpacking;
                                        i18n::trf("Unpacking {name}: the start is shown and the rest appears as it is unpacked (read-only).", &[("name", &d.title)])
                                    } else {
                                        i18n::trf(
                                            "Unpacked copy of {name} ({size}), read-only. To keep changes, turn off Edit → Read-only and use Save As.",
                                            &[("name", &d.title), ("size", &human_bytes(o.source.len()))],
                                        )
                                    }));
                                    d.unpacked_from = Some(orig);
                                    d.temporary = true;
                                }
                                let prefix = d.reload_prefix.take();
                                let follow_end = d.follow
                                    && (prefix.is_some() || std::mem::take(&mut d.reload_to_end));
                                if let Some(b) = d.banner_after_reload.take() {
                                    d.banner = Some(b);
                                }
                                d.file_read_only = o.read_only || d.temporary;
                                d.install(o.source, o.detected, prefix, waker.clone());
                                if let Some(opts) = d.pending_opts.take() {
                                    d.apply_opts(opts);
                                }
                                if o.columnar.is_some() {
                                    // Its rows: CSV as a table, JSON Lines as text.
                                    d.unpacked_from = o.unpacked.clone();
                                    d.temporary = true;
                                    d.read_only = true;
                                    d.table = document::table_by_default(&o.path);
                                }
                                if follow_end {
                                    let len = d.buf.len();
                                    d.set_caret(len, false);
                                }
                                if let Some(mut r) = d.restore.take() {
                                    d.pending_filter = r.filter.take();
                                    let len = d.buf.len();
                                    d.view.wrap = r.wrap;
                                    d.set_bookmarks(
                                        std::mem::take(&mut r.bookmarks),
                                        std::mem::take(&mut r.notes),
                                    );
                                    match r.line {
                                        _ if r.select.is_some() => {
                                            let (s, e) = r.select.unwrap_or_default();
                                            d.select(s.min(len), e.min(len));
                                            d.view.center();
                                        }
                                        None if r.end => d.set_caret(len, false),
                                        Some(line) => d.goto_line(line),
                                        None => {
                                            d.set_caret(r.caret.min(len), false);
                                            d.view.top = r.top.min(len);
                                            d.view.scroll_to_caret = false;
                                        }
                                    }
                                }
                                watch(d, tx, waker);
                                let opened = (!reload).then(|| d.title.clone());
                                // Standard input has no file to remember.
                                if !d.temporary || d.unpacked_from.is_some() {
                                    let p = d.unpacked_from.clone().unwrap_or(o.path);
                                    self.add_recent(&p);
                                }
                                if let Some(name) = opened {
                                    self.announce(i18n::trf("Opened {name}", &[("name", &name)]));
                                }
                            }
                            Err(e) if e == FOLDER => folder = d.path.clone(),
                            Err(e) => d.state = DocState::Failed(e),
                        }
                    } else if let Ok(o) = result
                        .as_ref()
                        .map(|o| (o.unpacked.is_some(), o.path.clone()))
                    {
                        // The tab was closed while its file was being unpacked.
                        drop(result);
                        if o.0 {
                            jobs::spawn("remove-unpacked", move || {
                                bigtext::decompress::remove_temp(&o.1)
                            });
                        }
                    }
                    // A folder: its tab goes, the side bar shows it.
                    if let Some(dir) = folder {
                        self.close_tab(doc, true);
                        self.open_folder(dir);
                    }
                }
                Msg::Found {
                    doc,
                    version,
                    found,
                    wrapped,
                } => self.on_found(doc, version, found, wrapped),
                Msg::MatchNumber {
                    doc,
                    version,
                    sel,
                    number,
                } => self.on_match_number(doc, version, sel, number),
                Msg::TempWritten(tw) => self.on_temp_written(*tw),
                Msg::Finalized(f) => self.on_finalized(*f),
                Msg::JobFailed { doc, msg } => self.on_job_failed(doc, msg),
                Msg::ReplaceBatch {
                    doc,
                    version,
                    batch,
                    count,
                } => self.on_replace_batch(doc, version, batch, count),
                Msg::ReplaceTooMany {
                    doc,
                    version,
                    matcher,
                    template,
                    range,
                } => self.on_replace_too_many(doc, version, matcher, template, range),
                Msg::Preview {
                    doc,
                    version,
                    seq,
                    items,
                    lines,
                } => self.on_preview(doc, version, seq, items, lines),
                Msg::LowSpace(l) => self.on_low_space(*l),
                Msg::Journaled {
                    doc,
                    version,
                    add_len,
                    ok,
                } => self.on_journaled(doc, version, add_len, ok),
                Msg::LinesRemoved(l) => self.on_lines_removed(*l),
                // The window came to the front in `logic` (see `to_front`).
                Msg::OpenRequest(s) => self.apply_start(*s),
                Msg::LinesTooMany {
                    doc,
                    version,
                    sel,
                    keep,
                } => self.on_lines_too_many(doc, version, sel, keep),
                Msg::ArchiveListed(a) => {
                    let (doc, archive, members) = *a;
                    self.on_archive_listed(doc, archive, members);
                }
                Msg::FileChanged(c) => {
                    let (tx, waker) = (self.tx.clone(), self.waker.clone());
                    if let Some(d) = self.doc_mut(c.doc) {
                        let quiet = !d.is_modified() && d.save_job.is_none() && !d.temporary;
                        if d.follow && quiet && !c.deleted && (c.shrunk || c.rotated) {
                            // Rotated (renamed away, or copied and truncated): follow the new file.
                            d.rotations += 1;
                            d.reload_to_end = true;
                            d.banner_after_reload = Some(Banner::Rotated(c.rotated_to.clone()));
                            reload(d, &tx, &waker, false);
                        } else if (d.follow || d.growing.is_some())
                            && c.grown
                            && !c.deleted
                            && !d.is_modified()
                            && d.save_job.is_none()
                        {
                            reload(d, &tx, &waker, true);
                        } else if d.is_ready() {
                            d.banner = Some(Banner::ChangedOnDisk {
                                deleted: c.deleted,
                                grown: c.grown,
                            });
                        }
                    }
                }
                Msg::Copied { doc, result, cut } => match result {
                    Ok(text) => {
                        let ctx = self.ctx_clone();
                        if let Some(ctx) = ctx {
                            ctx.copy_text(text);
                        }
                        if let Some((range, version)) = cut {
                            let cut_done = self.doc_mut(doc).is_some_and(|d| {
                                let ok = d.version == version && d.editable();
                                if ok {
                                    d.edit(range, &[], document::EditKind::Other);
                                }
                                ok
                            });
                            if !cut_done {
                                self.notify(
                                    i18n::tr("Copied. The document changed meanwhile, so nothing was cut.").into(),
                                    None,
                                );
                            }
                        }
                    }
                    Err(e) => self.error = Some(e),
                },
                Msg::Update(e) => self.on_update_event(e),
                Msg::RemoteOpened { doc, src, result } => self.remote_opened(doc, src, result),
                Msg::Error(e) => self.error = Some(e),
                Msg::AlertClicked => self.on_alert_clicked(),
                Msg::ColumnsDeleted(c) => self.on_columns_deleted(*c),
                Msg::TaskDone { id, outcome } => self.on_task_done(id, outcome),
                Msg::TextOp(r) => self.on_text_op(*r),
                Msg::CsvRewritten(c) => self.on_csv_rewritten(*c),
                Msg::TimeFound {
                    doc,
                    version,
                    result,
                } => self.on_time_found(doc, version, result),
                Msg::Aligned(a) => self.on_aligned(*a),
                Msg::JsonCrumb(m) => self.on_json_crumb(*m),
                Msg::Folds(m) => self.on_folds(*m),
                Msg::Unpacked(u) => self.on_unpacked(*u),
                Msg::LevelFound(f) => self.on_level_found(*f),
                Msg::CursorFound(f) => self.on_cursor_found(*f),
                Msg::BracketJump(j) => self.on_bracket_jump(*j),
                Msg::Json(j) => self.on_json(*j),
                Msg::MdParsed {
                    doc,
                    version,
                    anchor,
                    parsed,
                } => self.on_md_parsed(doc, version, anchor, parsed),
                Msg::TimeRange(r) => self.on_time_range(*r),
            }
        }
    }

    fn on_time_found(
        &mut self,
        doc: u64,
        version: u64,
        result: Result<u64, bigtext::timestamp::TimeError>,
    ) {
        let Some(g) = &mut self.goto else { return };
        if g.busy.take().is_none() {
            return;
        }
        match result {
            Ok(off) => {
                self.goto = None;
                if let Some(d) = self.doc_mut(doc).filter(|d| d.version == version) {
                    d.goto_offset(off);
                }
            }
            Err(bigtext::timestamp::TimeError::NoTimestamps) => {
                g.error =
                    Some(i18n::tr("No timestamps found at the start of the file's lines.").into())
            }
            Err(bigtext::timestamp::TimeError::Cancelled) => {}
        }
    }

    /// Live unpacking ended: the copy is whole (read the rest), cancelled or broken.
    fn on_unpacked(&mut self, u: Unpacked) {
        let (tx, waker) = (self.tx.clone(), self.waker.clone());
        let Some(d) = self.doc_mut(u.doc).filter(|d| d.growing.is_some()) else {
            // The tab was closed meanwhile.
            jobs::spawn("remove-unpacked", move || {
                bigtext::decompress::remove_temp(&u.temp)
            });
            return;
        };
        d.growing = None;
        let name = d
            .unpacked_from
            .as_deref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let banner = match u.result {
            Ok(Some(n)) => {
                if d.buf.len() != n && !d.reloading {
                    reload(d, &tx, &waker, true);
                }
                match d.columnar {
                    Some(kind) => columnar_banner(&name, kind),
                    None => i18n::trf("Unpacked copy of {name} ({size}), read-only. To keep changes, turn off Edit → Read-only and use Save As.", &[("name", &name), ("size", &human_bytes(n))]),
                }
            }
            Ok(None) if d.columnar.is_some() => i18n::trf(
                "Reading was cancelled; the first {size} of the rows of {name} are shown.",
                &[("size", &human_bytes(d.buf.len())), ("name", &name)],
            ),
            Ok(None) => i18n::trf(
                "Unpacking was cancelled; the first {size} of {name} are shown.",
                &[("size", &human_bytes(d.buf.len())), ("name", &name)],
            ),
            Err(e) => e,
        };
        if d.reloading {
            d.banner_after_reload = Some(Banner::Info(banner));
        } else {
            d.banner = Some(Banner::Info(banner));
        }
    }

    pub(crate) fn ctx_clone(&self) -> Option<egui::Context> {
        CTX.with(|c| c.borrow().clone())
    }

    pub(crate) fn close_tab(&mut self, id: u64, force: bool) {
        let Some(i) = self.docs.iter().position(|d| d.id == id) else {
            return;
        };
        if !force && self.docs[i].is_modified() {
            self.confirm = Some(Confirm {
                title: i18n::tr("Unsaved changes").into(),
                message: i18n::trf(
                    "“{name}” has unsaved changes. Close it anyway?",
                    &[("name", &self.docs[i].title)],
                ),
                action: ConfirmAction::CloseTab(id),
                checkbox: None,
            });
            return;
        }
        extras::remember(&mut self.file_opts, &self.docs[i]);
        let mut d = self.docs.remove(i);
        if self.diff.as_ref().is_some_and(|r| r.doc == id) {
            if let Some(r) = self.diff.take() {
                r.cancel.cancel();
            }
        }
        self.end_bin_compare(Some(id));
        d.cancel_jobs();
        d.watch_cancel.cancel();
        if let Some(j) = &d.save_job {
            j.cancel.cancel();
        }
        if let (Some(temp), true) = (d.path.clone(), d.temporary) {
            drop(d);
            jobs::spawn("remove-unpacked", move || {
                bigtext::decompress::remove_temp(&temp)
            });
        }
        if self.docs.is_empty() {
            self.new_doc();
        }
        self.active = self.active.min(self.docs.len() - 1);
        self.persist_state();
    }

    fn on_view_action(&mut self, a: text_view::ViewAction) {
        match a {
            // Esc that the text had no use for closes the find bar, then leaves zen mode.
            text_view::ViewAction::Escape => {
                if self.search.open {
                    self.search.open = false;
                } else if self.settings.zen {
                    self.settings.zen = false;
                }
            }
            text_view::ViewAction::CopyLarge { cut, len } => {
                if let Some(id) = self.docs.get(self.active).map(|d| d.id) {
                    self.copy_large(id, cut, len);
                }
            }
            text_view::ViewAction::Menu(m) => self.text_context_menu(m),
        }
    }

    /// Copies (or cuts) the selection of document `id`, `len` bytes, on a worker; asks first when
    /// it is very large.
    fn copy_large(&mut self, id: u64, cut: bool, len: u64) {
        if len > 100 * 1024 * 1024 {
            self.confirm = Some(Confirm {
                title: i18n::tr("Large copy").into(),
                message: i18n::trf(
                    "Copy {size} to the clipboard? This needs that much memory.",
                    &[("size", &human_bytes(len))],
                ),
                action: ConfirmAction::CopyLarge { doc: id, cut },
                checkbox: None,
            });
        } else {
            self.start_copy_job(id, cut);
        }
    }

    fn start_copy_job(&mut self, id: u64, cut: bool) {
        let Some(d) = self.menu_doc(id) else {
            return;
        };
        let (s, e) = d.selection();
        let cut = cut.then_some((s..e, d.version));
        let snap = d.buf.snapshot();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        jobs::spawn("copy", move || {
            let result = snap
                .read(s..e)
                .map(|b| snap.codec.decode_lossy(&b))
                .ok_or_else(|| i18n::tr("Could not read the selection").to_string());
            let _ = tx.send(Msg::Copied {
                doc: id,
                result,
                cut,
            });
            waker();
        });
    }

    fn open_dialog(&mut self) {
        if let Some(files) = crate::app::native_dialog::file()
            .set_title(i18n::tr("Open"))
            .pick_files()
        {
            for f in files {
                self.open_path(f);
            }
        }
    }

    /// File → Open in hex view…
    fn open_hex_dialog(&mut self) {
        if let Some(files) = crate::app::native_dialog::file()
            .set_title(i18n::tr("Open in hex view…").trim_end_matches('…'))
            .pick_files()
        {
            for f in files {
                self.open_path_hex(f);
            }
        }
    }

    /// Opens `path` in the hex view, or turns its open tab to it.
    pub(crate) fn open_path_hex(&mut self, path: PathBuf) {
        self.open_path(path);
        if let Some(d) = self.docs.get_mut(self.active) {
            d.show_hex();
        }
    }

    /// Opens `path`'s bytes as they are on disk in the hex view, for a byte comparison: an
    /// archive, a compressed or a Parquet file in a tab of its own, not unpacked.
    pub(crate) fn open_path_raw(&mut self, path: PathBuf) {
        let canon = std::path::absolute(&path).unwrap_or(path);
        let unpacks = bigtext::decompress::detect_archive(&canon).is_some()
            || bigtext::decompress::detect(&canon).is_some()
            || bigtext::columnar::detect(&canon).is_some();
        if !unpacks {
            return self.open_path_hex(canon);
        }
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.raw && d.path.as_deref().is_some_and(|p| same_path(p, &canon)))
        {
            self.active = i;
            return;
        }
        // Replace a pristine untitled tab, as opening a file does.
        if self.docs.len() == 1
            && self.docs[0].path.is_none()
            && !self.docs[0].is_modified()
            && self.docs[0].buf.is_empty()
        {
            self.docs.clear();
        }
        let id = self.alloc_id();
        let mut d = Document::loading(id, canon.clone());
        d.raw = true;
        d.show_hex();
        self.docs.push(d);
        self.active = self.docs.len() - 1;
        self.spawn_open(id, canon, None);
    }

    // ------------------------------------------------------------------------------------------
    // UI pieces.

    /// Opens the file again in `enc` (remembered for it), or detecting with `None`.
    fn reopen_with(&mut self, enc: Option<Encoding>) {
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let Some(path) = d.path.clone() else { return };
        if d.is_modified() {
            self.error = Some(
                i18n::tr("Save or discard your changes before reopening with another encoding.")
                    .into(),
            );
            return;
        }
        d.state = DocState::Loading;
        d.index_cancel.cancel();
        d.forced_enc = enc;
        let id = d.id;
        self.spawn_open(id, path, enc);
    }

    fn banner(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if d.hex && d.banner == Some(Banner::Binary) {
            d.banner = None;
        }
        let Some(b) = d.banner.clone() else { return };
        let mut open_rotated: Option<PathBuf> = None;
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(6.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    match &b {
                        Banner::Binary => {
                            ui.label(i18n::tr("This file looks binary."));
                            if ui.button(i18n::tr("Switch to hex view")).clicked() {
                                d.hex = true;
                                d.banner = None;
                            }
                        }
                        Banner::ChangedOnDisk { deleted, grown } => {
                            ui.label(if *deleted {
                                i18n::tr("The file was deleted or moved on disk.")
                            } else if *grown {
                                i18n::tr("The file grew on disk.")
                            } else {
                                i18n::tr("The file changed on disk.")
                            });
                            if !*deleted
                                && ui
                                    .button(i18n::tr(if d.is_modified() {
                                        "Reload (discard edits)"
                                    } else {
                                        "Reload"
                                    }))
                                    .clicked()
                            {
                                d.banner = None;
                                reload(d, &self.tx, &self.waker, false);
                                return;
                            }
                            if *grown
                                && !*deleted
                                && !d.is_modified()
                                && ui.button(i18n::tr("Follow")).clicked()
                            {
                                d.banner = None;
                                d.follow = true;
                                reload(d, &self.tx, &self.waker, true);
                                return;
                            }
                        }
                        Banner::Rotated(to) => {
                            ui.label(i18n::tr("The log was rotated; following the new file."));
                            if let Some(p) = to {
                                let name = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                if ui
                                    .button(i18n::trf("Open {file}", &[("file", &name)]))
                                    .on_hover_text(i18n::tr(
                                        "The file the earlier lines most likely went to",
                                    ))
                                    .clicked()
                                {
                                    open_rotated = Some(p.clone());
                                }
                            }
                        }
                        Banner::Info(s) => {
                            ui.label(s);
                        }
                        Banner::Error(s) => {
                            ui.colored_label(ui.visuals().error_fg_color, s);
                        }
                    }
                    if ui.button(i18n::tr("Dismiss")).clicked() {
                        d.banner = None;
                    }
                });
            });
        if let Some(p) = open_rotated {
            self.open_path(p);
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(g) = &mut self.goto {
            let mut open = true;
            let mut submit = false;
            let title = match g.mode {
                GotoMode::Line => "Go to line",
                GotoMode::Offset => "Go to byte offset",
                GotoMode::Time => "Go to time",
            };
            egui::Window::new(i18n::tr(title))
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut g.mode, GotoMode::Line, i18n::tr("Line"));
                        ui.radio_value(&mut g.mode, GotoMode::Offset, i18n::tr("Byte offset (dec or 0x hex)"));
                        ui.radio_value(&mut g.mode, GotoMode::Time, i18n::tr("Time"));
                    });
                    let hint = match g.mode {
                        GotoMode::Time => "14:32:05 · 2024-05-01 14:32:05",
                        GotoMode::Line => "1234 · 50% · +100 · -100 · $-100",
                        GotoMode::Offset => "4096 · 0x1F00 · 50% · +0x100 · $-4096",
                    };
                    let r = ui.add(egui::TextEdit::singleline(&mut g.text).hint_text(hint));
                    if g.focus {
                        r.request_focus();
                        g.focus = false;
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        submit = true;
                    }
                    if g.mode == GotoMode::Time {
                        ui.weak(i18n::tr("Jumps to the first line at or after this time (the log must be in time order)."));
                    } else {
                        ui.weak(i18n::tr("+N / -N: from the caret; $-N: from the end; 50%: a share of the file."));
                    }
                    if let Some(e) = &g.error {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                    ui.horizontal(|ui| {
                        if g.busy.is_some() {
                            ui.spinner();
                            ui.label(i18n::tr("Searching…"));
                        } else if ui.button(i18n::tr("Go")).clicked() {
                            submit = true;
                        }
                    });
                });
            if submit && g.busy.is_none() && g.mode == GotoMode::Time {
                match bigtext::timestamp::parse_input(g.text.trim()) {
                    Some(st) => {
                        g.error = None;
                        let cancel = CancelToken::new();
                        g.busy = Some(cancel.clone());
                        if let Some(d) = self.docs.get(self.active) {
                            let (snap, id, version) = (d.buf.snapshot(), d.id, d.version);
                            let tx = self.tx.clone();
                            let waker = self.waker.clone();
                            jobs::spawn("goto-time", move || {
                                let result = bigtext::timestamp::find_time(&snap, st, &cancel);
                                if !cancel.is_cancelled() {
                                    let _ = tx.send(Msg::TimeFound {
                                        doc: id,
                                        version,
                                        result,
                                    });
                                    waker();
                                }
                            });
                        }
                    }
                    None => {
                        g.error = Some(
                            i18n::tr("Enter a time like 14:32:05 or 2024-05-01 14:32:05").into(),
                        )
                    }
                }
            } else if submit && g.busy.is_none() {
                match goto::parse(&g.text, g.mode == GotoMode::Offset) {
                    Some(t) => {
                        if let Some(d) = self.docs.get_mut(self.active) {
                            d.goto_target(t);
                        }
                        self.goto = None;
                    }
                    None => g.error = Some(i18n::tr("Enter a number").into()),
                }
            } else if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
                if let Some(c) = &g.busy {
                    c.cancel();
                }
                self.goto = None;
            }
        }

        // In the find window instead where it came up there (see `search_window`); BigText's
        // window is still covered, so that nothing in it is clicked under the question.
        if !self.search.dialog_in_window {
            self.confirm_modal(ctx);
        } else {
            egui::Modal::new(egui::Id::new("dialog_in_find_window"))
                .frame(egui::Frame::NONE)
                .show(ctx, |_| {});
        }

        if let Some((doc, items, lines)) = &self.preview {
            let mut open = true;
            let mut jump = None;
            let same_doc = self.docs.get(self.active).map(|d| d.id) == Some(*doc);
            egui::Window::new(i18n::trf(
                "Replace preview (first {n})",
                &[("n", &items.len().to_string())],
            ))
            .open(&mut open)
            .default_size([640.0, 400.0])
            .show(ctx, |ui| {
                if items.is_empty() {
                    ui.label(i18n::tr("No matches."));
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("preview").striped(true).show(ui, |ui| {
                        for (i, (off, before, after)) in items.iter().enumerate() {
                            if ui
                                .link(format!("{}", lines.get(i).copied().unwrap_or(0)))
                                .clicked()
                            {
                                jump = Some(*off);
                            }
                            // ↵ and → exist in the monospace font only.
                            ui.monospace(before.replace('\n', "↵"));
                            ui.monospace("→");
                            ui.monospace(after.replace('\n', "↵"));
                            ui.end_row();
                        }
                    });
                });
            });
            if let (Some(off), true) = (jump, same_doc) {
                if let Some(d) = self.docs.get_mut(self.active) {
                    d.goto_offset(off);
                }
            }
            if !open {
                self.preview = None;
            }
        }

        if !self.search.dialog_in_window {
            self.error_modal(ctx);
        }

        if self.show_about {
            egui::Window::new(i18n::tr("About BigText"))
                .open(&mut self.show_about)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    about_contents(ui);
                });
        }
    }

    /// The confirmation, if one is open; gives the rectangle it took.
    pub(super) fn confirm_modal(&mut self, ctx: &egui::Context) -> Option<egui::Rect> {
        // 0 = cancel, 1 = primary, 2 = save (close-tab only)
        let mut decision = None;
        let c = self.confirm.as_mut()?;
        let is_close = matches!(c.action, ConfirmAction::CloseTab(_));
        let shown = egui::Modal::new(egui::Id::new("confirm")).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.heading(&c.title);
            ui.label(&c.message);
            if let Some((label, v)) = &mut c.checkbox {
                ui.checkbox(v, label.as_str());
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if is_close && ui.button(i18n::tr("Save")).clicked() {
                    decision = Some(2);
                }
                let primary = match c.action {
                    ConfirmAction::CloseTab(_) | ConfirmAction::Exit => "Discard",
                    ConfirmAction::SaveOverChanged(_) => "Save anyway",
                    ConfirmAction::ReplaceOnDisk { .. } => "Replace on disk",
                    ConfirmAction::CopyLarge { .. } => "Copy",
                    ConfirmAction::DeleteColumns { .. } => "Delete",
                    ConfirmAction::CsvRewrite { .. } => "Rewrite",
                    ConfirmAction::LowSpace(_) => "Continue",
                    ConfirmAction::LinesOnDisk { .. } => "Delete on disk",
                    ConfirmAction::TextOpOnDisk { .. } => "Change on disk",
                    ConfirmAction::ColumnEditOnDisk { .. } => "Fill on disk",
                    ConfirmAction::SortOnDisk { .. } => "Sort on disk",
                    ConfirmAction::Trash(_) if cfg!(windows) => "Move to the Recycle Bin",
                    ConfirmAction::Trash(_) => "Move to the Trash",
                };
                if ui.button(i18n::tr(primary)).clicked() {
                    decision = Some(1);
                }
                if matches!(&c.action, ConfirmAction::LowSpace(l) if matches!(l.resume, Resume::Open { .. })) && ui.button(i18n::tr("Choose folder…")).clicked() {
                    decision = Some(3);
                }
                let cancel = ui.button(i18n::tr("Cancel"));
                // Keyboard and screen reader users land in the dialog, on its safe choice.
                if ui.memory(|m| m.focused().is_none()) {
                    cancel.request_focus();
                }
                if cancel.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    decision = Some(0);
                }
            });
        });
        if let Some(dec) = decision {
            let c = self.confirm.take().unwrap();
            self.apply_confirm(ctx, dec, c);
        }
        Some(shown.response.rect)
    }

    /// The error, if one is shown; gives the rectangle it took.
    pub(super) fn error_modal(&mut self, ctx: &egui::Context) -> Option<egui::Rect> {
        let e = self.error.clone()?;
        let shown = egui::Modal::new(egui::Id::new("error")).show(ctx, |ui| {
            ui.heading(i18n::tr("Error"));
            ui.label(e);
            if ui.button(i18n::tr("OK")).clicked() {
                self.error = None;
            }
        });
        Some(shown.response.rect)
    }

    /// Carries out the answer to a confirmation: 0 = cancel, 1 = primary, 2 = save.
    fn apply_confirm(&mut self, ctx: &egui::Context, dec: u8, c: Confirm) {
        let checked = c.checkbox.as_ref().map(|x| x.1).unwrap_or(false);
        match (dec, c.action) {
            (2, ConfirmAction::CloseTab(id)) => {
                if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                    self.active = i;
                    self.save_and_close();
                }
            }
            (1, ConfirmAction::CloseTab(id)) => self.close_tab(id, true),
            (1, ConfirmAction::SaveOverChanged(request)) => self.begin_write(*request, true),
            (1, ConfirmAction::Exit) => {
                // The edits are discarded: so are their journals.
                self.instance = None;
                self.end_recovery();
                self.exit_confirmed = true;
                // BigText's window, also when the question was in the find window.
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
            }
            (1, ConfirmAction::CopyLarge { doc, cut }) => self.start_copy_job(doc, cut),
            (1, ConfirmAction::Trash(path)) => self.trash_now(path),
            (1, ConfirmAction::ReplaceOnDisk { doc }) => self.replace_on_disk(doc, checked),
            (
                1,
                ConfirmAction::DeleteColumns {
                    doc,
                    dialect,
                    cols,
                    on_disk,
                },
            ) => self.delete_columns(doc, dialect, cols, on_disk, checked),
            (
                1,
                ConfirmAction::CsvRewrite {
                    doc,
                    dialect,
                    rewrite,
                    on_disk,
                },
            ) => self.rewrite_csv(doc, dialect, rewrite, on_disk, checked),
            (1, ConfirmAction::LowSpace(l)) => self.resume(l.resume, false),
            (1, ConfirmAction::LinesOnDisk { doc, sel, keep }) => {
                self.lines_on_disk(doc, sel, keep, checked)
            }
            (
                1,
                ConfirmAction::ColumnEditOnDisk {
                    doc,
                    from,
                    cells,
                    gen,
                },
            ) => self.column_edit_on_disk(doc, from, cells, gen, checked),
            (1, ConfirmAction::SortOnDisk { doc, spec, eol }) => {
                if let Some(path) = self
                    .docs
                    .iter()
                    .find(|d| d.id == doc)
                    .and_then(|d| d.path.clone())
                {
                    self.start_write(doc, path, ops::WriteSpec::Sort { spec, eol }, checked);
                }
            }
            (1, ConfirmAction::TextOpOnDisk { doc, op, range }) => {
                if let Some(path) = self
                    .docs
                    .iter()
                    .find(|d| d.id == doc)
                    .and_then(|d| d.path.clone())
                {
                    self.start_write(doc, path, ops::WriteSpec::TextOp { op, range }, checked);
                }
            }
            (3, ConfirmAction::LowSpace(l)) => match crate::app::native_dialog::file()
                .set_title(i18n::tr("Folder for unpacked copies"))
                .pick_folder()
            {
                Some(dir) => {
                    self.set_unpack_folder(Some(dir));
                    self.resume(l.resume, true);
                }
                None => self.on_low_space(*l),
            },
            (_, ConfirmAction::LowSpace(l)) => {
                if let Resume::Open { doc, .. } = l.resume {
                    self.close_tab(doc, true);
                }
            }
            _ => {
                self.pending_replace = None;
                // Exit was cancelled: "Restart now" for an update no longer applies.
                self.update.restart = false;
            }
        }
    }

    fn perf_overlay(&self, ctx: &egui::Context) {
        if !self.settings.show_perf {
            return;
        }
        let d = self.docs.get(self.active);
        egui::Area::new(egui::Id::new("perf"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-20.0, -40.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.monospace(format!(
                        "frame {:.2} ms  avg {:.2}  max {:.2}",
                        self.frame.last_ms,
                        self.frame.avg(),
                        self.frame.max()
                    ));
                    if let Some(p) = bigtext::sysinfo::private_bytes() {
                        ui.monospace(format!("private memory {}", human_bytes(p)));
                    }
                    if let Some(d) = d {
                        ui.monospace(format!(
                            "index {} ({:.4}% of file)  pieces {}",
                            human_bytes(d.buf.index.memory_bytes() as u64),
                            d.buf.index.memory_bytes() as f64 * 100.0 / d.buf.len().max(1) as f64,
                            d.buf.piece_count()
                        ));
                        if let (Some(o), Some(fp)) = (d.open_elapsed, d.view.first_paint) {
                            ui.monospace(format!(
                                "open {:.1} ms, first paint {:.1} ms",
                                o.as_secs_f64() * 1e3,
                                fp.duration_since(d.opened_at).as_secs_f64() * 1e3
                            ));
                        }
                    }
                    if let Some(f) = self.first_frame {
                        ui.monospace(format!(
                            "startup → first frame {:.1} ms",
                            f.as_secs_f64() * 1e3
                        ));
                    }
                });
            });
    }

    fn writes_in_progress(&self) -> bool {
        self.docs
            .iter()
            .any(|d| d.save_job.is_some() || matches!(d.state, DocState::Finalizing(_)))
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if self.exit_after_jobs && !self.writes_in_progress() {
            // Ask again, now through the unsaved-changes check below: a save cancelled by the
            // close leaves its document modified, and other tabs may have edits too. An exit
            // the user already confirmed has `exit_confirmed` set and goes straight through.
            self.exit_after_jobs = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.writes_in_progress() {
            // Let a running save/replace cancel cleanly (temp file removed) or finish its
            // atomic swap before the process exits.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            for d in &self.docs {
                if let (Some(j), false) = (&d.save_job, matches!(d.state, DocState::Finalizing(_)))
                {
                    j.cancel.cancel();
                }
            }
            self.exit_after_jobs = true;
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.exit_confirmed {
            let n = self.docs.iter().filter(|d| d.is_modified()).count();
            let case = self.case.dirty && self.case.case.is_some();
            if n > 0 || case {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm = Some(Confirm {
                    title: i18n::tr("Unsaved changes").into(),
                    message: if n == 0 {
                        i18n::tr(
                            "The investigation case has unsaved changes. Exit and discard them?",
                        )
                        .into()
                    } else if case {
                        i18n::trf(
                            "{n} document(s) and the investigation case have unsaved changes. Exit and discard them?",
                            &[("n", &n.to_string())],
                        )
                    } else {
                        i18n::trf(
                            "{n} document(s) have unsaved changes. Exit and discard them?",
                            &[("n", &n.to_string())],
                        )
                    },
                    action: ConfirmAction::Exit,
                    checkbox: None,
                });
            } else {
                // Release the single-instance lock immediately so a re-launch while closing
                // opens a fresh window instead of connecting to this exiting process.
                self.instance = None;
                self.end_recovery();
                for d in &mut self.docs {
                    d.cancel_jobs();
                    d.watch_cancel.cancel();
                    if let Some(j) = &d.save_job {
                        // Cancelling removes the temp file; the original is untouched.
                        j.cancel.cancel();
                    }
                }
            }
        }
    }
}

/// Turns the split view on (second pane starts at the same position) or off.
pub(super) fn toggle_split(d: &mut Document) {
    if d.split.take().is_none() {
        d.split = Some(document::PaneView {
            top: d.view.top,
            scroll_x: d.view.scroll_x,
            ..Default::default()
        });
    }
    d.active_pane = 0;
}

/// Starts a background watcher that reports size/mtime changes and deletion of the file.
pub(super) fn watch(d: &mut Document, tx: Sender<Msg>, waker: Waker) {
    d.watch_cancel.cancel();
    let cancel = CancelToken::new();
    d.watch_cancel = cancel.clone();
    let Some(path) = d.path.clone() else { return };
    let (len0, mtime0) = (d.buf.source.len(), d.buf.source.modified());
    let id = d.id;
    jobs::spawn("watch", move || {
        let id0 = bigtext::file::file_id(&path);
        let mut last = None;
        // A path that vanishes counts as deleted after two looks (a rotation renames it away
        // and creates it again in between); it is still watched for coming back.
        let mut missing = 0;
        while !cancel.is_cancelled() {
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(100));
                if cancel.is_cancelled() {
                    return;
                }
            }
            let (len, mtime) = match std::fs::metadata(&path) {
                Ok(m) => {
                    missing = 0;
                    (m.len(), m.modified().ok())
                }
                Err(_) => {
                    missing += 1;
                    if missing < 2 {
                        continue;
                    }
                    (0, None)
                }
            };
            let deleted = missing >= 2;
            let file = if deleted {
                None
            } else {
                bigtext::file::file_id(&path)
            };
            let rotated = matches!((id0, file), (Some(a), Some(b)) if a != b);
            let shrunk = !deleted && len < len0;
            let changed = deleted || rotated || len != len0 || mtime != mtime0;
            let state = (deleted, rotated, len, mtime);
            if changed && last != Some(state) {
                last = Some(state);
                let rotated_to = if rotated || shrunk {
                    bigtext::file::rotated_sibling(&path, std::time::SystemTime::now())
                } else {
                    None
                };
                let c = FileChange {
                    doc: id,
                    deleted,
                    grown: !deleted && !rotated && len > len0,
                    shrunk,
                    rotated,
                    rotated_to,
                };
                let _ = tx.send(Msg::FileChanged(Box::new(c)));
                waker();
            }
        }
    });
}

/// Following reads a file in chunks rather than mapped (or, on Unix, read in blocks on the
/// calling thread): the writer can then truncate it (copytruncate rotation) on Windows, and the
/// loader keeps up with a growing file.
pub(super) fn follow_chunked(d: &mut Document, tx: &Sender<Msg>, waker: &Waker) {
    if d.follow
        && d.is_ready()
        && (d.buf.source.is_mmap() || d.buf.source.is_pread())
        && !d.reloading
        && !d.temporary
        && !d.is_modified()
        && d.save_job.is_none()
    {
        reload(d, tx, waker, true);
    }
}

/// Reopens the document from disk. With `append`, the file is assumed to have only grown, so
/// the existing line index is carried over and indexing resumes where it stopped.
pub(super) fn reload(d: &mut Document, tx: &Sender<Msg>, waker: &Waker, append: bool) {
    // Only one outstanding read may consume the pending reload state. The new
    // watcher compares the reopened file with the latest metadata after installation.
    if d.reloading || !d.is_ready() || d.save_job.is_some() {
        return;
    }
    let Some(path) = d.path.clone() else { return };
    d.reload_version = d.version;
    d.reload_prefix = if append {
        Some(d.buf.index.prefix_checkpoints(d.buf.source.len()))
    } else {
        None
    };
    let enc = d.buf.codec.enc;
    let id = d.id;
    let tx = tx.clone();
    let waker = waker.clone();
    let mode = if d.follow || d.growing.is_some() {
        OpenMode::Chunked
    } else {
        OpenMode::Auto
    };
    d.reloading = true;
    jobs::spawn("reload", move || {
        let result = open_worker(&path, Some(enc), mode);
        let _ = tx.send(Msg::Opened { doc: id, result });
        waker();
    });
}

thread_local! {
    static CTX: std::cell::RefCell<Option<egui::Context>> = const { std::cell::RefCell::new(None) };
}

/// Author and project links shown in Help > About.
pub const AUTHOR: &str = "Erkin Pardayev";
pub const AUTHOR_LINKS: &[(&str, &str, &str)] = &[
    (
        "GitHub",
        "github.com/Erkinbek",
        "https://github.com/Erkinbek",
    ),
    (
        "Repository",
        "github.com/Erkinbek/bigtext",
        "https://github.com/Erkinbek/bigtext",
    ),
    ("Telegram", "@ErkinPardayev", "https://t.me/ErkinPardayev"),
    (
        "E-mail",
        "erkin.pardayev@gmail.com",
        "mailto:erkin.pardayev@gmail.com",
    ),
];

fn about_contents(ui: &mut egui::Ui) {
    ui.vertical_centered(|ui| {
        ui.heading("BigText");
        ui.label(i18n::trf(
            "Version {v}",
            &[("v", env!("CARGO_PKG_VERSION"))],
        ));
        ui.label(i18n::tr("A fast, non-freezing large-file text editor."));
    });
    ui.separator();
    egui::Grid::new("author")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            ui.strong(i18n::tr("Author"));
            ui.label(AUTHOR);
            ui.end_row();
            for (label, text, url) in AUTHOR_LINKS {
                ui.strong(i18n::tr(label));
                ui.hyperlink_to(*text, *url);
                ui.end_row();
            }
        });
    ui.separator();
    ui.small(i18n::tr(
        "Licensed under the MIT license. Built with Rust and egui.",
    ));
}

impl BigTextApp {
    pub(crate) fn test_has_confirm(&self) -> bool {
        self.confirm.is_some()
    }
    pub(crate) fn test_error(&self) -> Option<String> {
        self.error.clone()
    }
    pub(crate) fn test_force_exit(&mut self) {
        self.exit_confirmed = true;
        self.confirm = None;
    }
    /// Answers the open confirmation with its primary button.
    pub(crate) fn test_accept_confirm(&mut self) {
        if let (Some(c), Some(ctx)) = (self.confirm.take(), self.ctx_clone()) {
            self.apply_confirm(&ctx, 1, c);
        }
    }
    pub(crate) fn test_close(&mut self, id: u64) {
        self.close_tab(id, true);
    }
    /// The settings as the next start reads them back.
    pub(crate) fn test_state_round_trip(&self) -> extras::Persisted {
        extras::parse(&extras::serialize(&self.persisted()))
    }
    pub(crate) fn test_reopen_with(&mut self, enc: Option<Encoding>) {
        self.reopen_with(enc);
    }
    /// Takes the files of later launches (see `instance`).
    pub(crate) fn start_instance_server(&mut self, lock: PathBuf) {
        self.instance = crate::instance::serve_app(
            lock,
            self.tx.clone(),
            self.waker.clone(),
            self.to_front.clone(),
            self.raiser.clone(),
        );
    }

    pub(crate) fn test_ctx(&self) -> Option<egui::Context> {
        self.ctx_clone()
    }
    /// The title of the confirmation being asked, if any.
    pub(crate) fn test_confirm_title(&self) -> Option<String> {
        self.confirm.as_ref().map(|c| c.title.clone())
    }
    pub(crate) fn test_cancel_confirm(&mut self) {
        self.confirm = None;
    }

    pub(crate) fn test_properties_sha(&mut self) {
        self.start_sha();
    }
    pub(crate) fn test_dismiss(&mut self) {
        self.error = None;
        self.confirm = None;
    }
}

impl eframe::App for BigTextApp {
    /// Runs before every `ui`, and also while the window is minimized, when eframe calls no
    /// `ui` at all: messages wait for `ui`, so a file handed over by a later launch would wait
    /// until the user brought the window back. Here the window comes back by itself, and the
    /// next `ui` opens the file.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        bigtext::text::bidi::set_enabled(self.settings.bidi);
        if self.to_front.swap(false, Ordering::AcqRel) {
            // To the front, as far as the system lets it.
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
            ctx.request_repaint();
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(t) = &mut self.self_test {
            t.inject(raw_input);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        native_dialog::remember(frame);
        let ctx = ui.ctx().clone();
        CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));
        self.track_jumps();
        self.poll_messages();
        self.run_pending_diff();
        self.run_pending_bin();
        self.sync_side_doc();
        self.handle_close_request(&ctx);
        fonts::refresh(&ctx, self.settings.font_path.as_deref());

        // Dropped files.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for p in dropped {
            self.open_path(p);
        }

        if let Some(mut b) = self.bench.take() {
            b.before_frame(self, &ctx);
            self.bench = Some(b);
        }
        if let Some(mut t) = self.self_test.take() {
            t.before_frame(self, &ctx);
            self.self_test = Some(t);
        }

        self.update_tick();
        self.welcome_tick();
        self.theme_tick(&ctx);
        let modal_open = self.run_cmd.open
            || self.goto.is_some()
            || self.clips.open.is_some()
            || self.switcher.is_some()
            || self.files.open
            || self.export.is_open()
            || self.csv.rename.is_some()
            || self.palette.is_some()
            || self.quick_open.is_some()
            || self.file_ops.dialog.is_some()
            || self.remote.open
            || self.symbols_open()
            || self.shortcuts_ui.capturing.is_some()
            || self.confirm.is_some()
            || self.error.is_some()
            || self.update.dialog_open()
            || self.welcome.whats_new.is_some()
            || self.ai.confirm.is_some();
        if !modal_open {
            self.shortcuts(&ctx);
            // The mouse's back and forward buttons.
            let (back, forward) = ctx.input(|i| {
                (
                    i.pointer.button_pressed(egui::PointerButton::Extra1),
                    i.pointer.button_pressed(egui::PointerButton::Extra2),
                )
            });
            if back {
                self.nav_back();
            }
            if forward {
                self.nav_forward();
            }
        }
        self.switcher_keys(&ctx);
        self.paste_history_keys(&ctx);
        self.track_mru();

        for d in &mut self.docs {
            d.tick();
            d.refine_goto();
            follow_chunked(d, &self.tx, &self.waker);
        }
        self.journal_tick();
        self.apply_pending_journal();
        self.preview_tick();
        if let Some(s) = self.diff.as_mut().and_then(|r| r.side.as_mut()) {
            s.doc.tick();
        }
        self.run_pending_find();
        self.run_pending_filters();
        self.announce_results();
        self.json_crumb_tick(&ctx);
        self.folder_tick(&ctx);
        self.remote_tick();
        self.alerts_tick(&ctx);
        self.records_tick();
        self.ai_tick();
        self.hl_tick();
        self.sync_diff_marks();

        self.fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        self.track_window(&ctx);
        let zen = self.settings.zen;
        if zen {
            self.zen_menu(&ctx);
        } else {
            egui::Panel::top("menu").show(ui, |ui| self.menu_bar(ui));
            if self.settings.toolbar {
                egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
            }
            // The status bar under everything, the side bar beside the tabs and the text.
            egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
            if self.folder.visible && self.folder.root.is_some() {
                egui::Panel::left("folder")
                    .resizable(true)
                    .default_size(240.0)
                    .min_size(120.0)
                    .max_size(side_panel_max(ui))
                    .show(ui, |ui| self.folder_panel(ui));
            }
            egui::Panel::top("tabs").show(ui, |ui| self.tab_bar(ui));
            // Under the tabs: it comes and goes with the tab, and the tabs stay in place.
            if self.csv_bar_visible() {
                egui::Panel::top("csvbar").show(ui, |ui| self.csv_bar(ui));
            }
            if self.md_bar_visible() {
                egui::Panel::top("mdbar").show(ui, |ui| self.md_bar(ui));
            }
        }
        self.match_count_tick();
        self.md_parse_tick();
        // The compact bar or the window. Both are drawn before the text, so the find field has
        // Esc first: the text would otherwise take the focus the field gives up on Esc and drop
        // the selection with the same key (the window shares the text's input where the backend
        // shows it inside BigText's window).
        if self.search.open && self.settings.find_bar {
            egui::Panel::top("search").show(ui, |ui| self.search_panel(ui));
        } else {
            // Under a dialog the window (a window of its own, which the dialog does not cover)
            // is greyed out like the rest of BigText.
            self.search_window(&ui.ctx().clone(), !modal_open);
        }
        if self.level_bar_visible() && !zen {
            egui::Panel::top("levels").show(ui, |ui| self.level_bar(ui));
        }
        if self.search.show_results
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.results.is_some())
        {
            egui::Panel::bottom("results")
                .resizable(true)
                .default_size(220.0)
                .show(ui, |ui| self.results_panel(ui));
        }
        if self.search.show_filter
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.filter.is_some())
        {
            egui::Panel::bottom("filter")
                .resizable(true)
                .default_size(260.0)
                .show(ui, |ui| self.filter_panel(ui));
        }
        if self.files.results.is_some() {
            egui::Panel::bottom("files")
                .resizable(true)
                .default_size(240.0)
                .show(ui, |ui| self.files_panel(ui));
        }
        if self.timeline.open
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.timeline.is_some())
        {
            egui::Panel::bottom("timeline")
                .resizable(true)
                .default_size(170.0)
                .show(ui, |ui| self.timeline_panel(ui));
        }
        if self.json_diff.open
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.json_diff.is_some())
        {
            egui::Panel::bottom("json-diff")
                .resizable(true)
                .default_size(180.0)
                .show(ui, |ui| self.json_diff_panel(ui));
        }
        if self.json_check.open
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.json_check.is_some())
        {
            egui::Panel::bottom("json-check")
                .resizable(true)
                .default_size(160.0)
                .show(ui, |ui| self.json_check_panel(ui));
        }
        if self.chart.open
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.chart.is_some())
        {
            egui::Panel::bottom("chart")
                .resizable(true)
                .default_size(200.0)
                .show(ui, |ui| self.chart_panel(ui));
        }
        if self.problems.open
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.problems.is_some())
        {
            egui::Panel::bottom("problems")
                .resizable(true)
                .default_size(180.0)
                .show(ui, |ui| self.problems_panel(ui));
        }
        if self.gaps.open && self.docs.get(self.active).is_some_and(|d| d.gaps.is_some()) {
            egui::Panel::bottom("gaps")
                .resizable(true)
                .default_size(160.0)
                .show(ui, |ui| self.gaps_panel(ui));
        }
        if self.diff.is_some() {
            egui::Panel::bottom("diff")
                .resizable(true)
                .default_size(200.0)
                .show(ui, |ui| self.diff_panel(ui));
        }
        if self.bin_compare.is_some() {
            egui::Panel::bottom("bin-compare")
                .resizable(true)
                .default_size(200.0)
                .show(ui, |ui| self.bin_compare_panel(ui));
        }
        if self.only_in.is_some() {
            egui::Panel::bottom("only-in")
                .resizable(true)
                .default_size(220.0)
                .show(ui, |ui| self.only_in_panel(ui));
        }
        if self
            .docs
            .get(self.active)
            .is_some_and(|d| d.banner.is_some())
        {
            egui::Panel::top("banner")
                .show_separator_line(false)
                .show(ui, |ui| self.banner(ui));
        }

        if self.json_open
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.is_ready() && !d.hex)
        {
            egui::Panel::left("json")
                .resizable(true)
                .default_size(320.0)
                .max_size(side_panel_max(ui))
                .show(ui, |ui| self.json_panel(ui));
        }
        if self.ai.open {
            egui::Panel::right("ai")
                .resizable(true)
                .default_size(380.0)
                .min_size(240.0)
                .max_size(side_panel_max(ui))
                .show(ui, |ui| self.ai_panel(ui));
        }
        if self.fields.open
            && self
                .docs
                .get(self.active)
                .is_some_and(|d| d.is_ready() && !d.hex)
        {
            egui::Panel::left("fields")
                .resizable(true)
                .default_size(300.0)
                .max_size(side_panel_max(ui))
                .show(ui, |ui| self.fields_panel(ui));
        }

        // Over the empty document of a fresh start; typing goes on to the document below.
        if self.welcome_visible() {
            let editor = ui.available_rect_before_wrap();
            self.welcome_ui(&ctx, editor);
        }
        let mut actions = Vec::new();
        let mut table_actions = Vec::new();
        let mut md_actions = Vec::new();
        let hl = self.view_highlights(ui.visuals().dark_mode);
        let link_partner = self.linked_partner();
        let font_size = &mut self.settings.font_size;
        let syntax = self.settings.syntax;
        let show_ws = text_view::ShowWs {
            text: self.settings.show_ws,
            code: self.settings.show_ws_code,
            breaks: self.settings.show_breaks,
        };
        let show_gutter = self.settings.show_gutter;
        let column_ruler = self.settings.column_ruler;
        let (wrap_column, ruler) = (
            self.settings.wrap_column.map(usize::from),
            self.settings.ruler.map(usize::from),
        );
        let menu_shown = !self.context_entries.is_empty();
        let mut hex_notice = None;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            // Two linked logs side by side; the right one follows and takes no keys.
            if let Some(pi) = link_partner {
                let (a, b) = time_link::pair_mut(&mut self.docs, self.active, pi);
                let full = ui.available_rect_before_wrap();
                let mid = full.center().x.round();
                let left = egui::Rect::from_min_max(full.min, egui::pos2(mid - 2.0, full.bottom()));
                let right = egui::Rect::from_min_max(egui::pos2(mid + 2.0, full.top()), full.max);
                ui.painter().vline(
                    mid,
                    full.y_range(),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                for (d, rect, focus) in [(a, left, !modal_open), (b, right, false)] {
                    let lang = if syntax {
                        d.effective_lang()
                    } else {
                        crate::view::highlight::Lang::Plain
                    };
                    let mut env = text_view::ViewEnv {
                        font_size: &mut *font_size,
                        highlight: &hl,
                        actions: &mut actions,
                        focus,
                        keys: !menu_shown,
                        menu: !modal_open,
                        lang,
                        pane: 0,
                        show_ws,
                        show_gutter,
                        column_ruler,
                        wrap_column,
                        ruler,
                        diff: None,
                    };
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                        text_view::show(ui, d, &mut env)
                    });
                }
                return;
            }
            if let Some(d) = self.docs.get_mut(self.active) {
                if d.hex && d.is_ready() {
                    // In a byte comparison, the other file beside it.
                    let cmp = self.bin_compare.as_ref().filter(|r| r.doc == d.id);
                    let data = cmp.map(|r| r.data.lock().unwrap());
                    let b_name = cmp.map(|r| {
                        r.other
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    });
                    let a_name = d.title.clone();
                    let against = data.as_deref().and_then(|g| {
                        Some(hex_view::Against {
                            other: g.other.as_deref()?,
                            ranges: &g.ranges,
                            names: [&a_name, b_name.as_deref().unwrap_or("")],
                        })
                    });
                    hex_notice = hex_view::show(ui, d, *font_size, !modal_open, against);
                } else if d.table && d.is_ready() {
                    let mut env = table_view::TableEnv {
                        font_size,
                        focus: !modal_open,
                        show_gutter,
                        actions: &mut table_actions,
                    };
                    table_view::show(ui, d, &mut env);
                } else if d.md.mode == md_view::MdMode::Preview && d.is_ready() {
                    let read_only = d.read_only;
                    let mut env = md_view::MdEnv {
                        font_size,
                        actions: &mut md_actions,
                        is_split: false,
                        read_only,
                    };
                    md_view::show(ui, d, &mut env);
                } else if d.md.mode == md_view::MdMode::Split && d.is_ready() {
                    let lang = if syntax {
                        d.effective_lang()
                    } else {
                        crate::view::highlight::Lang::Plain
                    };
                    let full = ui.available_rect_before_wrap();
                    let sep_w = 5.0;
                    let ratio = d.md.split_ratio.clamp(0.2, 0.8);
                    let split_x = (full.left() + full.width() * ratio).round();
                    let left = egui::Rect::from_min_max(
                        full.min,
                        egui::pos2(
                            (split_x - sep_w * 0.5).max(full.left() + 80.0),
                            full.bottom(),
                        ),
                    );
                    let sep = egui::Rect::from_min_max(
                        egui::pos2(left.right(), full.top()),
                        egui::pos2((left.right() + sep_w).min(full.right()), full.bottom()),
                    );
                    let right =
                        egui::Rect::from_min_max(egui::pos2(sep.right(), full.top()), full.max);
                    let sep_resp = ui.interact(
                        sep,
                        ui.id().with(("md_split_sep", d.id)),
                        egui::Sense::click_and_drag(),
                    );
                    if sep_resp.hovered() || sep_resp.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                    if sep_resp.dragged() && full.width() > 160.0 {
                        if let Some(pos) = ui.ctx().pointer_interact_pos() {
                            d.md.split_ratio =
                                ((pos.x - full.left()) / full.width()).clamp(0.2, 0.8);
                        }
                    }
                    ui.painter().vline(
                        sep.center().x,
                        full.y_range(),
                        if sep_resp.hovered() || sep_resp.dragged() {
                            ui.visuals().widgets.hovered.bg_stroke
                        } else {
                            ui.visuals().widgets.noninteractive.bg_stroke
                        },
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                        let mut env = text_view::ViewEnv {
                            font_size: &mut *font_size,
                            highlight: &hl,
                            actions: &mut actions,
                            focus: !modal_open,
                            keys: true,
                            menu: !modal_open,
                            lang,
                            pane: 0,
                            show_ws,
                            show_gutter,
                            column_ruler,
                            wrap_column,
                            ruler,
                            diff: None,
                        };
                        text_view::show(ui, d, &mut env);
                    });
                    let read_only = d.read_only;
                    ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
                        let mut env = md_view::MdEnv {
                            font_size: &mut *font_size,
                            actions: &mut md_actions,
                            is_split: true,
                            read_only,
                        };
                        md_view::show(ui, d, &mut env);
                    });
                } else {
                    let lang = if syntax {
                        d.effective_lang()
                    } else {
                        crate::view::highlight::Lang::Plain
                    };
                    let side = match &mut self.diff {
                        Some(r) if self.side_by_side && r.doc == d.id && r.side.is_some() => {
                            Some(r)
                        }
                        _ => None,
                    };
                    match (side, d.split.take()) {
                        (Some(r), split) => {
                            d.split = split;
                            let mut env = text_view::ViewEnv {
                                font_size,
                                highlight: &hl,
                                actions: &mut actions,
                                focus: !modal_open,
                                keys: true,
                                menu: !modal_open,
                                lang,
                                pane: 0,
                                show_ws,
                                show_gutter,
                                column_ruler,
                                wrap_column,
                                ruler,
                                diff: None,
                            };
                            extras::show_side_by_side(ui, d, r, &mut env);
                        }
                        (None, None) => {
                            let mut env = text_view::ViewEnv {
                                font_size,
                                highlight: &hl,
                                actions: &mut actions,
                                focus: !modal_open,
                                keys: true,
                                menu: !modal_open,
                                lang,
                                pane: 0,
                                show_ws,
                                show_gutter,
                                column_ruler,
                                wrap_column,
                                ruler,
                                diff: None,
                            };
                            text_view::show(ui, d, &mut env);
                        }
                        (None, Some(mut pane)) => {
                            // Two panes over the same document: independent scrolling, shared caret.
                            let full = ui.available_rect_before_wrap();
                            let mid = full.center().y;
                            let top = egui::Rect::from_min_max(
                                full.min,
                                egui::pos2(full.right(), mid - 2.0),
                            );
                            let bottom = egui::Rect::from_min_max(
                                egui::pos2(full.left(), mid + 2.0),
                                full.max,
                            );
                            ui.painter().hline(
                                full.x_range(),
                                mid,
                                ui.visuals().widgets.noninteractive.bg_stroke,
                            );
                            ui.scope_builder(egui::UiBuilder::new().max_rect(top), |ui| {
                                let mut env = text_view::ViewEnv {
                                    font_size: &mut *font_size,
                                    highlight: &hl,
                                    actions: &mut actions,
                                    focus: !modal_open,
                                    keys: true,
                                    menu: !modal_open,
                                    lang,
                                    pane: 0,
                                    show_ws,
                                    show_gutter,
                                    column_ruler,
                                    wrap_column,
                                    ruler,
                                    diff: None,
                                };
                                text_view::show(ui, d, &mut env);
                            });
                            pane.swap_with(&mut d.view);
                            ui.scope_builder(egui::UiBuilder::new().max_rect(bottom), |ui| {
                                let mut env = text_view::ViewEnv {
                                    font_size: &mut *font_size,
                                    highlight: &hl,
                                    actions: &mut actions,
                                    focus: !modal_open,
                                    keys: true,
                                    menu: !modal_open,
                                    lang,
                                    pane: 1,
                                    show_ws,
                                    show_gutter,
                                    column_ruler,
                                    wrap_column,
                                    ruler,
                                    diff: None,
                                };
                                text_view::show(ui, d, &mut env);
                            });
                            pane.swap_with(&mut d.view);
                            d.split = Some(pane);
                        }
                    }
                }
            }
        });
        if let Some(n) = hex_notice {
            self.notify(n, None);
        }
        self.context_entries.clear();
        for a in table_actions {
            self.on_table_action(a);
        }
        if !md_actions.is_empty() {
            self.on_md_actions(&ctx, md_actions);
        }
        self.sync_link(&ctx);
        if self
            .docs
            .get_mut(self.active)
            .is_some_and(|d| std::mem::take(&mut d.table_state.layout_changed))
        {
            self.persist_state();
        }
        for a in actions {
            self.on_view_action(a);
        }

        self.dialogs(&ctx);
        self.update_dialog(&ctx);
        self.whats_new_ui(&ctx);
        self.marks_window(&ctx);
        self.export_windows(&ctx);
        self.csv_windows(&ctx);
        self.merge_window(&ctx);
        self.run_command_window(&ctx);
        self.find_in_files_window(&ctx);
        self.switcher_window(&ctx);
        self.portable_window(&ctx);
        self.id_patterns_window(&ctx);
        self.time_range_window(&ctx);
        self.patterns_window(&ctx);
        self.ai_settings_window(&ctx);
        self.ai_confirm_window(&ctx);
        self.ai_regex_window(&ctx);
        self.log_report_window(&ctx);
        self.values_window(&ctx);
        self.join_window(&ctx);
        self.table_compare_window(&ctx);
        self.compare_texts_window(&ctx);
        self.only_in_window(&ctx);
        self.archive_window(&ctx);
        self.unpack_dir_window(&ctx);
        self.properties_window(&ctx);
        self.recovery_window(&ctx);
        self.text_result_window(&ctx);
        self.column_editor_window(&ctx);
        self.paste_history_window(&ctx);
        self.pivot_window(&ctx);
        self.derive_window(&ctx);
        self.json_fields_window(&ctx);
        self.palette_window(&ctx);
        self.quick_open_window(&ctx);
        self.file_ops_window(&ctx);
        self.remote_window(&ctx);
        self.log_sources_window(&ctx);
        self.alerts_window(&ctx);
        self.log_formats_window(&ctx);
        self.bookmarks_window(&ctx);
        self.compare_logs_window(&ctx);
        self.case_window(&ctx);
        self.traces_window(&ctx);
        self.columnar_window(&ctx);
        self.sql_dump_window(&ctx);
        self.share_window(&ctx);
        self.symbols_window(&ctx);
        self.shortcuts_window(&ctx);
        self.fonts_window(&ctx);
        self.perf_overlay(&ctx);
        self.record_copies(&ctx);

        let title = match self.docs.get(self.active) {
            Some(d) => format!(
                "{}{} — BigText",
                d.title,
                if d.is_modified() { " ●" } else { "" }
            ),
            None => "BigText".into(),
        };
        // Only when it changes: every viewport command asks for another frame, so sending the
        // title each frame kept an idle window repainting as fast as it could.
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }

        // Keep repainting while background work is visible in the UI.
        let busy = self.docs.iter().any(|d| {
            (d.is_ready() && !d.buf.index.is_done() && !d.buf.source.is_remote())
                || matches!(d.state, DocState::Loading | DocState::Finalizing(_))
                || d.save_job.is_some()
                || d.find_job.is_some()
                || d.results.as_ref().is_some_and(|r| r.is_running())
                || d.filter.as_ref().is_some_and(|r| r.is_running())
                || d.timeline.as_ref().is_some_and(|t| t.is_running())
                || d.gaps.as_ref().is_some_and(|g| g.is_running())
                || d.patterns.as_ref().is_some_and(|p| p.is_running())
                || d.log_report.as_ref().is_some_and(|r| r.is_running())
                || d.sql_dump.as_ref().is_some_and(|r| r.is_running())
                || d.problems.as_ref().is_some_and(|p| p.is_running())
                || d.chart.as_ref().is_some_and(|c| c.is_running())
                || d.json_check.as_ref().is_some_and(|j| j.is_running())
                || d.json_diff.as_ref().is_some_and(|j| j.is_running())
        }) || !self.tasks.is_empty()
            || self.files.is_running();
        if busy {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        let ms = t0.elapsed().as_secs_f32() * 1000.0;
        self.frame.push(ms);
        if self.first_frame.is_none() {
            self.first_frame = Some(self.process_start.elapsed());
            // End X11 launch feedback (the spinning busy cursor from StartupNotify=true) off the
            // UI thread as soon as the window has drawn its first frame, since winit does not set
            // `_NET_STARTUP_ID` on X11 windows.
            #[cfg(target_os = "linux")]
            jobs::spawn("startup-notify", crate::startup_notify::finish);
        }
        if let Some(mut b) = self.bench.take() {
            b.after_frame(self, &ctx, ms);
            self.bench = Some(b);
        }
        if let Some(t) = &mut self.self_test {
            t.after_frame(&ctx, ms);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Release the single-instance lock before saving state or tearing down the window.
        self.instance = None;
        // Written before the process ends, the window's last place too (a save on a worker
        // thread could be cut short); a restart after an update restores this session.
        if self.persist {
            extras::save_now(self.persisted());
        }
        self.raiser.close();
        notify::hide();
        self.apply_update_on_exit();
        self.remove_compare_temps();
        self.end_bin_compare(None);
        // Unpacked copies are deleted once nothing maps them any more.
        let temps: Vec<PathBuf> = self
            .docs
            .iter()
            .filter(|d| d.temporary)
            .filter_map(|d| d.path.clone())
            .collect();
        if !temps.is_empty() {
            for d in &mut self.docs {
                d.cancel_jobs();
                d.watch_cancel.cancel();
            }
            self.docs.clear();
            for t in temps {
                for _ in 0..20 {
                    if std::fs::remove_file(&t).is_ok() || !t.exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                if let Some(dir) = t.parent() {
                    let _ = std::fs::remove_dir(dir);
                }
            }
        }
    }
}
