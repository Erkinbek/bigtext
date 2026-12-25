//! In-app GUI self-test: `bigtext --self-test [REPORT] [--screenshot-dir DIR]`.
//!
//! Drives the real UI with synthetic egui input (mouse, keyboard, clipboard events) injected
//! through `App::raw_input_hook`, then checks document and app state. It also covers the edge
//! cases from the spec that need a running app: read-only files, files appended / moved /
//! deleted on disk, long and Unicode paths, the chunked (network) read path, large clipboard
//! copies and special small files. Writes a PASS/FAIL report and closes the window.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchPhase};

use crate::app::document::{Banner, Document};
use crate::app::match_values::{SendTo, ValuesTo};
use crate::app::BigTextApp;

pub mod demos;

pub enum Step {
    Next,
    Wait,
    Fail(String),
    Skip(String),
}

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};
const CTRL_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: true,
};
const CTRL_ALT: Modifiers = Modifiers {
    alt: true,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;
/// The log of the investigation case steps.
const INCIDENT_LOG: &str = "2026-12-08T09:00:00+05:00 INFO checkout started\n\
                            2026-12-08T09:01:02+05:00 ERROR pay timeout order=7\n\
                            2026-12-08T09:01:05+05:00 WARN retry order=7\n\
                            2026-12-08T09:02:00+05:00 ERROR pay failed order=7\n";

/// An OpenTelemetry file export (two export requests, one per line) for the trace steps: a
/// trace of four spans in two services with two errors, and a span whose parent is elsewhere.
const TRACES_JSONL: &str = concat!(
    r#"{"resourceSpans":[{"resource":{"attributes":[{"key":"service.name","value":{"stringValue":"checkout"}}]},"scopeSpans":[{"spans":["#,
    r#"{"traceId":"5B8EFFF798038103D269B633813FC60C","spanId":"EEE19B7EC3C1B174","parentSpanId":"","name":"GET /cart","startTimeUnixNano":"1765184400000000000","endTimeUnixNano":"1765184400900000000"},"#,
    r#"{"traceId":"5B8EFFF798038103D269B633813FC60C","spanId":"EEE19B7EC3C1B175","parentSpanId":"EEE19B7EC3C1B174","name":"SELECT cart","startTimeUnixNano":"1765184400010000000","endTimeUnixNano":"1765184400030000000"}"#,
    r#"]}]},{"resource":{"attributes":[{"key":"service.name","value":{"stringValue":"payment"}}]},"scopeSpans":[{"spans":["#,
    r#"{"traceId":"5B8EFFF798038103D269B633813FC60C","spanId":"EEE19B7EC3C1B176","parentSpanId":"EEE19B7EC3C1B174","name":"grpc Charge","startTimeUnixNano":"1765184400100000000","endTimeUnixNano":"1765184400600000000","status":{"code":2}},"#,
    r#"{"traceId":"5B8EFFF798038103D269B633813FC60C","spanId":"EEE19B7EC3C1B177","parentSpanId":"EEE19B7EC3C1B176","name":"POST /bank","startTimeUnixNano":"1765184400200000000","endTimeUnixNano":"1765184400500000000","status":{"code":"STATUS_CODE_ERROR"}}"#,
    r#"]}]}]}"#,
    "\n",
    r#"{"resourceSpans":[{"resource":{"attributes":[{"key":"service.name","value":{"stringValue":"email"}}]},"scopeSpans":[{"spans":["#,
    r#"{"traceId":"0af7651916cd43dd8448eb211c80319c","spanId":"b7ad6b7169203331","parentSpanId":"00f067aa0ba902b7","name":"send mail","startTimeUnixNano":"1765184401000000000","endTimeUnixNano":"1765184401050000000"}"#,
    r#"]}]}]}"#,
    "\n"
);

pub struct Ctx {
    queue: VecDeque<(Vec<Event>, Modifiers)>,
    pub copied: Vec<String>,
    pub dir: PathBuf,
    pub frames: u32,
    t0: Instant,
    pub mark: u64,
    mark_pos: Option<Pos2>,
    mark_time: Instant,
    log: Vec<String>,
    shot: Option<PathBuf>,
    pending_shot: Option<PathBuf>,
    /// Modifiers held down on frames without queued input (a step waits for the queue to be
    /// empty, so a key held over queued frames was let go before the step could look).
    hold: Modifiers,
    /// Theme to switch to on the next frame.
    theme: Option<crate::app::theme::Theme>,
    /// Demo recording (`--demo`): frames are captured while this is on.
    recording: bool,
    /// Demo recording: the caption over the window, or a title card that covers it.
    caption: Option<String>,
    card: Option<(String, String)>,
    /// Demo recording: stops the writer of the followed log.
    live_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

type StepFn = Box<dyn FnMut(&mut BigTextApp, &mut Ctx) -> Step>;
type PartFn = Box<dyn FnMut(&mut BigTextApp, &mut Ctx) -> Result<(), String>>;

pub struct SelfTest {
    steps: Vec<(&'static str, StepFn)>,
    idx: usize,
    settle: u32,
    ctx: Ctx,
    report: PathBuf,
    results: Vec<(&'static str, &'static str, String)>,
    finished: bool,
    started: Instant,
    max_frame_ms: f32,
    shot_path: Option<PathBuf>,
    mods: Modifiers,
    skip_frame: bool,
    shot_log: Vec<String>,
    recorder: Option<Recorder>,
}

const ORIGINAL: &str =
    "alpha beta gamma\n    indented line\nthird line here\nfoo bar foo baz\nlast line\n";
/// Secrets to hide in Share safely.
const SECRETS_LOG: &str = "2026-11-13 10:00:00 INFO login user=ann@example.com\n2026-11-13 10:00:01 DEBUG GET /api?token=abc123 Authorization: Bearer xyz.789\n2026-11-13 10:00:02 INFO {\"password\":\"hunter2\",\"ok\":true}\n";
/// Records whose quoted fields hold line breaks: each is one row of the table.
const MULTILINE_CSV: &str =
    "id,note,qty\n1,\"first\nsecond line\",5\n2,plain,6\n3,\"a,\"\"b\"\"\nc\nd\",7\n4,last,8\n";
const CSV: &str =
    "id;name;age;city\r\n1;Ann;30;Tashkent\r\n2;\"Bob; Jr\";41;Samarkand\r\n3;Cy;25;Bukhara\r\n";
const LEVELS_LOG: &str = "2024-05-01 10:00:00 INFO start\n2024-05-01 10:00:01 DEBUG cfg loaded\n2024-05-01 10:00:02 WARN slow disk\n2024-05-01 10:00:03 ERROR db timeout\n2024-05-01 10:00:04 INFO no error here\n2024-05-01 10:00:05 [error] nginx style\n";
const REQUESTS_LOG: &str = "2024-05-01 10:00:00 INFO request_id=r-1 GET /a\n2024-05-01 10:00:01 INFO request_id=r-2 GET /b\n2024-05-01 10:00:02 INFO request_id=r-1 done\n2024-05-01 10:00:03 ERROR request_id=r-2 failed\njava.lang.IllegalStateException: boom\n\tat x.Y.z(Y.java:1)\n2024-05-01 10:00:05 INFO request_id=r-2 done\n";
const BRACKETS_JSON: &str = "{\"a\": [1, \"]\", {\"b\": 2}]}\n";
const CATALOG_XML: &str = "<?xml version=\"1.0\"?>\n<catalog>\n  <item id=\"1\"><price>10</price></item>\n  <item id=\"2\"><price>12</price></item>\n</catalog>\n";
const OUTLINE_JSON: &str =
    "{\"name\": \"demo\", \"items\": [{\"id\": 10}, {\"id\": 11}, {\"id\": 12}]}\n";
const FOLD_JSON: &str = "{\n  \"a\": {\n    \"x\": 1,\n    \"y\": 2\n  },\n  \"b\": [\n    1,\n    2,\n    3\n  ],\n  \"c\": 3\n}\n";
const DEMO_JAVA: &str = "/**\n * A demo.\n */\npublic class Demo {\n    String s = \"\"\"\n        inside the text block\n        \"\"\";\n    int n = 1;\n}\n";
const APP_TS: &str = "const tick = /`/;\nexport function view(name: string): string {\n    return `<p>\n        ${name}\n    </p>`;\n}\n";
const DEMO_RS: &str = "/* outer\n   /* nested */\n   still a comment */\nfn main() {\n    let s = r#\"\n        raw \"text\"\n    \"#;\n}\n";
const COMMENT_SQL: &str = "SELECT 1;\n/* the next line\nSELECT 'is a comment';\n*/\nSELECT 2;\n";
const PAGE_PHP: &str = "<!doctype html>\n<title>Demo</title>\n<?php\n$body = <<<HTML\n    <p>inside the heredoc</p>\n    HTML;\necho $body;\n?>\n<footer>after PHP</footer>\n";
const TOOL_PY: &str = "#!/usr/bin/env python3\ndef main():\n    \"\"\"Print a greeting.\n\n    def inside_the_docstring(): ...\n    \"\"\"\n    print('hi')\n";
const MAIN_KT: &str = "fun main() {\n    val sql = \"\"\"\n        SELECT * FROM t // not a comment\n    \"\"\"\n    println(sql)\n}\n";
const NOTES_MD: &str = "# Notes\n\n```python\n# a comment, not a heading\nx = 1\n```\n\n## After\n";
const DEPLOY_SH: &str ="#!/bin/bash\nset -e\ncat > /etc/app.conf <<'EOF'\nport=8080 # not a comment here\nEOF\necho \"deployed\"\n";
const SETTINGS_PY: &str = "\"\"\"Settings, read once from the environment.\"\"\"\nimport os\nfrom dataclasses import dataclass\n\nROOT = os.path.dirname(__file__)\n\n\ndef _bool(name: str, default: bool = False) -> bool:\n    v = os.getenv(name)\n    if v is None:\n        return default\n    return v.strip().lower() in (\"1\", \"true\", \"yes\")\n\n\n@dataclass(frozen=True)\nclass Settings:\n    # Network\n    host: str\n    port: int\n\n    @classmethod\n    def load(cls) -> \"Settings\":\n        port = os.getenv(\"PORT\", \"8080\")\n        if not port.isdigit():\n            raise SystemExit(\"PORT must be a number\")\n        return cls(host=os.getenv(\"HOST\", \"127.0.0.1\"), port=int(port))\n";
const CSV_WITHOUT_NAME_CITY: &str = "id;age\r\n1;30\r\n2;41\r\n3;25\r\n";
/// Right-to-left text: a Hebrew word inside a Latin line, an Arabic message with a number, a line
/// that starts in Hebrew, and one with nothing to turn around.
const BIDI_TXT: &str =
    "ab שלום cd\nERROR فشل الاتصال بالخادم 42\nשלום world 123\nplain ascii line\n";
const RTL_CSV: &str =
    "id,name,city\n1,مرحبا بالعالم,الرياض\n2,שלום עולם,תל אביב\n3,Tashkent 42,Toshkent\n";

fn doc(app: &mut BigTextApp) -> &mut Document {
    app.active_doc().expect("active document")
}

/// The self-test's Parquet file, written by pyarrow (`tests/columnar/README.md`): 30 000 sales
/// in three row groups. Line n of its table is
/// `n,<city>,2026-12-08T00:00:<n s>Z,[n % 10],<n * 0.25>`.
#[cfg(feature = "parquet")]
const SALES_PARQUET: &[u8] = include_bytes!("../tests/columnar/sales.parquet");

/// An Arrow IPC file (Feather v2, LZ4) of three events: `id,msg` with a comma and a null among
/// the messages.
#[cfg(feature = "parquet")]
const EVENTS_ARROW: &[u8] = include_bytes!("../tests/columnar/events.arrow");

/// The tab titled `title`, once it has opened (or failed to).
#[cfg(feature = "parquet")]
fn tab_titled<'a>(app: &'a BigTextApp, title: &str) -> Option<&'a Document> {
    app.docs.iter().find(|d| d.title == title)
}

fn text(app: &mut BigTextApp) -> String {
    let d = doc(app);
    let snap = d.buf.snapshot();
    let b = snap
        .read(0..snap.len())
        .map(|b| b.into_owned())
        .unwrap_or_default();
    d.buf.codec.decode_lossy(&b)
}

fn pos(app: &mut BigTextApp, row: usize, col: f32) -> Pos2 {
    let d = doc(app);
    let r = d.view.text_rect.unwrap_or(egui::Rect::from_min_size(
        Pos2::new(60.0, 80.0),
        egui::vec2(800.0, 600.0),
    ));
    let c = d.view.cell;
    Pos2::new(
        r.left() + col * c.x - d.view.scroll_x + 1.0,
        r.top() + row as f32 * c.y + c.y * 0.5,
    )
}

/// The middle of the line number of `row`.
fn gutter_pos(app: &mut BigTextApp, row: usize) -> Pos2 {
    let p = pos(app, row, 0.0);
    Pos2::new(p.x - 20.0, p.y)
}

/// The middle of a cell of the table view (`col` 0-based; `None`: the row number).
fn table_pos(app: &mut BigTextApp, row: usize, col: Option<usize>) -> Pos2 {
    let d = doc(app);
    let body = d.view.text_rect.unwrap_or(egui::Rect::ZERO);
    let x = match col {
        Some(c) => d
            .table_state
            .header_cells
            .iter()
            .find(|h| h.0 == c)
            .map_or(0.0, |h| h.1.center().x),
        None => body.left() - 10.0,
    };
    Pos2::new(x, body.top() + (row as f32 + 0.5) * d.view.cell.y)
}

/// Waits until the records of the table (rows that span lines) are known after a change.
fn records_step() -> StepFn {
    Box::new(|app, c| {
        let d = doc(app);
        let done = d
            .records
            .as_ref()
            .is_some_and(|r| r.version == d.version && r.data.lock().unwrap().done);
        if !done {
            return Step::Wait;
        }
        // One more frame, drawn with them.
        c.mark += 1;
        if c.mark < 3 {
            Step::Wait
        } else {
            Step::Next
        }
    })
}

/// Clicks an entry of the text's right-click menu, which must be open with it enabled.
fn menu_click(app: &BigTextApp, c: &mut Ctx, label: &str) -> Result<(), String> {
    match app.context_entries.iter().find(|e| e.label == label) {
        Some(e) if e.enabled => {
            c.click(e.rect.center(), NONE);
            Ok(())
        }
        Some(_) => Err(format!("{label:?} is greyed out")),
        None => Err(format!("no {label:?} in the menu {:?}", menu_labels(app))),
    }
}

fn menu_labels(app: &BigTextApp) -> Vec<&'static str> {
    app.context_entries.iter().map(|e| e.label).collect()
}

/// Whether an entry of the open menu can be clicked.
fn menu_enabled(app: &BigTextApp, label: &str) -> bool {
    app.context_entries
        .iter()
        .any(|e| e.label == label && e.enabled)
}

/// A step made of parts, run one after another, each once the input of the one before is done.
fn parts(mut list: Vec<PartFn>) -> StepFn {
    Box::new(move |app, c| {
        let i = c.mark as usize;
        // The input of the last part is done too.
        let Some(part) = list.get_mut(i) else {
            return Step::Next;
        };
        if let Err(e) = part(app, c) {
            return Step::Fail(format!("part {}: {e}", i + 1));
        }
        c.mark += 1;
        Step::Wait
    })
}

fn ensure(ok: bool, msg: impl Into<String>) -> Result<(), String> {
    ok.then_some(()).ok_or_else(|| msg.into())
}

/// The clickable widgets on the panel `bar` in the last frame, left to right.
fn bar_buttons(ctx: &egui::Context, bar: &str) -> Vec<egui::Rect> {
    let Some(panel) = egui::PanelState::load(ctx, egui::Id::new(bar)) else {
        return Vec::new();
    };
    let r = panel.outer_rect;
    let mut v: Vec<egui::Rect> = ctx.viewport(|vp| {
        vp.prev_pass
            .widgets
            .layers()
            .flat_map(|(_, ws)| ws.iter())
            .filter(|w| {
                w.sense.senses_click()
                    && r.contains_rect(w.rect)
                    && w.rect.width() < r.width() / 2.0
            })
            .map(|w| w.rect)
            .collect()
    });
    v.sort_by(|a, b| a.left().total_cmp(&b.left()));
    v
}

fn check(ok: bool, msg: impl Into<String>) -> Step {
    if ok {
        Step::Next
    } else {
        Step::Fail(msg.into())
    }
}

impl Ctx {
    fn push(&mut self, events: Vec<Event>, m: Modifiers) {
        self.queue.push_back((events, m));
    }
    fn click(&mut self, p: Pos2, m: Modifiers) {
        self.click_with(PointerButton::Primary, p, m);
    }
    fn right_click(&mut self, p: Pos2) {
        self.click_with(PointerButton::Secondary, p, NONE);
    }
    fn click_with(&mut self, button: PointerButton, p: Pos2, m: Modifiers) {
        self.push(
            vec![
                Event::PointerMoved(p),
                Event::PointerButton {
                    pos: p,
                    button,
                    pressed: true,
                    modifiers: m,
                },
            ],
            m,
        );
        self.push(
            vec![Event::PointerButton {
                pos: p,
                button,
                pressed: false,
                modifiers: m,
            }],
            m,
        );
    }
    fn drag(&mut self, a: Pos2, b: Pos2) {
        self.push(
            vec![
                Event::PointerMoved(a),
                Event::PointerButton {
                    pos: a,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: NONE,
                },
            ],
            NONE,
        );
        self.push(
            vec![Event::PointerMoved(Pos2::new(
                (a.x + b.x) / 2.0,
                (a.y + b.y) / 2.0,
            ))],
            NONE,
        );
        self.push(vec![Event::PointerMoved(b)], NONE);
        self.push(
            vec![Event::PointerButton {
                pos: b,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: NONE,
            }],
            NONE,
        );
    }
    fn key(&mut self, k: Key, m: Modifiers) {
        self.push(
            vec![
                Event::Key {
                    key: k,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: m,
                },
                Event::Key {
                    key: k,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: m,
                },
            ],
            m,
        );
    }
    fn typed(&mut self, s: &str) {
        for ch in s.chars() {
            self.push(vec![Event::Text(ch.to_string())], NONE);
        }
    }
    fn event(&mut self, e: Event, m: Modifiers) {
        self.push(vec![e], m);
    }
    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
    fn first(&self) -> bool {
        self.frames == 1
    }
    fn waited(&self) -> Duration {
        self.t0.elapsed()
    }
}

const CODEC_TXT: &str = "data: aGVsbG8gd29ybGQ=\njwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMiLCJuYW1lIjoiQW5uIn0.c2lnbmF0dXJl end\nbin AAEC\n";

fn wait_ready(app: &mut BigTextApp) -> bool {
    let d = doc(app);
    d.is_ready()
        && d.view.first_paint.is_some()
        && d.view.text_rect.is_some()
        && d.buf.index.is_done()
}

fn setup_files(dir: &Path) -> std::io::Result<()> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("edit.txt"), ORIGINAL)?;
    std::fs::write(dir.join("ai.log"), LEVELS_LOG)?;
    std::fs::write(dir.join("term.json"), "{\"a\": \".level\"}\n")?;
    std::fs::write(dir.join("ro.txt"), "read only content\n")?;
    let mut p = std::fs::metadata(dir.join("ro.txt"))?.permissions();
    p.set_readonly(true);
    std::fs::set_permissions(dir.join("ro.txt"), p)?;
    std::fs::write(dir.join("grow.log"), "line 1\nline 2\n")?;
    std::fs::write(dir.join("move.txt"), "will be moved\n")?;
    std::fs::write(dir.join("delete.txt"), "will be deleted\n")?;
    std::fs::write(dir.join("empty.txt"), "")?;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(b"packed line 1\npacked line 2\n")?;
    std::fs::write(dir.join("packed.log.gz"), gz.finish()?)?;
    // Over the megabyte after which a compressed file opens while it unpacks.
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for i in 0..400_000 {
        writeln!(gz, "2024-05-01 10:00:00 INFO live line {i}")?;
    }
    std::fs::write(dir.join("live.log.gz"), gz.finish()?)?;
    std::fs::write(
        dir.join("cli.log"),
        "first 10:00\nsecond 10:00 10:05\nthird\n",
    )?;
    std::fs::write(dir.join("time.log"), "2024-05-01 10:00:00 start\n2024-05-01 10:00:05 a\n    trace\n2024-05-01 10:01:00 b\n2024-05-01 11:00:00 end\n")?;
    std::fs::write(dir.join("levels.log"), LEVELS_LOG)?;
    std::fs::write(dir.join("requests.log"), REQUESTS_LOG)?;
    for n in 1..=3 {
        std::fs::write(dir.join(format!("tab{n}.txt")), format!("tab {n}\n"))?;
    }
    std::fs::write(
        dir.join("sales.csv"),
        "city,qty\nTashkent,3\nBukhara,5\nTashkent,7\n",
    )?;
    std::fs::write(dir.join("broken.csv"), "id,qty\n1,2\n2\n3,x\n")?;
    std::fs::write(
        dir.join("cities.csv"),
        "city,country\nTashkent,UZ\nBukhara,UZ\n",
    )?;
    std::fs::write(
        dir.join("app.logfmt"),
        "level=info msg=ok\nlevel=error msg=\"bad x\" code=7\n",
    )?;
    std::fs::write(dir.join("access.log"), access_log())?;
    std::fs::write(
        dir.join("before.log"),
        "2024-05-01 10:00:00 INFO request 1 done in 12 ms\n\
         2024-05-01 10:00:01 INFO request 2 done in 15 ms\n\
         2024-05-01 10:00:02 WARN slow query 900 ms\n\
         2024-05-01 10:00:03 INFO cache warmed\n",
    )?;
    std::fs::write(
        dir.join("after.log"),
        "2024-05-01 11:00:00 INFO request 3 done in 14 ms\n\
         2024-05-01 11:00:01 ERROR db timeout after 5000 ms\n\
         2024-05-01 11:00:02 WARN slow query 950 ms\n\
         2024-05-01 11:00:03 ERROR db timeout after 5001 ms\n",
    )?;
    std::fs::write(
        dir.join("shop.log"),
        "2024-05-01 10:00:00.123 [main] INFO  com.shop.App - Started\n\
         2024-05-01 10:00:01.456 [http-1] WARN  com.shop.Pay - Slow response 1200 ms\n\
         2024-05-01 10:00:02.789 [http-2] ERROR com.shop.Pay - Payment failed\n",
    )?;
    std::fs::write(dir.join("alerts.log"), "INFO start\nERROR old\n")?;
    std::fs::write(dir.join("incident.log"), INCIDENT_LOG)?;
    std::fs::write(dir.join("traces.jsonl"), TRACES_JSONL)?;
    std::fs::write(dir.join("shop.sql"), SHOP_SQL)?;
    std::fs::write(
        dir.join("excel.csv"),
        "sep=;\n# exported\nname;qty\nann;1\nbob;2\n",
    )?;
    std::fs::write(dir.join("numbers.csv"), "1,2\n3,4\n5,6\n")?;
    std::fs::write(dir.join("semi.txt"), "id;note\n1;a,b\n2;c,d\n")?;
    // Words, not letters: Windows' sort.exe takes a few bytes like "b\nc\na\n" for UTF-16.
    std::fs::write(dir.join("sort-me.txt"), "banana\ncherry\napple\n")?;
    std::fs::write(dir.join("fold.json"), FOLD_JSON)?;
    // Past the 8 MB a JSON path needs checkpoints for.
    let rows: Vec<String> = (0..120_000)
        .map(|i| {
            format!("{{\"id\": {i}, \"name\": \"row {i:06}\", \"tags\": [\"alpha\", \"beta\"]}}")
        })
        .collect();
    std::fs::write(
        dir.join("big.json"),
        format!("{{\"rows\": [\n{}\n]}}\n", rows.join(",\n")),
    )?;
    // Two logs a line a second, the second one starting 90 s later.
    for (name, start) in [("step-a.log", 0), ("step-b.log", 90)] {
        let text: String = (0..300)
            .map(|i| {
                let t = 36_000 + start + i;
                format!(
                    "2024-05-01 {:02}:{:02}:{:02} INFO line {i}\n",
                    t / 3600,
                    t / 60 % 60,
                    t % 60
                )
            })
            .collect();
        std::fs::write(dir.join(name), text)?;
    }
    std::fs::write(
        dir.join("wide.txt"),
        "0123456789".repeat(30) + "\n" + &"abcdefghij".repeat(30) + "\n",
    )?;
    std::fs::write(dir.join("outline.json"), OUTLINE_JSON)?;
    std::fs::write(dir.join("catalog.xml"), CATALOG_XML)?;
    std::fs::write(
        dir.join("events.jsonl"),
        "{\"id\": 1, \"msg\": \"start\"}\n{\"id\": 2, \"msg\": \"a, b\", \"user\": \"ann\"}\n",
    )?;
    std::fs::write(dir.join("ws.txt"), "a b\tc\r\nnext\r\n")?;
    std::fs::write(dir.join("brackets.json"), BRACKETS_JSON)?;
    std::fs::write(dir.join("multi.txt"), "foo x foo y foo\nfirst\nsecond\n")?;
    // Unix times: 2024-05-01 14:32:05, 14:33:05 and 14:34:05 UTC.
    std::fs::write(
        dir.join("epoch.log"),
        "1714573925 start\n1714573985 middle\n1714574045 end\n",
    )?;
    std::fs::create_dir_all(dir.join("tree").join("sub"))?;
    std::fs::write(dir.join("tree").join("a.log"), "one\ntwo NEEDLE\n")?;
    std::fs::write(dir.join("tree").join("c.txt"), "NEEDLE in a .txt file\n")?;
    std::fs::write(dir.join("tree").join("sub").join("b.log"), "NEEDLE x\n")?;
    std::fs::write(
        dir.join("merge-a.log"),
        "2024-05-01 10:00:00 a1\n2024-05-01 10:00:02 a2\n  at x()\n",
    )?;
    std::fs::write(
        dir.join("merge-b.log"),
        "2024-05-01 10:00:01 b1\r\n2024-05-01 10:00:03 b2\r\n",
    )?;
    std::fs::write(
        dir.join("journal"),
        "Jan  1 00:00:01 host app[1]: started\nJan  1 00:00:02 host app[1]: ERROR boom\n",
    )?;
    std::fs::write(dir.join("no-newline.txt"), "first\nsecond without newline")?;
    std::fs::write(dir.join("cr-only.txt"), "old\rmac\rline\rendings\r")?;
    std::fs::write(
        dir.join("bom-middle.txt"),
        "start\n\u{FEFF}after bom\nend\n",
    )?;
    let mut nul = b"text with NUL ".to_vec();
    nul.extend_from_slice(&[0; 40]);
    nul.extend_from_slice(b"\n\xFF\xFE invalid \xC3\x28\n");
    std::fs::write(dir.join("nul.bin"), nul)?;
    let mut hex = b"MZ".to_vec();
    hex.extend(0u8..=255);
    std::fs::write(dir.join("hex.bin"), hex)?;
    let utf16: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(
            "Привет UTF-16\r\nвторая строка\r\n"
                .encode_utf16()
                .flat_map(|u| u.to_le_bytes()),
        )
        .collect();
    std::fs::write(dir.join("utf16.txt"), utf16)?;
    let (cp, _, _) = encoding_rs::WINDOWS_1251
        .encode("Съешь же ещё этих мягких французских булок\r\nстрока два\r\n");
    std::fs::write(dir.join("cp1251.txt"), cp)?;
    std::fs::write(dir.join("chunk.txt"), "chunked read path\n".repeat(10_000))?;
    let line = "0123456789 abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ\n";
    std::fs::write(
        dir.join("big.txt"),
        line.repeat(6 * 1024 * 1024 / line.len() + 1),
    )?;
    let uni = dir.join("юникод-日本");
    std::fs::create_dir_all(&uni)?;
    std::fs::write(uni.join("файл.txt"), "unicode path works\n")?;
    let mut long = dir.join("long");
    while long.as_os_str().len() < 300 {
        long = long.join("a_very_long_directory_name_to_exceed_max_path");
    }
    std::fs::create_dir_all(&long)?;
    std::fs::write(long.join("deep.txt"), "long path file\n")?;
    std::fs::write(
        dir.join("long-path.txt"),
        long.join("deep.txt").to_string_lossy().as_bytes(),
    )?;
    std::fs::write(dir.join("table.csv"), CSV)?;
    std::fs::write(dir.join("multiline.csv"), MULTILINE_CSV)?;
    let long = format!("id,note\n1,{}\n2,b\n", "x".repeat(300_000));
    std::fs::write(dir.join("long-cell.csv"), long)?;
    std::fs::write(dir.join("secrets.log"), SECRETS_LOG)?;
    std::fs::write(
        dir.join("data.json"),
        "{\"name\": \"bigtext\", \"size\": 42, \"ok\": true}\n",
    )?;
    std::fs::write(dir.join("comment.sql"), COMMENT_SQL)?;
    std::fs::write(dir.join("Demo.java"), DEMO_JAVA)?;
    std::fs::write(dir.join("app.ts"), APP_TS)?;
    std::fs::write(dir.join("demo.rs"), DEMO_RS)?;
    std::fs::write(dir.join("page.php"), PAGE_PHP)?;
    std::fs::write(dir.join("tool"), TOOL_PY)?;
    std::fs::write(dir.join("deploy.sh"), DEPLOY_SH)?;
    std::fs::write(dir.join("Main.kt"), MAIN_KT)?;
    std::fs::write(dir.join("notes.md"), NOTES_MD)?;
    std::fs::write(dir.join("settings.py"), SETTINGS_PY)?;
    std::fs::write(dir.join("pairs.py"), "def f():\n")?;
    std::fs::write(
        dir.join("app.log"),
        "2026-10-24 10:00:00.000 [ERROR] failed\n2026-10-24 10:00:01.000 [INFO] ok\n",
    )?;
    let base: String = (0..2000).map(|i| format!("row {i}\n")).collect();
    std::fs::write(dir.join("diff-a.txt"), &base)?;
    std::fs::write(dir.join("patch-me.txt"), &base)?;
    std::fs::write(
        dir.join("md.log"),
        "2024-05-01 10:00:00 INFO start\n2024-05-01 10:00:01 ERROR <boom>\n",
    )?;
    std::fs::write(dir.join("inst.txt"), "handed over\nby a second launch\n")?;
    std::fs::write(
        dir.join("dups.txt"),
        "apple\npear\napple\nfig\napple\npear\n",
    )?;
    let block: String = (0..10_000)
        .map(|i| format!("k{:04}\n", (i * 7919) % 10_000))
        .collect();
    std::fs::write(dir.join("sort-big.txt"), block.repeat(1150))?;
    std::fs::write(dir.join("cols.txt"), "aaaa\nbbbb\ncccc\ndddd\n")?;
    std::fs::write(dir.join("codec.txt"), CODEC_TXT)?;
    std::fs::write(dir.join("big-case.txt"), b"abc def\n".repeat(9_000_000))?;
    std::fs::write(
        dir.join("drop.log"),
        "10:00 INFO a\n10:01 DEBUG b\n10:02 DEBUG c\n10:03 INFO d\n10:04 WARN e\n10:05 DEBUG f\n",
    )?;
    std::fs::write(dir.join("journal.txt"), "first line\nsecond line\n")?;
    std::fs::write(dir.join("props.txt"), "one\r\ntwo\nthe longest line\nend")?;
    {
        use std::io::Write as _;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&b"needs room\n".repeat(30_000))?;
        std::fs::write(dir.join("space.log.gz"), gz.finish()?)?;
        std::fs::write(dir.join("space-save.txt"), "save me\n".repeat(1000))?;
    }
    {
        use std::io::Write as _;
        let zip = |name: &str, files: &[(&str, Vec<u8>)]| -> std::io::Result<()> {
            let mut z = zip::ZipWriter::new(std::fs::File::create(dir.join(name))?);
            for (n, data) in files {
                z.start_file(*n, zip::write::SimpleFileOptions::default())
                    .map_err(std::io::Error::other)?;
                z.write_all(data)?;
            }
            z.finish().map_err(std::io::Error::other)?;
            Ok(())
        };
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"packed line\n")?;
        zip(
            "bundle.zip",
            &[
                ("logs/app.log", b"one\ntwo\n".to_vec()),
                ("logs/old/app.log.gz", gz.finish()?),
                ("readme.txt", b"hi\n".to_vec()),
            ],
        )?;
        zip("single.zip", &[("only.log", b"only\n".to_vec())])?;
        let mut xz = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1))
            .map_err(std::io::Error::other)?;
        xz.write_all(b"from xz\n")?;
        std::fs::write(
            dir.join("small.log.xz"),
            xz.finish().map_err(std::io::Error::other)?,
        )?;
    }
    std::fs::write(
        dir.join("rot.log"),
        (0..500)
            .map(|i| format!("old line {i}\n"))
            .collect::<String>(),
    )?;
    std::fs::write(
        dir.join("cmp-a.csv"),
        "id,name,qty\n1,apple,5\n2,banana,7\n3,cherry,9\n",
    )?;
    std::fs::write(
        dir.join("cmp-b.csv"),
        "id,qty,name\n3,9,cherry\n1,6,apple\n4,1,date\n",
    )?;
    let tasks = |h: u32, order: &mut dyn Iterator<Item = u32>| {
        order
            .map(|i| {
                format!(
                    "2024-05-0{} {h:02}:{:02}:{:02} INFO task {i} done\n",
                    h / 10,
                    i / 60,
                    i % 60
                )
            })
            .collect::<String>()
    };
    std::fs::write(
        dir.join("only-a.log"),
        tasks(10, &mut (0..50)) + "2024-05-01 10:01:00 ERROR disk full\n",
    )?;
    std::fs::write(
        dir.join("only-b.log"),
        tasks(23, &mut (0..50).rev()) + "2024-05-02 23:59:00 WARN slow\n",
    )?;
    std::fs::write(
        dir.join("diff-b.txt"),
        base.replace("row 100\n", "row one hundred\n")
            .replace("row 1500\n", "row 1500\nextra line\n"),
    )?;
    let times = |h: u32| {
        (0..200)
            .map(|i| {
                format!(
                    "2024-05-01 {h:02}:{:02}:{:02} INFO step {i} req=r{}\n",
                    i / 60,
                    i % 60,
                    i * h
                )
            })
            .collect::<String>()
    };
    std::fs::write(dir.join("times-a.log"), times(9))?;
    std::fs::write(dir.join("times-b.log"), times(14))?;
    std::fs::write(
        dir.join("cmp-saved.txt"),
        (0..300).map(|i| format!("entry {i}\n")).collect::<String>(),
    )?;
    Ok(())
}

/// An nginx access log: 180 requests in three minutes to three URLs, every seventh a 502, and
/// line 100 the slowest.
fn access_log() -> String {
    (0..180)
        .map(|i| {
            let url = ["/", "/api/items?page=1", "/login"][i % 3];
            let status = if i % 7 == 3 { 502 } else { 200 };
            let secs = if i == 99 { 4.25 } else { 0.010 + (i % 5) as f64 / 100.0 };
            format!("10.0.0.{} - - [01/May/2024:10:{:02}:{:02} +0500] \"GET {url} HTTP/1.1\" {status} {} \"-\" \"curl/8.0\" {secs:.3}\n", i % 9, i / 60, i % 60, 100 + i)
        })
        .collect()
}

/// A live log source (needs `env`: `server|text of the row|text the log has|container`, the
/// server empty for this computer and the container optional): lists the tab, opens the row
/// with that text (followed, or read once), and passes when the log shows the text.
fn log_source_step(
    env: &'static str,
    tab: crate::app::log_sources::Tab,
    follow: bool,
    previous: bool,
) -> StepFn {
    Box::new(move |app, c| {
        let Ok(v) = std::env::var(env) else {
            return Step::Skip(format!("{env} is not set"));
        };
        let f: Vec<&str> = v.split('|').collect();
        if f.len() < 3 {
            return Step::Fail(format!("{env}: server|row|text[|container]"));
        }
        let (host, pick, expect) = (f[0], f[1], f[2]);
        if c.first() {
            let s = &mut app.log_sources;
            s.host = host.to_string();
            s.tab = tab;
            (s.selected, s.namespace, s.context) = (None, None, None);
            (s.follow, s.previous, s.timestamps) = (follow, previous, false);
            s.how = crate::app::log_sources::HowMuch::Lines;
            s.lines = 100;
            s.filter.clear();
            app.open_log_sources();
            app.load_log_sources();
            return Step::Wait;
        }
        if c.mark == 0 {
            let s = &app.log_sources;
            let list = s.list.clone();
            let l = list.lock().unwrap();
            if l.loading {
                return if c.waited() > Duration::from_secs(40) {
                    Step::Fail("the list did not come".into())
                } else {
                    Step::Wait
                };
            }
            if let Some(e) = &l.error {
                return Step::Fail(format!("listing: {e}"));
            }
            let rows = s.rows(&l);
            let Some(key) = rows
                .iter()
                .find(|r| r.text.contains(pick))
                .map(|r| r.key.clone())
            else {
                return Step::Fail(format!(
                    "no row with {pick:?} in {:?}",
                    rows.iter().map(|r| r.text.trim()).collect::<Vec<_>>()
                ));
            };
            drop(l);
            app.log_sources.selected = Some(key.clone());
            if let Some(container) = f.get(3) {
                app.log_sources.container = Some(container.to_string());
                app.log_sources.container_of_for_test(&key);
            }
            if let Err(e) = app.open_chosen_log() {
                return Step::Fail(e);
            }
            app.log_sources.open = false;
            c.mark = 1;
            return Step::Wait;
        }
        if let Some(e) = app.test_error() {
            return Step::Fail(e);
        }
        let ready = app.active_doc().is_some_and(|d| {
            d.temporary
                && d.read_only
                && d.is_ready()
                && d.title
                    .contains(pick.split('/').next_back().unwrap_or(pick))
        });
        let t = if ready { text(app) } else { String::new() };
        if ready && t.contains(expect) {
            let (title, following) = app
                .active_doc()
                .map(|d| (d.title.clone(), d.follow))
                .unwrap_or_default();
            if let Some(id) = app.active_doc().map(|d| d.id) {
                app.close_tab(id, true);
            }
            c.mark = 0;
            return check(
                following == follow,
                format!("{title}: following {following}"),
            );
        }
        if c.waited() > Duration::from_secs(40) {
            return Step::Fail(format!(
                "doc {:?}, text {:?}",
                app.active_doc().map(|d| d.title.clone()),
                &t[..t.len().min(300)]
            ));
        }
        Step::Wait
    })
}

/// A small mysqldump: two tables (one with rows in two INSERTs and a semicolon in a string)
/// and a view.
const SHOP_SQL: &str = "-- MySQL dump 10.13  Distrib 8.4.0, for Linux (x86_64)
/*!40101 SET NAMES utf8mb4 */;
/*!40014 SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0 */;

--
-- Table structure for table `customers`
--

DROP TABLE IF EXISTS `customers`;
CREATE TABLE `customers` (
  `id` int NOT NULL,
  `name` varchar(100) DEFAULT NULL
) ENGINE=InnoDB;

LOCK TABLES `customers` WRITE;
INSERT INTO `customers` VALUES (1,'Ann; the first'),(2,'Bob');
INSERT INTO `customers` VALUES (3,'Dan');
UNLOCK TABLES;

--
-- Table structure for table `orders`
--

DROP TABLE IF EXISTS `orders`;
CREATE TABLE `orders` (
  `id` int NOT NULL,
  `customer_id` int DEFAULT NULL
) ENGINE=InnoDB;

LOCK TABLES `orders` WRITE;
INSERT INTO `orders` VALUES (10,1),(11,2),(12,3),(13,1);
UNLOCK TABLES;
/*!50001 DROP VIEW IF EXISTS `totals`*/;
/*!50001 CREATE VIEW `totals` AS select 1 AS `n` */;
/*!40014 SET FOREIGN_KEY_CHECKS=@OLD_FOREIGN_KEY_CHECKS */;

-- Dump completed on 2026-11-13 10:00:00
";

fn open_step(name: &'static str) -> StepFn {
    Box::new(move |app, c| {
        if c.first() {
            let p = if name == "long" {
                PathBuf::from(std::fs::read_to_string(c.file("long-path.txt")).unwrap_or_default())
            } else if name == "unicode" {
                c.dir.join("юникод-日本").join("файл.txt")
            } else {
                c.file(name)
            };
            app.open_path(p);
            return Step::Wait;
        }
        if wait_ready(app) {
            Step::Next
        } else {
            Step::Wait
        }
    })
}

/// The assistant set up with the fake model at `url` (a server on this computer, so steps that
/// only read run without asking).
fn fake_ai(app: &mut BigTextApp, url: &str) {
    use crate::app::ai_settings::ProviderConf;
    app.ai.clear();
    app.ai.cfg.provider = "custom".into();
    app.ai.cfg.set_conf(ProviderConf {
        id: "custom".into(),
        url: url.into(),
        model: "fake".into(),
        tools: true,
        workspace: String::new(),
    });
    app.ai.cfg.auto_local = true;
    app.ai.provider = None;
    app.ai.open = true;
}

/// Saves the window to `file` in the screenshot directory once animations have settled.
/// Shows the update offer for `method` (with a screenshot to `file` when screenshots are taken),
/// then closes it.
fn offer_step(method: bigtext::update::Method, file: &'static str) -> StepFn {
    Box::new(move |app, c| {
        if c.first() {
            app.update.test_offer(method.clone());
            return Step::Wait;
        }
        if c.mark == 0 && c.waited() > Duration::from_millis(400) {
            c.mark = 1;
            c.pending_shot = c.shot.clone().map(|d| d.join(file));
        }
        if c.mark == 0 || c.shot.as_ref().is_some_and(|d| !d.join(file).exists()) {
            return Step::Wait;
        }
        let open = app.update.dialog_open();
        app.update.test_close();
        c.mark = 0;
        check(open, format!("dialog open {open}"))
    })
}

fn shot_step(file: &'static str) -> StepFn {
    Box::new(move |_app, c| {
        let Some(path) = c.shot.clone().map(|d| d.join(file)) else {
            return Step::Skip("no screenshot dir".into());
        };
        if c.first() {
            let _ = std::fs::remove_file(&path);
        }
        if c.mark == 0 && c.waited() > Duration::from_millis(900) {
            c.mark = 1;
            c.pending_shot = Some(path.clone());
        }
        if c.mark == 1 && path.exists() {
            Step::Next
        } else {
            Step::Wait
        }
    })
}

/// Demo recording: the start of the line `off` is in, so the view starts at column 1.
fn line_start_before(d: &Document, off: u64) -> u64 {
    let from = off.saturating_sub(64 * 1024);
    let snap = d.buf.snapshot();
    match snap.read(from..off) {
        Some(b) => b
            .iter()
            .rposition(|&x| x == b'\n')
            .map_or(off, |i| from + i as u64 + 1),
        None => off,
    }
}

/// Demo recording: whether the scene started at `mark_time` should stay on screen longer.
fn held(c: &Ctx, ms: u64) -> bool {
    c.mark_time.elapsed() < Duration::from_millis(ms)
}

/// Demo recording: the start of the log that [`live_log`] keeps writing.
fn setup_demo_files(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut sim = LogSim::new();
    let history: String = (0..400).map(|_| sim.next().0).collect();
    std::fs::write(dir.join("live.log"), history)
}

/// Demo recording: appends a log line to `path` every 90-260 ms until `stop` is set.
fn live_log(path: PathBuf, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    std::thread::spawn(move || {
        let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(&path) else {
            return;
        };
        let mut sim = LogSim::new();
        // Carries on after the 400 lines already written.
        (0..400).for_each(|_| drop(sim.next()));
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            let (line, pause) = sim.next();
            let _ = f.write_all(line.as_bytes());
            std::thread::sleep(Duration::from_millis(pause));
        }
    });
}

/// Plausible web-service log lines, with a clock that moves on with each one.
struct LogSim {
    seed: u64,
    ms: u64,
    id: u64,
}

impl LogSim {
    fn new() -> LogSim {
        LogSim {
            seed: 0x2545_F491_4F6C_DD1D,
            ms: (14 * 3600 + 7 * 60) * 1000,
            id: 48_000,
        }
    }

    fn rand(&mut self, n: u64) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed % n
    }

    /// The next line and how long to wait before writing the one after it, in milliseconds.
    fn next(&mut self) -> (String, u64) {
        let pause = 90 + self.rand(170);
        self.ms += pause + self.rand(40);
        self.id += 1 + self.rand(3);
        let (t, id) = (self.ms, self.id);
        let ts = format!(
            "2026-11-12 {:02}:{:02}:{:02}.{:03}",
            t / 3_600_000 % 24,
            t / 60_000 % 60,
            t / 1000 % 60,
            t % 1000
        );
        let line = match self.rand(100) {
            0..=4 => format!(
                "{ts} ERROR payment gateway timeout order={id} retry={}\n",
                1 + self.rand(3)
            ),
            5..=14 => format!(
                "{ts} WARN  slow query {}ms table=orders id={id}\n",
                400 + self.rand(900)
            ),
            15..=29 => format!(
                "{ts} DEBUG cache hit key=user:{} ttl={}s\n",
                self.rand(90_000),
                30 + self.rand(300)
            ),
            r => {
                let path = [
                    "/api/orders",
                    "/api/users",
                    "/api/cart",
                    "/health",
                    "/api/search",
                ][(r % 5) as usize];
                format!("{ts} INFO  GET {path}/{id} 200 {}ms\n", 3 + self.rand(60))
            }
        };
        (line, pause)
    }
}

/// How often the demo recording asks for a frame (15 a second).
const FRAME_EVERY: Duration = Duration::from_millis(66);

/// The frames of the demo recording: a screenshot every [`FRAME_EVERY`], written as PNGs by a
/// worker, with an ffconcat list that keeps their real timing.
struct Recorder {
    t0: Option<Instant>,
    asked: Option<Instant>,
    waiting: bool,
    frames: usize,
    tx: Option<std::sync::mpsc::Sender<(Duration, std::sync::Arc<egui::ColorImage>)>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Recorder {
    fn new(dir: PathBuf) -> Recorder {
        let (tx, rx) = std::sync::mpsc::channel::<(Duration, std::sync::Arc<egui::ColorImage>)>();
        let worker = std::thread::spawn(move || {
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir);
            let mut times = Vec::new();
            for (i, (t, img)) in rx.into_iter().enumerate() {
                let rgba: Vec<u8> = img
                    .pixels
                    .iter()
                    .flat_map(|c| c.to_srgba_unmultiplied())
                    .collect();
                let _ = crate::bench_ui::write_png(
                    &dir.join(format!("f{i:05}.png")),
                    img.size[0] as u32,
                    img.size[1] as u32,
                    &rgba,
                );
                times.push(t);
            }
            let mut list = String::from("ffconcat version 1.0\n");
            for (i, t) in times.iter().enumerate() {
                let next = times.get(i + 1).copied().unwrap_or(*t + FRAME_EVERY);
                list.push_str(&format!(
                    "file f{i:05}.png\nduration {:.3}\n",
                    next.saturating_sub(*t).as_secs_f64()
                ));
            }
            let _ = std::fs::write(dir.join("frames.ffconcat"), list);
        });
        Recorder {
            t0: None,
            asked: None,
            waiting: false,
            frames: 0,
            tx: Some(tx),
            worker: Some(worker),
        }
    }

    /// Whether to ask for the next frame: the last one is in (or got lost) and its time is up.
    fn due(&self) -> bool {
        match self.asked {
            None => true,
            Some(a) => {
                a.elapsed()
                    >= if self.waiting {
                        Duration::from_secs(1)
                    } else {
                        FRAME_EVERY
                    }
            }
        }
    }

    fn asked(&mut self) {
        let now = Instant::now();
        self.t0.get_or_insert(now);
        self.asked = Some(now);
        self.waiting = true;
    }

    fn received(&mut self, img: std::sync::Arc<egui::ColorImage>) {
        let (Some(t0), Some(at), Some(tx)) = (self.t0, self.asked, &self.tx) else {
            return;
        };
        if std::mem::take(&mut self.waiting) && tx.send((at - t0, img)).is_ok() {
            self.frames += 1;
        }
    }

    /// Waits until the worker has written the last frame and the list; returns the frame count.
    fn finish(&mut self) -> usize {
        self.tx = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.frames
    }
}

/// Demo files for the screenshot tour: two logs cut from the big file that differ in a few
/// lines, and a pretty-printed JSON document.
fn setup_tour_files(dir: &Path, big: &Path) -> std::io::Result<()> {
    use std::fmt::Write as _;
    use std::io::Read as _;
    std::fs::create_dir_all(dir)?;
    let mut head = vec![0u8; 48 << 20];
    let mut f = std::fs::File::open(big)?;
    let mut got = 0;
    while got < head.len() {
        match f.read(&mut head[got..])? {
            0 => break,
            k => got += k,
        }
    }
    head.truncate(got);
    if let Some(p) = memchr::memrchr(b'\n', &head) {
        head.truncate(p + 1);
    }
    std::fs::write(dir.join("server-a.log"), &head)?;
    let mut lines: Vec<&[u8]> = head.split_inclusive(|&b| b == b'\n').collect();
    let n = lines.len();
    if n > 300_000 {
        lines[250_000] =
            b"2026-10-01 03:21:07.412 [ERROR] id=250001 payment gateway timeout after 30000 ms\n";
        lines.remove(90_000);
        lines.insert(
            51_000,
            b"2026-10-01 00:42:17.003 [WARN] id=51000 retry scheduled: upstream returned 503\n",
        );
        lines[1_200] = b"2026-10-01 00:01:13.551 [ERROR] id=1200 database connection refused (pool exhausted)\n";
    }
    std::fs::write(dir.join("server-b.log"), lines.concat())?;

    let tags = [
        "express",
        "gift",
        "priority",
        "wholesale",
        "returning",
        "promo",
    ];
    let cities = [
        "Tashkent",
        "Samarkand",
        "Bukhara",
        "Almaty",
        "Istanbul",
        "Berlin",
        "Seoul",
    ];
    let mut j = String::from("[\n");
    for i in 0..40_000u64 {
        let _ = write!(
            j,
            "  {{\n    \"order_id\": {},\n    \"customer\": \"customer-{:05}\",\n    \"city\": \"{}\",\n    \"total\": {}.{:02},\n    \"paid\": {},\n    \"tags\": [\"{}\", \"{}\"],\n    \"coupon\": null\n  }}{}\n",
            100_000 + i,
            (i * 7_919) % 100_000,
            cities[(i % 7) as usize],
            (i * 37) % 900 + 10,
            (i * 13) % 100,
            i % 5 != 0,
            tags[(i % 6) as usize],
            tags[((i / 6) % 6) as usize],
            if i + 1 < 40_000 { "," } else { "" }
        );
    }
    j.push_str("]\n");
    std::fs::write(dir.join("orders.json"), j)
}

impl SelfTest {
    pub fn new(report: PathBuf, shot_dir: Option<PathBuf>) -> SelfTest {
        let dir = std::env::current_dir()
            .unwrap_or_default()
            .join("target")
            .join("selftest");
        let mut steps: Vec<(&'static str, StepFn)> = Vec::new();
        let mut s = |name: &'static str, f: StepFn| steps.push((name, f));
        // `s` mutably borrows `steps` until its last use below.

        s(
            "setup test files",
            Box::new(|_, c| match setup_files(&c.dir) {
                Ok(()) => Step::Next,
                Err(e) => Step::Fail(e.to_string()),
            }),
        );
        s(
            "first start: the page over the empty document, gone while it has text",
            Box::new(|app, c| {
                if c.first() {
                    app.welcome.enabled = true;
                    if !app.welcome_visible() {
                        return Step::Fail("not shown on the empty start".into());
                    }
                    // Outside the page, which sits in the middle.
                    c.click(pos(app, 0, 1.0), NONE);
                    c.typed("x");
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if app.welcome_visible() {
                        return Step::Fail(format!("still shown with text {:?}", text(app)));
                    }
                    c.mark = 1;
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                check(
                    app.welcome_visible(),
                    "not shown again once the text was undone",
                )
            }),
        );
        s(
            "tab bar: + and ▾ come right after the only tab while the tabs fit",
            Box::new(|app, _c| {
                let seen = &app.tab_bar_seen;
                let (Some(new), Some(list)) = (seen.new_button, seen.list_button) else {
                    return Step::Fail("no + or ▾ button".into());
                };
                let Some(screen) = app.test_ctx().map(|x| x.content_rect()) else {
                    return Step::Fail("no context".into());
                };
                check(
                    app.docs.len() == 1
                        && new.right() <= list.left() + 0.5
                        && new.left() < screen.center().x,
                    format!("{} tabs, + at {new:?}, ▾ at {list:?}", app.docs.len()),
                )
            }),
        );
        s(
            "screenshot: first start page",
            shot_step("selftest-welcome.png"),
        );
        s(
            "first start: the sample log (2 MB here) is written and opened",
            Box::new(|app, c| {
                let sample = c.file("sample.log");
                if c.first() {
                    let _ = std::fs::remove_file(&sample);
                    app.welcome.sample_size = 2 << 20;
                    app.welcome.sample_path = Some(sample);
                    app.start_sample();
                    return if app.welcome.sample.is_some() {
                        Step::Wait
                    } else {
                        Step::Fail("not started".into())
                    };
                }
                let Some(d) = app.docs.iter().find(|d| d.title == "sample.log") else {
                    return Step::Wait;
                };
                if !d.is_ready() || !d.buf.index.is_done() {
                    return Step::Wait;
                }
                let (lines, _) = d.buf.line_count();
                let (id, size) = (d.id, d.buf.len());
                let shown = app.welcome_visible();
                // Back to one empty document for the steps that follow.
                app.close_tab(id, true);
                app.welcome.enabled = false;
                check(
                    lines > 10_000 && size >= 2 << 20 && !shown && app.docs.len() == 1,
                    format!(
                        "{lines} lines, {size} bytes, page shown {shown}, {} tabs",
                        app.docs.len()
                    ),
                )
            }),
        );
        s(
            "after an update: what changed in every version since the one used before",
            Box::new(|app, _c| {
                use bigtext::update::Version;
                let current = Version::current();
                app.welcome.after_start(true, Some(&current.to_string()));
                let none_when_same = app.welcome.whats_new.is_none();
                // From 0.7.x (whose settings name no version): 0.8.0 and everything after it.
                app.welcome.after_start(true, None);
                let Some(notes) = app.welcome.whats_new.clone() else {
                    return Step::Fail("no note after an update".into());
                };
                let versions: Vec<Version> = notes.iter().map(|n| n.0).collect();
                // Left open for the screenshot.
                app.welcome.after_start(true, Some("0.7.0"));
                let older = app.welcome.whats_new.as_ref().map_or(0, |n| n.len());
                // The note tells about the newest MAX_VERSIONS at most, so once more versions
                // than that came after 0.7, both lists are the newest ones.
                let max = crate::app::welcome::MAX_VERSIONS;
                let ok = none_when_same
                    && versions.first() == Some(&current)
                    && (versions.last() == Some(&Version(0, 8, 0)) || versions.len() == max)
                    && versions.iter().all(|v| *v >= Version(0, 8, 0))
                    && versions.windows(2).all(|w| w[0] > w[1])
                    && notes.iter().all(|n| !n.1.is_empty())
                    && (older > versions.len() || older == max);
                check(
                    ok,
                    format!("since 0.7.x {versions:?}, since 0.7.0 {older} versions"),
                )
            }),
        );
        s(
            "screenshot: what's new after an update",
            shot_step("selftest-whats-new.png"),
        );
        s(
            "what's new closes",
            Box::new(|app, _c| {
                app.welcome.whats_new = None;
                Step::Next
            }),
        );
        {
            use bigtext::update::{Asset, Manager, Method};
            let image = Asset {
                name: "bigtext-linux-x64.AppImage".into(),
                url: String::new(),
                size: 1,
                sha256: None,
            };
            s(
                "update offer: a copy Scoop installed is told its command",
                offer_step(Method::Package(Manager::Scoop), "selftest-update-scoop.png"),
            );
            s(
                "update offer: a .deb copy gets the command and the download page",
                offer_step(Method::Package(Manager::Deb), "selftest-update-deb.png"),
            );
            s(
                "update offer: an .rpm copy gets the command and the download page",
                offer_step(Method::Package(Manager::Rpm), "selftest-update-rpm.png"),
            );
            s(
                "update offer: an AppImage updates itself",
                offer_step(
                    Method::Replace {
                        asset: image,
                        exe: "/home/me/bigtext-linux-x64.AppImage".into(),
                    },
                    "selftest-update-appimage.png",
                ),
            );
        }
        s("open edit.txt", open_step("edit.txt"));
        s(
            "screenshot: initial view",
            Box::new(|_app, c| {
                if c.first() {
                    c.pending_shot = c.shot.clone().map(|d| d.join("selftest-start.png"));
                }
                if c.waited() < Duration::from_millis(500) {
                    return Step::Wait;
                }
                Step::Next
            }),
        );
        s(
            "mouse: click places caret",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 0, 6.0);
                    c.click(p, NONE);
                    return Step::Wait;
                }
                let d = doc(app);
                check(
                    d.view.caret == 6 && !d.has_selection(),
                    format!("caret {} sel {:?}", d.view.caret, d.selection()),
                )
            }),
        );
        s(
            "mouse: double-click selects word",
            Box::new(|app, c| {
                // Wait out egui's triple-click window (0.6 s) after the previous click.
                if c.mark == 0 && c.waited() < Duration::from_millis(750) {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    c.mark = 1;
                    let p = pos(app, 0, 7.0);
                    c.click(p, NONE);
                    c.click(p, NONE);
                    return Step::Wait;
                }
                let sel = doc(app).selection();
                check(sel == (6, 10), format!("selection {sel:?}"))
            }),
        );
        s(
            "mouse: triple-click selects the line",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 0, 7.0);
                    c.click(p, NONE);
                    return Step::Wait;
                }
                let sel = doc(app).selection();
                check(sel == (0, 17), format!("selection {sel:?}"))
            }),
        );
        s(
            "mouse: drag selects across lines",
            Box::new(|app, c| {
                if c.mark == 0 && c.waited() < Duration::from_millis(750) {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    c.mark = 1;
                    let (a, b) = (pos(app, 0, 0.0), pos(app, 1, 4.0));
                    c.drag(a, b);
                    return Step::Wait;
                }
                let sel = doc(app).selection();
                check(sel == (0, 21), format!("selection {sel:?}"))
            }),
        );
        s(
            "mouse: shift+click extends selection",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 2, 5.0);
                    c.click(p, SHIFT);
                    return Step::Wait;
                }
                let sel = doc(app).selection();
                check(sel == (0, 40), format!("selection {sel:?}"))
            }),
        );
        s(
            "keys: Home is smart, End goes to line end",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 1, 10.0);
                    c.click(p, NONE);
                    c.key(Key::Home, NONE);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    let caret = doc(app).view.caret;
                    if caret != 21 {
                        return Step::Fail(format!("smart home caret {caret}, expected 21"));
                    }
                    c.key(Key::End, NONE);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                check(caret == 34, format!("end caret {caret}"))
            }),
        );
        s(
            "typing: Enter auto-indents, text inserted",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::Enter, NONE);
                    c.typed("new");
                    return Step::Wait;
                }
                let t = text(app);
                let expected = ORIGINAL.replacen("indented line\n", "indented line\n    new\n", 1);
                check(t == expected, format!("text {t:?}"))
            }),
        );
        s(
            "undo restores original (Ctrl+Z)",
            Box::new(|app, c| {
                if c.first() {
                    for _ in 0..4 {
                        c.key(Key::Z, CTRL);
                    }
                    return Step::Wait;
                }
                let t = text(app);
                check(
                    t == ORIGINAL && !doc(app).is_modified(),
                    format!("text {t:?}"),
                )
            }),
        );
        s(
            "redo (Ctrl+Y) and undo again",
            Box::new(|app, c| {
                if c.first() {
                    for _ in 0..4 {
                        c.key(Key::Y, CTRL);
                    }
                    return Step::Wait;
                }
                if c.frames == 2 {
                    if !text(app).contains("    new\n") {
                        return Step::Fail("redo did not restore the edit".into());
                    }
                    for _ in 0..4 {
                        c.key(Key::Z, CTRL);
                    }
                    return Step::Wait;
                }
                check(text(app) == ORIGINAL, "second undo failed")
            }),
        );
        s(
            "input method: composition at the caret, Chinese characters take two cells",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::Home, CTRL);
                    c.event(
                        Event::Ime(egui::ImeEvent::Preedit {
                            text: "nihao".into(),
                            active_range_chars: Some(5..5),
                        }),
                        NONE,
                    );
                    return Step::Wait;
                }
                let at = |app: &mut BigTextApp, cells: f32| {
                    let d = doc(app);
                    let want = d.view.text_rect.map_or(0.0, |r| r.left()) + cells * d.view.cell.x
                        - d.view.scroll_x;
                    (d.view.ime_rect.map_or(-1.0, |r| r.left()), want)
                };
                if c.frames == 2 {
                    // The window follows the input method's cursor at the end of "nihao".
                    let (x, want) = at(app, 5.0);
                    let shown = doc(app).view.preedit.text.clone();
                    if shown != "nihao" || (x - want).abs() > 1.0 || text(app) != ORIGINAL {
                        return Step::Fail(format!(
                            "composing {shown:?}: input method at x {x}, expected {want}"
                        ));
                    }
                    c.event(
                        Event::Ime(egui::ImeEvent::Preedit {
                            text: String::new(),
                            active_range_chars: None,
                        }),
                        NONE,
                    );
                    c.event(Event::Ime(egui::ImeEvent::Commit("你好".into())), NONE);
                    return Step::Wait;
                }
                if c.frames == 3 {
                    let t = text(app);
                    let (x, want) = at(app, 4.0);
                    let d = doc(app);
                    if t != format!("你好{ORIGINAL}")
                        || d.view.caret != 6
                        || !d.view.preedit.text.is_empty()
                        || (x - want).abs() > 1.0
                    {
                        return Step::Fail(format!(
                            "text {t:?}, caret {}, input method at x {x}, expected {want}",
                            d.view.caret
                        ));
                    }
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                let t = text(app);
                check(t == ORIGINAL, format!("undo left {t:?}"))
            }),
        );
        s(
            // Sogou and WeChat on macOS insert Chinese punctuation with no composition before
            // it: the window library now passes it on as a bare commit (#37).
            "input method: punctuation committed without composing",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::Home, CTRL);
                    c.event(Event::Ime(egui::ImeEvent::Commit("。".into())), NONE);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    let t = text(app);
                    let caret = doc(app).view.caret;
                    if t != format!("。{ORIGINAL}") || caret != 3 {
                        return Step::Fail(format!("text {t:?}, caret {caret}"));
                    }
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                let t = text(app);
                check(t == ORIGINAL, format!("undo left {t:?}"))
            }),
        );
        s(
            "clipboard: Ctrl+A + copy",
            Box::new(|_app, c| {
                if c.first() {
                    c.key(Key::A, CTRL);
                    c.event(Event::Copy, CTRL);
                    return Step::Wait;
                }
                let last = c.copied.last().cloned().unwrap_or_default();
                check(last == ORIGINAL, format!("copied {last:?}"))
            }),
        );
        s(
            "clipboard: paste at document start",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::Home, CTRL);
                    c.event(Event::Paste("PASTED\n".into()), CTRL);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    let t = text(app);
                    if t != format!("PASTED\n{ORIGINAL}") {
                        return Step::Fail(format!("after paste {t:?}"));
                    }
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                check(text(app) == ORIGINAL, "undo paste failed")
            }),
        );
        s(
            "right click in the text: the caret, the selection, Esc, Copy, Select all",
            parts(vec![
                Box::new(|app, c| {
                    c.copied.clear();
                    doc(app).set_caret(0, false);
                    let p = pos(app, 0, 7.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let sel = doc(app).selection();
                    ensure(sel == (7, 7), format!("the caret is at {sel:?}"))?;
                    ensure(!app.context_entries.is_empty(), "no menu")?;
                    for l in ["Cut", "Copy", "Convert the selection"] {
                        ensure(!menu_enabled(app, l), format!("{l} with nothing selected"))?;
                    }
                    for l in ["Paste", "Delete", "Select all", "Filter by this text"] {
                        ensure(menu_enabled(app, l), format!("{l} is greyed out"))?;
                    }
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(app.context_entries.is_empty(), "Esc left the menu open")?;
                    // The find bar moves the text down, so the click waits for the next part.
                    app.search.open = true;
                    c.push(vec![], NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    doc(app).select(6, 10);
                    let p = pos(app, 0, 7.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(
                        menu_enabled(app, "Convert the selection"),
                        "Convert is grey",
                    )?;
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let sel = doc(app).selection();
                    ensure(sel == (6, 10), format!("Esc left {sel:?} selected"))?;
                    ensure(app.search.open, "Esc closed the find bar too")?;
                    app.search.open = false;
                    c.push(vec![], NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let p = pos(app, 0, 7.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Copy")),
                Box::new(|app, c| {
                    ensure(app.context_entries.is_empty(), "a click left the menu open")?;
                    ensure(c.copied == ["beta"], format!("copied {:?}", c.copied))?;
                    let p = pos(app, 2, 3.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(
                        !doc(app).has_selection(),
                        "a click outside kept the selection",
                    )?;
                    menu_click(app, c, "Select all")
                }),
                Box::new(|app, _| {
                    let sel = doc(app).selection();
                    ensure(
                        sel == (0, ORIGINAL.len() as u64),
                        format!("Select all selected {sel:?}"),
                    )
                }),
            ]),
        );
        s(
            "right click: Paste goes into the text at the place clicked",
            parts(vec![
                Box::new(|app, c| {
                    doc(app).set_caret(0, false);
                    let p = pos(app, 0, 6.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    menu_click(app, c, "Paste")?;
                    // The clipboard's answer, in the frame after the click.
                    c.event(Event::Paste("PASTED ".into()), NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let t = text(app);
                    ensure(t.starts_with("alpha PASTED beta"), format!("pasted: {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(text(app) == ORIGINAL, "undo failed")?;
                    doc(app).select(6, 10);
                    let p = pos(app, 0, 7.0);
                    c.right_click(p);
                    Ok(())
                }),
            ]),
        );
        s(
            "screenshot: the text's right-click menu",
            shot_step("selftest-text-menu.png"),
        );
        s(
            "right click on a line number for a screenshot",
            parts(vec![
                Box::new(|_, c| {
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let p = gutter_pos(app, 1);
                    c.right_click(p);
                    Ok(())
                }),
            ]),
        );
        s(
            "screenshot: the line numbers' right-click menu",
            shot_step("selftest-line-menu.png"),
        );
        s(
            "Esc closes the menu",
            parts(vec![
                Box::new(|_, c| {
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
                Box::new(|app, _| ensure(app.context_entries.is_empty(), "still open")),
            ]),
        );
        s(
            "right click again and again: the menu opens every time, at the new place",
            parts(vec![
                Box::new(|app, c| {
                    doc(app).set_caret(0, false);
                    let p = pos(app, 3, 1.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Bookmarks")),
                // Left of the open menu and its submenu, so on the text.
                Box::new(|app, c| {
                    let open = menu_labels(app).contains(&"Note on this line…");
                    ensure(open, "the submenu did not open")?;
                    c.mark_pos = app.context_entries.first().map(|e| e.rect.min);
                    let p = pos(app, 1, 0.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let menu = menu_labels(app);
                    ensure(menu.contains(&"Copy"), "the second right click closed it")?;
                    let sub = menu.contains(&"Note on this line…");
                    ensure(!sub, "the submenu is still open")?;
                    let at = app.context_entries.first().map(|e| e.rect.min);
                    ensure(at != c.mark_pos, "the menu did not move")?;
                    let caret = doc(app).view.caret;
                    ensure(caret == 17, format!("the caret is at {caret}"))?;
                    // The same place once more: the pointer is on the menu's corner.
                    let p = pos(app, 1, 0.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(
                        menu_enabled(app, "Paste"),
                        "the third right click closed it",
                    )?;
                    let p = gutter_pos(app, 2);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(
                        menu_enabled(app, "Copy lines"),
                        "no menu on the line number",
                    )?;
                    let p = pos(app, 0, 3.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    // The text's menu is wider; its entries stay on one line each.
                    let h: Vec<f32> = app
                        .context_entries
                        .iter()
                        .map(|e| e.rect.height())
                        .collect();
                    let one_line = h.iter().all(|x| (x - h[0]).abs() < 1.0);
                    ensure(
                        menu_enabled(app, "Paste") && one_line,
                        format!("heights {h:?}"),
                    )?;
                    // A left click on the text closes it.
                    let p = pos(app, 0, 60.0);
                    c.click(p, NONE);
                    Ok(())
                }),
                Box::new(|app, _| {
                    ensure(app.context_entries.is_empty(), "a left click left it open")
                }),
            ]),
        );
        s(
            "right click with a column block and with several cursors",
            parts(vec![
                Box::new(|app, c| {
                    c.copied.clear();
                    let d = doc(app);
                    d.set_caret(0, false);
                    let mut b = crate::view::block::Block::at(0, 0);
                    b.caret = 35;
                    b.caret_cell = 4;
                    d.view.block = Some(b);
                    let p = pos(app, 1, 2.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Copy")),
                Box::new(|app, c| {
                    let want = ["alph\n    \nthir"];
                    ensure(c.copied == want, format!("copied {:?}", c.copied))?;
                    let p = pos(app, 1, 2.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Delete")),
                Box::new(|app, c| {
                    let t = text(app);
                    let want = "a beta gamma\nindented line\nd line here\n";
                    ensure(t.starts_with(want), format!("Delete on a block left {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(text(app) == ORIGINAL, "undo failed")?;
                    let d = doc(app);
                    d.view.block = None;
                    d.select(0, 5);
                    crate::view::multi::add_cursor(d, 11, 16);
                    let p = pos(app, 0, 2.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Delete")),
                Box::new(|app, c| {
                    let t = text(app);
                    ensure(t.starts_with(" beta \n"), format!("Delete left {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(text(app) == ORIGINAL, "undo failed")?;
                    let d = doc(app);
                    d.select(0, 5);
                    crate::view::multi::add_cursor(d, 11, 16);
                    let p = pos(app, 0, 2.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Select all")),
                Box::new(|app, _| {
                    let d = doc(app);
                    let (sel, extra) = (d.selection(), d.view.extra.len());
                    ensure(
                        sel == (0, ORIGINAL.len() as u64) && extra == 0,
                        format!("Select all: {sel:?}, {extra} more cursors"),
                    )
                }),
            ]),
        );
        s(
            "right click on the line numbers: whole lines and bookmarks",
            parts(vec![
                Box::new(|app, c| {
                    c.copied.clear();
                    doc(app).set_caret(0, false);
                    let p = gutter_pos(app, 2);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let sel = doc(app).selection();
                    ensure(sel == (35, 35), format!("the caret is at {sel:?}"))?;
                    ensure(!menu_enabled(app, "Next bookmark"), "Next bookmark is on")?;
                    menu_click(app, c, "Copy lines")
                }),
                Box::new(|app, c| {
                    let want = ["third line here\n"];
                    ensure(c.copied == want, format!("copied {:?}", c.copied))?;
                    ensure(!doc(app).has_selection(), "copying selected the line")?;
                    // From inside line 1 to inside line 2; the caret is on line 2.
                    doc(app).select(6, 25);
                    let p = gutter_pos(app, 0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let sel = doc(app).selection();
                    ensure(sel == (6, 25), format!("the selection is now {sel:?}"))?;
                    menu_click(app, c, "Toggle bookmark")
                }),
                Box::new(|app, c| {
                    let b = doc(app).bookmarks.clone();
                    ensure(b == [0], format!("bookmarks at {b:?}"))?;
                    let p = gutter_pos(app, 0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Clear bookmarks")),
                Box::new(|app, c| {
                    ensure(doc(app).bookmarks.is_empty(), "the bookmark is still there")?;
                    let p = gutter_pos(app, 1);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Cut lines")),
                Box::new(|app, c| {
                    let cut = c.copied.last().cloned().unwrap_or_default();
                    let t = text(app);
                    ensure(
                        cut == "alpha beta gamma\n    indented line\n"
                            && t == "third line here\nfoo bar foo baz\nlast line\n",
                        format!("cut {cut:?}, left {t:?}"),
                    )?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(text(app) == ORIGINAL, "undo failed")?;
                    // Up to the start of line 5, which is not selected.
                    doc(app).select(35, 67);
                    let p = gutter_pos(app, 3);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Delete lines")),
                Box::new(|app, c| {
                    let t = text(app);
                    let want = "alpha beta gamma\n    indented line\nlast line\n";
                    ensure(t == want, format!("left {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
                Box::new(|app, _| ensure(text(app) == ORIGINAL, "undo failed")),
            ]),
        );
        s(
            "right click: highlight, filter by and filter out the word; a submenu",
            parts(vec![
                Box::new(|app, c| {
                    app.search.query = bigtext::search::Query {
                        pattern: "x+".into(),
                        regex: true,
                        ..Default::default()
                    };
                    doc(app).set_caret(0, false);
                    let p = pos(app, 3, 1.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Filter out this text")),
                Box::new(|app, c| {
                    let q = app.search.query.clone();
                    ensure(
                        q.pattern == "foo" && !q.regex && app.search.invert && app.search.open,
                        format!("{q:?}, invert {}", app.search.invert),
                    )?;
                    let r = doc(app).filter.as_ref().map(|f| f.spec.invert);
                    ensure(r == Some(true), format!("the filter's invert is {r:?}"))?;
                    let p = pos(app, 3, 1.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Filter by this text")),
                Box::new(|app, c| {
                    let r = doc(app).filter.as_ref().map(|f| f.spec.invert);
                    ensure(
                        r == Some(false) && !app.search.invert,
                        format!("the filter's invert is {r:?}"),
                    )?;
                    doc(app).filter = None;
                    app.search.open = false;
                    app.search.query = Default::default();
                    c.push(vec![], NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let p = pos(app, 3, 1.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Add to / remove from highlights")),
                Box::new(|app, c| {
                    let on = app.settings.marks.iter().any(|m| m.query.pattern == "foo");
                    ensure(on, "not highlighted")?;
                    let p = pos(app, 3, 1.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Add to / remove from highlights")),
                Box::new(|app, c| {
                    let on = app.settings.marks.iter().any(|m| m.query.pattern == "foo");
                    ensure(!on, "still highlighted")?;
                    doc(app).select(0, 5);
                    let p = pos(app, 0, 2.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Convert the selection")),
                Box::new(|app, c| menu_click(app, c, "UPPERCASE")),
                Box::new(|app, c| {
                    let t = text(app);
                    ensure(t.starts_with("ALPHA beta"), format!("converted to {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
                Box::new(|app, _| ensure(text(app) == ORIGINAL, "undo failed")),
            ]),
        );
        s(
            "Ctrl+Shift+D duplicates line, Ctrl+Shift+K deletes it",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 3, 2.0);
                    c.click(p, NONE);
                    c.key(Key::D, CTRL_SHIFT);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    if !text(app).contains("foo bar foo baz\nfoo bar foo baz\n") {
                        return Step::Fail(format!("duplicate failed: {:?}", text(app)));
                    }
                    c.key(Key::K, CTRL_SHIFT);
                    return Step::Wait;
                }
                check(
                    text(app) == ORIGINAL,
                    format!("delete line result {:?}", text(app)),
                )
            }),
        );
        s(
            "Backspace + Delete, one undo restores",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 0, 5.0);
                    c.click(p, NONE);
                    c.key(Key::Backspace, NONE);
                    c.key(Key::Delete, NONE);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    if !text(app).starts_with("alphbeta") {
                        return Step::Fail(format!("got {:?}", text(app)));
                    }
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                check(text(app) == ORIGINAL, "undo of deletes failed")
            }),
        );
        s(
            "zoom: Ctrl+wheel, Ctrl+=, Ctrl+-, Ctrl+0",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 2, 4.0);
                    c.event(Event::PointerMoved(p), NONE);
                    c.event(
                        Event::MouseWheel {
                            unit: MouseWheelUnit::Line,
                            delta: egui::vec2(0.0, 3.0),
                            phase: TouchPhase::Move,
                            modifiers: CTRL,
                        },
                        CTRL,
                    );
                    return Step::Wait;
                }
                // egui animates ctrl+wheel zoom over time; let it settle.
                if c.mark == 0 && c.waited() < Duration::from_millis(1500) {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    c.mark = 1;
                    if app.settings.font_size <= 14.0 {
                        return Step::Fail(format!("ctrl+wheel font {}", app.settings.font_size));
                    }
                    c.key(Key::Num0, CTRL);
                    c.key(Key::Equals, CTRL);
                    return Step::Wait;
                }
                if c.mark == 1 {
                    c.mark = 2;
                    if app.settings.font_size != 15.0 {
                        return Step::Fail(format!("ctrl+= font {}", app.settings.font_size));
                    }
                    c.key(Key::Minus, CTRL);
                    return Step::Wait;
                }
                check(
                    app.settings.font_size == 14.0,
                    format!("font {}", app.settings.font_size),
                )
            }),
        );
        s(
            "search: Ctrl+F, type, Enter finds first match",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 4, 0.0);
                    c.click(p, NONE);
                    app.search.query.pattern.clear();
                    c.key(Key::F, CTRL);
                    c.push(vec![], NONE);
                    c.typed("foo");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                let sel = doc(app).selection();
                if sel == (51, 54) {
                    return Step::Next;
                }
                if c.waited() > Duration::from_secs(3) {
                    return Step::Fail(format!(
                        "pattern {:?} selection {sel:?} open {}",
                        app.search.query.pattern, app.search.open
                    ));
                }
                Step::Wait
            }),
        );
        s(
            "search: F3 next, Shift+F3 previous (wraps)",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::F3, NONE);
                    c.mark = 0;
                    return Step::Wait;
                }
                let sel = doc(app).selection();
                if c.mark == 0 {
                    if sel == (59, 62) {
                        c.mark = 1;
                        c.key(Key::F3, NONE);
                    }
                    return Step::Wait;
                }
                if c.mark == 1 {
                    if sel == (51, 54) {
                        c.mark = 2;
                        c.key(Key::F3, SHIFT);
                    }
                    return Step::Wait;
                }
                check(sel == (59, 62), format!("shift+F3 selection {sel:?}"))
            }),
        );
        s(
            "search: Ctrl+F selects the pattern, so typing replaces it",
            Box::new(|app, c| {
                if c.first() {
                    // Nothing selected in the text: the old pattern stays, selected.
                    let p = pos(app, 0, 0.0);
                    c.click(p, NONE);
                    c.key(Key::F, CTRL);
                    c.push(vec![], NONE);
                    c.typed("bar");
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if app.search.query.pattern != "bar" {
                        return Step::Fail(format!("old pattern {:?}", app.search.query.pattern));
                    }
                    // Selected text goes into the field (with the field focused too), selected.
                    doc(app).select(51, 54);
                    c.key(Key::F, CTRL);
                    c.push(vec![], NONE);
                    c.mark = 1;
                    return Step::Wait;
                }
                if c.mark == 1 {
                    if app.search.query.pattern != "foo" {
                        return Step::Fail(format!("selection {:?}", app.search.query.pattern));
                    }
                    c.typed("x");
                    c.mark = 2;
                    return Step::Wait;
                }
                let p = std::mem::replace(&mut app.search.query.pattern, "foo".into());
                check(p == "x", format!("typed over the selection {p:?}"))
            }),
        );
        s(
            "search: Esc in the find field closes the bar; in the text, after the selection",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 0, 0.0);
                    c.click(p, NONE);
                    c.push(vec![], NONE);
                    return Step::Wait;
                }
                match c.mark {
                    0 => {
                        // The field has the focus after Ctrl+F; Esc there keeps the selection.
                        doc(app).select(51, 54);
                        c.key(Key::F, CTRL);
                        c.push(vec![], NONE);
                        c.key(Key::Escape, NONE);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let (open, sel) = (app.search.open, doc(app).selection());
                        if open || sel != (51, 54) {
                            return Step::Fail(format!(
                                "Esc in the field: bar open {open}, selection {sel:?}"
                            ));
                        }
                        // In the text the first Esc drops the selection, the second closes the bar.
                        app.search.open = true;
                        c.key(Key::Escape, NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        let (open, sel) = (app.search.open, doc(app).selection());
                        if !open || sel.0 != sel.1 {
                            return Step::Fail(format!(
                                "first Esc in the text: bar open {open}, selection {sel:?}"
                            ));
                        }
                        c.key(Key::Escape, NONE);
                        c.mark = 3;
                        Step::Wait
                    }
                    _ => {
                        let open = app.search.open;
                        app.search.open = true;
                        check(!open, "the second Esc in the text left the find bar open")
                    }
                }
            }),
        );
        s(
            "scroll bar: a click on the thumb leaves the view; a drag moves it",
            Box::new(|app, c| {
                // big.txt: 65-byte lines, 6 MB, so the thumb has its least height (24).
                const TOP: u64 = 65 * 40_000;
                if c.first() {
                    app.open_path(c.file("big.txt"));
                    return Step::Wait;
                }
                if doc(app).title != "big.txt" || !wait_ready(app) {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail("big.txt did not open".into())
                    } else {
                        Step::Wait
                    };
                }
                let d = doc(app);
                let (top, len) = (d.view.top, d.buf.len());
                let r = d.view.text_rect.unwrap_or(egui::Rect::NOTHING);
                // 8 points below the thumb's middle, where a click used to move it.
                let at = || {
                    let y = r.top() + (r.height() - 24.0) * (TOP as f32 / len as f32) + 20.0;
                    Pos2::new(r.right() + 7.0, y)
                };
                match c.mark {
                    0 => {
                        d.view.top = TOP;
                        c.mark = 1;
                        c.push(vec![], NONE);
                        Step::Wait
                    }
                    1 => {
                        c.click(at(), NONE);
                        c.push(vec![], NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        if top != TOP {
                            return Step::Fail(format!("a click moved the view: {TOP} → {top}"));
                        }
                        let a = at();
                        c.drag(a, Pos2::new(a.x, a.y + 60.0));
                        c.push(vec![], NONE);
                        c.mark = 3;
                        Step::Wait
                    }
                    _ => {
                        let id = d.id;
                        app.close_tab(id, true);
                        if let Some(i) = app.docs.iter().position(|d| d.title == "edit.txt") {
                            app.active = i;
                        }
                        // 60 of about 700 points: roughly 500 KB further on.
                        check(
                            top > TOP + 200_000 && top < TOP + 2_000_000,
                            format!("a drag of 60 points moved the view {TOP} → {top}"),
                        )
                    }
                }
            }),
        );
        s(
            "line numbers: a press selects the line, a drag whole lines, Shift adds; the gap is column 0",
            Box::new(|app, c| {
                // ORIGINAL's lines start at 0, 17, 35, 51 and 67.
                let gutter = |app: &mut BigTextApp, row: usize| {
                    let p = pos(app, row, 0.0);
                    let left = doc(app).view.text_rect.map_or(0.0, |r| r.left());
                    Pos2::new(left - 16.0, p.y)
                };
                if c.first() {
                    c.mark_time = Instant::now();
                    return Step::Wait;
                }
                let sel = doc(app).selection();
                let (anchor, caret) = (doc(app).view.anchor, doc(app).view.caret);
                let want = [None, Some((35, 35)), Some((17, 35)), Some((17, 67)), Some((67, 17)), Some((0, 51))];
                let i = c.mark as usize;
                if let Some(w) = want[i] {
                    if (anchor, caret) != w {
                        return Step::Fail(format!(
                            "step {i}: anchor {anchor}, caret {caret} (selection {sel:?}), wanted {w:?}"
                        ));
                    }
                }
                match i {
                    // Away from the last step's clicks, so this is no double click.
                    0 if c.mark_time.elapsed() < Duration::from_millis(500) => return Step::Wait,
                    // Just left of the text, in the gap: the line's first cell.
                    0 => {
                        let left = doc(app).view.text_rect.map_or(0.0, |r| r.left());
                        let p = pos(app, 2, 0.0);
                        c.click(Pos2::new(left - 3.0, p.y), NONE);
                    }
                    1 => {
                        let p = gutter(app, 1);
                        c.click(p, NONE);
                    }
                    2 => {
                        let (a, b) = (gutter(app, 1), gutter(app, 3));
                        c.drag(a, b);
                    }
                    3 => {
                        let (a, b) = (gutter(app, 3), gutter(app, 1));
                        c.drag(a, b);
                    }
                    4 => {
                        doc(app).set_caret(0, false);
                        let p = gutter(app, 2);
                        c.click(p, SHIFT);
                    }
                    _ => {
                        doc(app).set_caret(0, false);
                        return Step::Next;
                    }
                }
                c.mark += 1;
                c.push(vec![], NONE);
                Step::Wait
            }),
        );
        s(
            "file dialogs belong to the window, so a click on it cannot put them behind",
            Box::new(|_app, _c| {
                #[cfg(windows)]
                {
                    // A helper finds the dialog, notes its owner and closes it.
                    let found = std::sync::Arc::new(std::sync::Mutex::new(None));
                    let f = found.clone();
                    std::thread::spawn(move || {
                        for _ in 0..200 {
                            if let Some(d) = win_dialog::find() {
                                *f.lock().unwrap() = Some(win_dialog::owner(d));
                                win_dialog::close(d);
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    });
                    let picked = crate::app::native_dialog::file()
                        .set_title("BigText self-test")
                        .pick_file();
                    let owner = *found.lock().unwrap();
                    check(
                        picked.is_none() && owner == Some(true),
                        format!(
                            "picked {picked:?}; owned by a window of BigText: {owner:?} (None: \
                             no dialog found)"
                        ),
                    )
                }
                #[cfg(not(windows))]
                Step::Skip("checked on Windows".into())
            }),
        );
        s(
            "search: the find bar counts the matches and numbers the one found (also from Find All)",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 0, 0.0);
                    c.click(p, NONE);
                    c.key(Key::F3, NONE);
                    c.mark_time = Instant::now();
                    return Step::Wait;
                }
                let i = c.mark as usize;
                // What the counter should show after each group of actions (group 3 waits for
                // Find All).
                let want = ["1 of 2", "2 of 2", "? of 2", "", "1 of 2"][i];
                let got = app.match_counter().map(|(t, _)| t);
                let results_done = doc(app)
                    .results
                    .as_ref()
                    .is_some_and(|r| r.data.lock().unwrap().done);
                let ready = if i == 3 {
                    results_done
                } else {
                    got.as_deref() == Some(want)
                };
                if !ready {
                    return if c.mark_time.elapsed() > Duration::from_secs(3) {
                        c.mark = 0;
                        Step::Fail(format!("group {i}: {got:?}, wanted {want:?}"))
                    } else {
                        Step::Wait
                    };
                }
                match i {
                    0 => c.key(Key::F3, NONE),
                    // Nothing selected: no number.
                    1 => {
                        let p = pos(app, 0, 0.0);
                        c.click(p, NONE);
                    }
                    // Find All's complete results give the number with no count.
                    2 => {
                        app.find_all();
                        if let Some(cnt) = doc(app).match_count.take() {
                            cnt.cancel.cancel();
                        }
                    }
                    3 => c.key(Key::F3, NONE),
                    _ => {
                        c.mark = 0;
                        return check(
                            doc(app).match_count.is_none(),
                            "a count started beside Find All's results",
                        );
                    }
                }
                c.mark += 1;
                c.mark_time = Instant::now();
                Step::Wait
            }),
        );
        s(
            "search: Find All lists both matches",
            Box::new(|app, c| {
                if c.first() {
                    app.find_all();
                    return Step::Wait;
                }
                let d = doc(app);
                let Some(r) = &d.results else {
                    return Step::Fail("no results".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                check(
                    g.matches == vec![(51, 54), (59, 62)],
                    format!("{:?}", g.matches),
                )
            }),
        );
        s(
            "scrollbar marks Find All results and bookmarks",
            Box::new(|app, c| {
                use crate::view::text_view::{MARK_BOOKMARK, MARK_FOUND};
                if c.first() {
                    doc(app).bookmarks = vec![35];
                    return Step::Wait;
                }
                let kinds = doc(app).view.scroll_marks.kinds();
                doc(app).bookmarks.clear();
                check(
                    kinds & MARK_FOUND != 0 && kinds & MARK_BOOKMARK != 0,
                    format!("marks {kinds:#b}"),
                )
            }),
        );
        s(
            "filter: lines with a match, then inverted",
            Box::new(|app, c| {
                let lines = |app: &mut BigTextApp| -> Option<Vec<u64>> {
                    let r = doc(app).filter.as_ref()?;
                    let g = r.data.lock().unwrap();
                    g.done.then(|| g.lines.clone())
                };
                if c.first() {
                    app.search.invert = false;
                    app.start_filter();
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let Some(v) = lines(app) else {
                        return Step::Wait;
                    };
                    if v != vec![51] {
                        return Step::Fail(format!("filter lines {v:?}"));
                    }
                    c.mark = 1;
                    app.search.invert = true;
                    app.start_filter();
                    return Step::Wait;
                }
                let Some(v) = lines(app) else {
                    return Step::Wait;
                };
                app.search.invert = false;
                app.search.show_filter = false;
                doc(app).filter = None;
                check(
                    v == vec![0, 17, 35, 67],
                    format!("inverted filter lines {v:?}"),
                )
            }),
        );
        s(
            "interface in Russian and Uzbek",
            Box::new(|app, c| {
                use crate::app::i18n::{lang, set_lang, tr, Lang};
                if c.first() {
                    set_lang(Lang::Ru);
                    app.search.status = tr("Wrapped around").into();
                    return Step::Wait;
                }
                if c.frames < 4 {
                    return Step::Wait;
                }
                if lang() == Lang::Ru {
                    let ok = tr("File") == "Файл" && app.search.status == "Поиск начат сначала";
                    if !ok {
                        return Step::Fail(format!("status {:?}", app.search.status));
                    }
                    set_lang(Lang::Uz);
                    return Step::Wait;
                }
                let uz = tr("Search") == "Qidiruv";
                set_lang(Lang::En);
                app.search.status.clear();
                check(uz, "Uzbek texts missing")
            }),
        );
        s(
            "font: an installed monospace font, then the built-in one",
            Box::new(|app, c| {
                if c.first() {
                    let Some((_, path)) = crate::app::fonts::system_fonts().into_iter().next()
                    else {
                        return Step::Skip("no monospace font found".into());
                    };
                    app.test_set_font(Some(path));
                    return Step::Wait;
                }
                if c.frames < 4 {
                    return Step::Wait;
                }
                let ok = app.settings.font_path.is_some() && app.fonts.error.is_none();
                let err = app.fonts.error.clone();
                app.test_set_font(None);
                check(
                    ok && app.settings.font_path.is_none(),
                    format!("font error {err:?}"),
                )
            }),
        );
        s(
            "command palette (Ctrl+Shift+P) runs a command",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::P, CTRL_SHIFT);
                    c.push(vec![], NONE);
                    c.typed("word wrap");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                if !doc(app).view.wrap {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("palette open {}", app.palette.is_some()))
                    } else {
                        Step::Wait
                    };
                }
                doc(app).view.wrap = false;
                check(app.palette.is_none(), "palette still open")
            }),
        );
        s(
            "status bar: lines, characters and bytes of the selection",
            Box::new(|app, _c| {
                doc(app).select(0, 35);
                let two_lines = doc(app).selection_stats();
                doc(app).select(6, 10);
                let word = doc(app).selection_stats();
                doc(app).select(0, 0);
                let none = doc(app).selection_stats();
                check(
                    two_lines == Some((2, true, Some(35), 35))
                        && word == Some((1, true, Some(4), 4))
                        && none.is_none(),
                    format!("{two_lines:?} {word:?} {none:?}"),
                )
            }),
        );
        s(
            "highlights and occurrences of the selected word",
            Box::new(|app, _c| {
                app.add_mark(bigtext::search::Query {
                    pattern: "line".into(),
                    case_sensitive: true,
                    ..Default::default()
                });
                let mark = crate::app::marks::fill(app.settings.marks[0].color, true);
                doc(app).select(30, 34);
                let hl = app.view_highlights(true);
                let d = doc(app);
                let v = hl(&d.buf, 0..d.buf.len());
                let marked = v.iter().filter(|x| x.2 == mark).count();
                let occ = v
                    .iter()
                    .filter(|x| x.2 == egui::Color32::from_white_alpha(30))
                    .map(|x| (x.0, x.1))
                    .collect::<Vec<_>>();
                app.settings.marks.clear();
                doc(app).select(0, 0);
                check(
                    marked == 3 && occ == vec![(30, 34), (41, 45), (72, 76)],
                    format!("marked {marked}, occurrences {occ:?}"),
                )
            }),
        );
        s(
            "replace all (undoable batch) + undo",
            Box::new(|app, c| {
                if c.first() {
                    app.search.replace_with = "QUX".into();
                    app.replace_all();
                    return Step::Wait;
                }
                if c.mark != 9 {
                    if doc(app).save_job.is_some() {
                        return Step::Wait;
                    }
                    let t = text(app);
                    if !t.contains("QUX bar QUX baz") {
                        return Step::Fail(format!("after replace {t:?}"));
                    }
                    c.mark = 9;
                    app.search.open = false;
                    c.push(vec![], NONE);
                    c.push(vec![], NONE);
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                check(text(app) == ORIGINAL, "undo of replace all failed")
            }),
        );
        s(
            "Edit → Text: sort the selected lines, then undo",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).select(0, 51);
                    app.text_op(bigtext::textops::Op::SortAsc);
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let t = text(app);
                    if t == ORIGINAL {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail("not sorted".into())
                        } else {
                            Step::Wait
                        };
                    }
                    if !t.starts_with("    indented line\nalpha beta gamma\nthird line here\nfoo")
                        || doc(app).selection() != (0, 51)
                    {
                        return Step::Fail(format!(
                            "sorted {t:?} selection {:?}",
                            doc(app).selection()
                        ));
                    }
                    c.mark = 1;
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                check(text(app) == ORIGINAL, "undo of the sort failed")
            }),
        );
        s(
            "block selection: Alt+drag, copy, type on every row, undo",
            Box::new(|app, c| {
                if c.first() {
                    c.copied.clear();
                    let (a, b) = (pos(app, 0, 0.0), pos(app, 2, 4.0));
                    c.push(
                        vec![
                            Event::PointerMoved(a),
                            Event::PointerButton {
                                pos: a,
                                button: PointerButton::Primary,
                                pressed: true,
                                modifiers: ALT,
                            },
                        ],
                        ALT,
                    );
                    c.push(
                        vec![Event::PointerMoved(Pos2::new(
                            (a.x + b.x) / 2.0,
                            (a.y + b.y) / 2.0,
                        ))],
                        ALT,
                    );
                    c.push(vec![Event::PointerMoved(b)], ALT);
                    c.push(
                        vec![Event::PointerButton {
                            pos: b,
                            button: PointerButton::Primary,
                            pressed: false,
                            modifiers: ALT,
                        }],
                        ALT,
                    );
                    c.push(vec![], NONE);
                    c.event(Event::Copy, CTRL);
                    c.typed("X");
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let t = text(app);
                    if t == ORIGINAL {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail(format!("no block edit, block {:?}", doc(app).view.block))
                        } else {
                            Step::Wait
                        };
                    }
                    let copied = c.copied.last().cloned().unwrap_or_default();
                    // One row per line, joined with the document's line break (LF here).
                    if !t.starts_with("Xa beta gamma\nXindented line\nXd line here\nfoo")
                        || copied != "alph\n    \nthir"
                    {
                        return Step::Fail(format!("text {t:?} copied {copied:?}"));
                    }
                    c.mark = 1;
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                check(
                    text(app) == ORIGINAL && doc(app).view.block.is_none(),
                    "undo of the block edit failed",
                )
            }),
        );
        s(
            "a selection dragged past the right or left edge scrolls the line sideways",
            Box::new(|app, c| {
                // Presses at `from`, moves past the edge to `to` and holds the button there.
                fn drag_and_hold(c: &mut Ctx, from: Pos2, to: Pos2) {
                    c.push(
                        vec![
                            Event::PointerMoved(from),
                            Event::PointerButton {
                                pos: from,
                                button: PointerButton::Primary,
                                pressed: true,
                                modifiers: NONE,
                            },
                        ],
                        NONE,
                    );
                    c.push(vec![Event::PointerMoved(to)], NONE);
                    for _ in 0..30 {
                        c.push(vec![], NONE);
                    }
                    c.push(
                        vec![Event::PointerButton {
                            pos: to,
                            button: PointerButton::Primary,
                            pressed: false,
                            modifiers: NONE,
                        }],
                        NONE,
                    );
                }
                // Whether the caret, on the first line (one cell per byte), is on screen.
                fn caret_shown(d: &Document) -> (bool, String) {
                    let (sx, cw) = (d.view.scroll_x, d.view.cell.x);
                    let w = d.view.text_rect.map_or(0.0, |r| r.width());
                    let x = d.view.caret as f32 * cw;
                    let shown = x >= sx - 0.5 && x <= sx + w + 0.5;
                    let state = format!(
                        "scroll_x {sx}, caret {} at x {x}, anchor {}, text width {w}",
                        d.view.caret, d.view.anchor
                    );
                    (shown, state)
                }
                if c.first() {
                    // Its first line is 300 cells, wider than the window.
                    app.open_path(c.file("wide.txt"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if doc(app).title != "wide.txt" || !wait_ready(app) {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail("wide.txt did not open".into())
                        } else {
                            Step::Wait
                        };
                    }
                    let d = doc(app);
                    d.view.wrap = false;
                    d.view.scroll_x = 0.0;
                    c.mark = 1;
                    // A frame without wrap, so the text area has its final size.
                    c.push(vec![], NONE);
                    return Step::Wait;
                }
                let r = doc(app).view.text_rect.unwrap_or(egui::Rect::NOTHING);
                let y = pos(app, 0, 0.0).y;
                if c.mark == 1 {
                    c.mark = 2;
                    // Over the vertical scrollbar: as far right as a maximized window allows.
                    let from = pos(app, 0, 2.0);
                    drag_and_hold(c, from, Pos2::new(r.right() + 7.0, y));
                    return Step::Wait;
                }
                if c.mark == 2 {
                    let d = doc(app);
                    let (shown, state) = caret_shown(d);
                    if d.view.scroll_x <= 0.0 || !shown || d.view.anchor != 2 {
                        return Step::Fail(format!("dragged right: {state}"));
                    }
                    c.mark = 3;
                    // From the middle of the text into the line numbers.
                    drag_and_hold(c, Pos2::new(r.center().x, y), Pos2::new(r.left() - 40.0, y));
                    return Step::Wait;
                }
                let d = doc(app);
                let (shown, state) = caret_shown(d);
                let ok = d.view.scroll_x == 0.0 && shown && d.view.caret == 0 && d.view.anchor > 0;
                let id = d.id;
                app.close_tab(id, true);
                if let Some(i) = app.docs.iter().position(|d| d.title == "edit.txt") {
                    app.active = i;
                }
                check(ok, format!("dragged left: {state}"))
            }),
        );
        s(
            "go to line (Ctrl+G) and byte offset (Ctrl+Shift+G)",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::G, CTRL);
                    c.push(vec![], NONE);
                    c.typed("3");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    let caret = doc(app).view.caret;
                    if caret != 35 {
                        return Step::Fail(format!("goto line 3 caret {caret}"));
                    }
                    c.key(Key::G, CTRL_SHIFT);
                    c.push(vec![], NONE);
                    c.typed("0x10");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                check(caret == 16, format!("goto offset 0x10 caret {caret}"))
            }),
        );
        s(
            "go to: lines from the caret, from the end, and a share of the file",
            Box::new(|app, _c| {
                use crate::app::goto::parse;
                let d = doc(app);
                let mut at = |t: &str, offset: bool| {
                    d.goto_target(parse(t, offset).expect("parses"));
                    (d.buf.line_of(d.view.caret).0, d.view.caret)
                };
                at("2", false);
                let plus = at("+2", false).0;
                let minus = at("-1", false).0;
                let last = at("$", false).0;
                let before = at("$-1", false).0;
                let (_, half) = at("50%", false);
                let len = d.buf.len();
                let (count, _) = d.buf.line_count();
                let line_start =
                    half == 0 || d.buf.read(half - 1..half).is_some_and(|b| b[0] == b'\n');
                let ok = plus == 3
                    && minus == 2
                    && last == count - 1
                    && before == count - 2
                    && line_start
                    && half <= len / 2 + 1;
                check(ok, format!("+2 → {plus}, -1 → {minus}, $ → {last}, $-1 → {before} of {count}, 50% → {half} of {len}"))
            }),
        );
        s(
            "save (Ctrl+S) writes the file atomically; the status bar says so, no banner over the text",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::End, CTRL);
                    c.typed("X");
                    c.key(Key::S, CTRL);
                    return Step::Wait;
                }
                let d = doc(app);
                if d.save_job.is_some() || !d.is_ready() || d.is_modified() {
                    return Step::Wait;
                }
                let disk = std::fs::read_to_string(c.file("edit.txt")).unwrap_or_default();
                let leftovers = std::fs::read_dir(&c.dir)
                    .map(|r| {
                        r.filter_map(|e| e.ok())
                            .filter(|e| e.file_name().to_string_lossy().ends_with(".bigtext.tmp"))
                            .count()
                    })
                    .unwrap_or(99);
                let banner = doc(app).banner.clone();
                let said = app.notice.as_ref().map(|n| n.text.clone());
                // Without the time it took, unless a slow machine took a second or more.
                let saved = format!("Saved {}", bigtext::jobs::human_bytes(disk.len() as u64));
                let told = said.as_deref().is_some_and(|t| {
                    t == format!("{saved}.") || (t.starts_with(&format!("{saved} in ")) && t.ends_with("s."))
                });
                check(
                    disk == format!("{ORIGINAL}X")
                        && leftovers == 0
                        && banner.is_none()
                        && told,
                    format!(
                        "disk {disk:?}, temp files {leftovers}, banner {banner:?}, status {said:?}"
                    ),
                )
            }),
        );
        s(
            "Ctrl+Z after Ctrl+S brings back text that was cut and saved away",
            Box::new(|app, c| {
                let file = c.file("undo-saved.txt");
                if c.first() {
                    let _ = std::fs::write(&file, "one\ntwo\n");
                    app.open_path(file);
                    return Step::Wait;
                }
                if c.waited() > Duration::from_secs(20) {
                    return Step::Fail(format!("timed out at mark {}", c.mark));
                }
                if !wait_ready(app) || doc(app).save_job.is_some() {
                    return Step::Wait;
                }
                let disk = std::fs::read_to_string(&file).unwrap_or_default();
                match c.mark {
                    0 => {
                        c.key(Key::A, CTRL);
                        c.mark = 1;
                    }
                    1 if doc(app).has_selection() => {
                        c.event(Event::Cut, CTRL);
                        c.mark = 2;
                    }
                    2 if text(app).is_empty() => {
                        c.key(Key::S, CTRL);
                        c.mark = 3;
                    }
                    3 if disk.is_empty() && !doc(app).is_modified() => {
                        c.key(Key::Z, CTRL);
                        c.mark = 4;
                    }
                    4 if text(app) == "one\ntwo\n" => {
                        let modified = doc(app).is_modified();
                        c.key(Key::S, CTRL);
                        c.mark = 5;
                        if !modified || !disk.is_empty() {
                            return Step::Fail(format!("modified {modified}, disk {disk:?}"));
                        }
                    }
                    5 if disk == "one\ntwo\n" && !doc(app).is_modified() => {
                        let id = doc(app).id;
                        app.close_tab(id, true);
                        return Step::Next;
                    }
                    _ => {}
                }
                Step::Wait
            }),
        );
        s(
            "Save anyway over a file changed on disk takes the change banner away",
            Box::new(|app, c| {
                if c.first() {
                    let _ = std::fs::write(c.file("banner-save.txt"), "one\n");
                    app.open_path(c.file("banner-save.txt"));
                    return Step::Wait;
                }
                if c.waited() > Duration::from_secs(20) {
                    let b = doc(app).banner.clone();
                    return Step::Fail(format!("timed out at mark {}, banner {b:?}", c.mark));
                }
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        c.key(Key::End, CTRL);
                        c.typed("two");
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !doc(app).is_modified() {
                            return Step::Wait;
                        }
                        let mut f = std::fs::OpenOptions::new()
                            .append(true)
                            .open(c.file("banner-save.txt"))
                            .unwrap();
                        let _ = f.write_all(b"other\n");
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        if !matches!(doc(app).banner, Some(Banner::ChangedOnDisk { .. })) {
                            return Step::Wait;
                        }
                        c.key(Key::S, CTRL);
                        c.mark = 3;
                        Step::Wait
                    }
                    3 => {
                        // "File changed on disk": focus starts on Cancel; Save anyway is before it.
                        if app.test_confirm_title().is_none() {
                            return Step::Wait;
                        }
                        c.key(Key::Tab, SHIFT);
                        c.mark = 4;
                        Step::Wait
                    }
                    4 => {
                        c.key(Key::Enter, NONE);
                        c.mark = 5;
                        Step::Wait
                    }
                    _ => {
                        let d = doc(app);
                        if d.save_job.is_some() || !d.is_ready() || d.is_modified() {
                            return Step::Wait;
                        }
                        let banner = d.banner.clone();
                        let id = d.id;
                        let disk =
                            std::fs::read_to_string(c.file("banner-save.txt")).unwrap_or_default();
                        let said = app.notice.as_ref().map(|n| n.text.clone());
                        app.test_close(id);
                        c.mark = 0;
                        // The edit is on disk, and the banner about the other change is gone.
                        check(
                            banner.is_none() && disk == "one\ntwo",
                            format!(
                                "banner after the save {banner:?}, disk {disk:?}, status {said:?}"
                            ),
                        )
                    }
                }
            }),
        );
        s(
            "close modified tab asks to save (Esc cancels)",
            Box::new(|app, c| {
                if c.first() {
                    c.typed("Y");
                    c.key(Key::W, CTRL);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    if !app.test_has_confirm() {
                        return Step::Fail("no unsaved-changes prompt".into());
                    }
                    c.key(Key::Escape, NONE);
                    return Step::Wait;
                }
                let ok = !app.test_has_confirm()
                    && doc(app).title == "edit.txt"
                    && doc(app).is_modified();
                if ok {
                    c.key(Key::Z, CTRL);
                }
                check(ok, "prompt did not cancel cleanly")
            }),
        );
        s(
            "closing the window while a save runs still asks about unsaved edits",
            Box::new(|app, c| {
                // An untitled tab with text keeps something unsaved whether the save of
                // edit.txt finishes or is cancelled by the close.
                if c.first() {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    // The previous step leaves its "Y" typed (its Ctrl+Z goes to the closed
                    // prompt): take it back first.
                    if doc(app).is_modified() {
                        doc(app).undo();
                        return Step::Wait;
                    }
                    if text(app) != format!("{ORIGINAL}X") {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("start text {:?}", text(app)))
                        } else {
                            Step::Wait
                        };
                    }
                    let back = app.active;
                    app.new_doc();
                    doc(app).insert_text("unsaved");
                    app.active = back;
                    let d = doc(app);
                    let len = d.buf.len();
                    d.set_caret(len, false);
                    d.insert_text("Q");
                    app.save(false);
                    if doc(app).save_job.is_none() {
                        return Step::Fail("the save did not start".into());
                    }
                    if let Some(ctx) = app.test_ctx() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    c.mark = 1;
                    return Step::Wait;
                }
                if c.mark == 1 {
                    if !app.test_has_confirm() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail("no unsaved-changes prompt".into())
                        } else {
                            Step::Wait
                        };
                    }
                    c.key(Key::Escape, NONE);
                    c.mark = 2;
                    return Step::Wait;
                }
                if app.test_has_confirm() || doc(app).save_job.is_some() {
                    return Step::Wait;
                }
                if let Some(id) = app
                    .docs
                    .iter()
                    .find(|d| d.path.is_none() && d.is_modified())
                    .map(|d| d.id)
                {
                    app.close_tab(id, true);
                }
                if let Some(i) = app.docs.iter().position(|d| d.title == "edit.txt") {
                    app.active = i;
                }
                // Back to the text the next steps expect: without the Q, saved (the save may
                // have finished before the close, and then there is no undo).
                let d = doc(app);
                if d.save_job.is_some() || !d.is_ready() {
                    return Step::Wait;
                }
                if text(app).ends_with('Q') {
                    let d = doc(app);
                    let len = d.buf.len();
                    d.select(len - 1, len);
                    d.delete_selection();
                    return Step::Wait;
                }
                if doc(app).is_modified() {
                    app.save(false);
                    return Step::Wait;
                }
                let disk = std::fs::read_to_string(c.file("edit.txt")).unwrap_or_default();
                if c.waited() > Duration::from_secs(10) {
                    return Step::Fail(format!("disk {disk:?}"));
                }
                if disk != format!("{ORIGINAL}X") {
                    return Step::Wait;
                }
                c.mark = 0;
                Step::Next
            }),
        );
        s(
            "Alt+Z word wrap, hex view, F12 overlay",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::Z, ALT);
                    c.key(Key::F12, NONE);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    if !doc(app).view.wrap || !app.settings.show_perf {
                        return Step::Fail("wrap/perf toggles failed".into());
                    }
                    c.key(Key::Z, ALT);
                    c.key(Key::F12, NONE);
                    let d = doc(app);
                    d.hex = true;
                    d.set_caret(10, false);
                    c.push(vec![], NONE);
                    c.push(vec![], NONE);
                    c.key(Key::ArrowRight, NONE);
                    return Step::Wait;
                }
                let d = doc(app);
                let caret = d.view.caret;
                d.hex = false;
                check(caret == 11 && !d.view.wrap, format!("hex caret {caret}"))
            }),
        );
        s(
            "screenshot: after wrap/hex toggles",
            Box::new(|_app, c| {
                if c.first() {
                    c.pending_shot = c.shot.clone().map(|d| d.join("selftest-before-about.png"));
                }
                if c.waited() < Duration::from_millis(500) {
                    return Step::Wait;
                }
                Step::Next
            }),
        );
        s(
            "About window shows author",
            Box::new(|app, c| {
                if c.first() {
                    app.show_about = true;
                    return Step::Wait;
                }
                // Screenshot once the window's fade-in animation has finished.
                if c.mark == 0 && c.waited() > Duration::from_millis(600) {
                    c.mark = 1;
                    c.pending_shot = c.shot.clone().map(|d| d.join("selftest-about.png"));
                }
                if c.waited() < Duration::from_millis(1200) {
                    return Step::Wait;
                }
                app.show_about = false;
                let d = doc(app);
                let state = format!(
                    "top {} caret {} len {} hex {} wrap {} rows {}",
                    d.view.top,
                    d.view.caret,
                    d.buf.len(),
                    d.hex,
                    d.view.wrap,
                    d.view.rows_on_screen
                );
                c.log.push(format!("about step view state: {state}"));
                check(
                    crate::app::AUTHOR_LINKS
                        .iter()
                        .any(|l| l.2.contains("Erkinbek/bigtext")),
                    "missing repository link",
                )
            }),
        );
        s(
            "bookmarks: Ctrl+F2 toggles, F2 / Shift+F2 navigate",
            Box::new(|app, c| {
                if c.first() {
                    let p1 = pos(app, 1, 3.0);
                    let p3 = pos(app, 3, 3.0);
                    c.click(p1, NONE);
                    c.key(Key::F2, CTRL);
                    c.click(p3, NONE);
                    c.key(Key::F2, CTRL);
                    c.key(Key::Home, CTRL);
                    c.key(Key::F2, NONE);
                    return Step::Wait;
                }
                if c.frames == 2 {
                    let d = doc(app);
                    if d.bookmarks != vec![17, 51] || d.view.caret != 17 {
                        return Step::Fail(format!(
                            "bookmarks {:?} caret {}",
                            d.bookmarks, d.view.caret
                        ));
                    }
                    c.key(Key::F2, NONE);
                    return Step::Wait;
                }
                if c.frames == 3 {
                    if doc(app).view.caret != 51 {
                        return Step::Fail(format!("F2 caret {}", doc(app).view.caret));
                    }
                    c.key(Key::F2, SHIFT);
                    return Step::Wait;
                }
                if c.frames == 4 {
                    if doc(app).view.caret != 17 {
                        return Step::Fail(format!("Shift+F2 caret {}", doc(app).view.caret));
                    }
                    // Typing above a bookmark keeps it on its line.
                    c.key(Key::Home, CTRL);
                    c.typed("ab");
                    return Step::Wait;
                }
                let b = doc(app).bookmarks.clone();
                let ok = b == vec![19, 53];
                c.key(Key::Z, CTRL);
                check(ok, format!("bookmarks after typing {b:?}"))
            }),
        );
        s(
            "split view: two panes, shared caret, independent scroll",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("big.txt"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    c.mark = 1;
                    c.key(Key::Backslash, CTRL);
                    c.push(vec![], NONE);
                    c.push(vec![], NONE);
                    return Step::Wait;
                }
                if c.mark == 1 {
                    let d = doc(app);
                    let Some(sp) = d.split.clone() else {
                        return Step::Fail("split did not open".into());
                    };
                    let Some(r) = sp.text_rect else {
                        return Step::Wait;
                    };
                    // Scroll the lower pane and click into it.
                    let p = Pos2::new(r.left() + 40.0, r.top() + d.view.cell.y * 2.5);
                    c.mark = 2;
                    c.mark_time = Instant::now();
                    c.event(Event::PointerMoved(p), NONE);
                    c.event(
                        Event::MouseWheel {
                            unit: MouseWheelUnit::Line,
                            delta: egui::vec2(0.0, -20.0),
                            phase: TouchPhase::Move,
                            modifiers: NONE,
                        },
                        NONE,
                    );
                    return Step::Wait;
                }
                if c.mark == 2 {
                    // Let egui's smooth scrolling finish before clicking.
                    if c.mark_time.elapsed() < Duration::from_millis(1500) {
                        return Step::Wait;
                    }
                    let d = doc(app);
                    let r = d
                        .split
                        .as_ref()
                        .and_then(|s| s.text_rect)
                        .unwrap_or(egui::Rect::NOTHING);
                    let p = Pos2::new(r.left() + 40.0, r.top() + d.view.cell.y * 2.5);
                    c.mark = 3;
                    c.click(p, NONE);
                    return Step::Wait;
                }
                let d = doc(app);
                let sp = d.split.clone().unwrap_or_default();
                let ok =
                    d.active_pane == 1 && sp.top > 0 && d.view.top == 0 && d.view.caret > sp.top;
                let msg = format!(
                    "active {} pane2 top {} pane1 top {} caret {}",
                    d.active_pane, sp.top, d.view.top, d.view.caret
                );
                if ok {
                    c.key(Key::Backslash, CTRL);
                }
                check(ok, msg)
            }),
        );
        s(
            "syntax highlighting by extension (JSON, log)",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("data.json"));
                    app.open_path(c.file("app.log"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                use crate::view::highlight::Lang;
                let log = Lang::from_path(doc(app).path.as_deref());
                let json = Lang::from_path(Some(&c.file("data.json")));
                check(
                    log == Lang::Log && json == Lang::Json && app.settings.syntax,
                    format!("log {log:?} json {json:?}"),
                )
            }),
        );
        s(
            "highlighting carries a block comment over lines",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("comment.sql"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let at = |s: &str| COMMENT_SQL.find(s).unwrap() as u64;
                let d = doc(app);
                let inside = |off: u64| d.view.hl.get(off).map(|s| s.in_comment());
                let got = [
                    inside(at("SELECT 'is")),
                    inside(at("*/")),
                    inside(at("SELECT 2")),
                ];
                check(
                    got == [Some(true), Some(true), Some(false)],
                    format!("{got:?}"),
                )
            }),
        );
        s(
            "code highlighting: Java by extension, a Javadoc comment and a text block over lines",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("Demo.java"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |s: &str| {
                    DEMO_JAVA[..DEMO_JAVA.find(s).unwrap()]
                        .rfind('\n')
                        .map_or(0, |p| p + 1) as u64
                };
                let d = doc(app);
                let st = |off: u64| d.view.hl.get(off).map(|s| (s.in_comment(), s.in_string()));
                let got = (
                    d.effective_lang(),
                    st(line("A demo")),
                    st(line("inside the")),
                    st(line("int n")),
                );
                let want = (
                    crate::view::highlight::Lang::Java,
                    Some((true, false)),
                    Some((false, true)),
                    Some((false, false)),
                );
                check(got == want, format!("{got:?}"))
            }),
        );
        s("code highlighting: TypeScript template literal over lines; a backtick in a regex opens none", Box::new(|app, c| {
            if c.first() {
                app.open_path(c.file("app.ts"));
                return Step::Wait;
            }
            if !wait_ready(app) {
                return Step::Wait;
            }
            let line = |s: &str| APP_TS[..APP_TS.find(s).unwrap()].rfind('\n').map_or(0, |p| p + 1) as u64;
            let d = doc(app);
            let st = |off: u64| d.view.hl.get(off).map(|s| s.in_string());
            let last = APP_TS.rfind("}\n").unwrap() as u64;
            let got = (d.effective_lang(), st(line("export")), st(line("${name}")), st(last));
            check(got == (crate::view::highlight::Lang::TypeScript, Some(false), Some(true), Some(false)), format!("{got:?}"))
        }));
        s(
            "code highlighting: Rust nested comment and raw string over lines",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("demo.rs"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |s: &str| {
                    DEMO_RS[..DEMO_RS.find(s).unwrap()]
                        .rfind('\n')
                        .map_or(0, |p| p + 1) as u64
                };
                let d = doc(app);
                let st = |off: u64| d.view.hl.get(off).map(|s| (s.in_comment(), s.in_string()));
                let got = (
                    d.effective_lang(),
                    st(line("still a")),
                    st(line("fn main")),
                    st(line("raw \"text")),
                    st(line("\"#;")),
                );
                let want = (
                    crate::view::highlight::Lang::Rust,
                    Some((true, false)),
                    Some((false, false)),
                    Some((false, true)),
                    Some((false, true)),
                );
                check(got == want, format!("{got:?}"))
            }),
        );
        s(
            "code highlighting: PHP between HTML, with a heredoc over lines",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("page.php"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |s: &str| {
                    PAGE_PHP[..PAGE_PHP.find(s).unwrap()]
                        .rfind('\n')
                        .map_or(0, |p| p + 1) as u64
                };
                let d = doc(app);
                let st = |off: u64| d.view.hl.get(off).map(|s| (s.in_html(), s.in_string()));
                let got = (
                    d.effective_lang(),
                    st(line("<title>")),
                    st(line("inside the")),
                    st(line("echo")),
                    st(line("<footer>")),
                );
                let want = (
                    crate::view::highlight::Lang::Php,
                    Some((true, false)),
                    Some((false, true)),
                    Some((false, false)),
                    Some((true, false)),
                );
                check(got == want, format!("{got:?}"))
            }),
        );
        s(
            "code highlighting: a Python script known by its #! line, with a docstring over lines",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("tool"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |s: &str| {
                    TOOL_PY[..TOOL_PY.find(s).unwrap()]
                        .rfind('\n')
                        .map_or(0, |p| p + 1) as u64
                };
                let d = doc(app);
                let st = |off: u64| d.view.hl.get(off).map(|s| s.in_string());
                let got = (
                    d.effective_lang(),
                    st(line("def main")),
                    st(line("def inside")),
                    st(line("print(")),
                );
                check(
                    got == (
                        crate::view::highlight::Lang::Python,
                        Some(false),
                        Some(true),
                        Some(false),
                    ),
                    format!("{got:?}"),
                )
            }),
        );
        s(
            "code highlighting: a shell heredoc over lines",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("deploy.sh"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |s: &str| {
                    DEPLOY_SH[..DEPLOY_SH.find(s).unwrap()]
                        .rfind('\n')
                        .map_or(0, |p| p + 1) as u64
                };
                let d = doc(app);
                let st = |off: u64| d.view.hl.get(off).map(|s| s.in_string());
                let got = (
                    d.effective_lang(),
                    st(line("port=")),
                    st(line("EOF\necho")),
                    st(line("echo")),
                );
                check(
                    got == (
                        crate::view::highlight::Lang::Shell,
                        Some(true),
                        Some(true),
                        Some(false),
                    ),
                    format!("{got:?}"),
                )
            }),
        );
        s(
            "code highlighting: a Kotlin raw string over lines",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("Main.kt"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |s: &str| {
                    MAIN_KT[..MAIN_KT.find(s).unwrap()]
                        .rfind('\n')
                        .map_or(0, |p| p + 1) as u64
                };
                let d = doc(app);
                let st = |off: u64| d.view.hl.get(off).map(|s| s.in_string());
                let got = (
                    d.effective_lang(),
                    st(line("val sql")),
                    st(line("SELECT")),
                    st(line("println")),
                );
                check(
                    got == (
                        crate::view::highlight::Lang::Kotlin,
                        Some(false),
                        Some(true),
                        Some(false),
                    ),
                    format!("{got:?}"),
                )
            }),
        );
        s(
            "Markdown: opens in Preview mode, parses on a worker, and switches to Split mode",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("notes.md"));
                    return Step::Wait;
                }
                let d = doc(app);
                if d.title != "notes.md" || !d.is_ready() || d.md.is_loading() {
                    return Step::Wait;
                }
                if d.md.parsed.headings.is_empty() && c.waited() < Duration::from_secs(3) {
                    return Step::Wait;
                }
                let opened_preview = d.md.mode == crate::view::md_view::MdMode::Preview;
                let has_headings = !d.md.parsed.headings.is_empty();
                let first_painted = d.view.first_paint.is_some();
                app.set_md_mode(crate::view::md_view::MdMode::Split);
                let in_split = doc(app).md.mode == crate::view::md_view::MdMode::Split;
                app.set_md_mode(crate::view::md_view::MdMode::Off);
                check(
                    opened_preview && has_headings && first_painted && in_split,
                    format!(
                        "preview={opened_preview} headings={has_headings} painted={first_painted} split={in_split}"
                    ),
                )
            }),
        );
        s(
            "Markdown: a fenced code block is followed over lines and its `#` is no heading",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("notes.md"));
                    return Step::Wait;
                }
                if doc(app).md.mode != crate::view::md_view::MdMode::Off {
                    app.set_md_mode(crate::view::md_view::MdMode::Off);
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |s: &str| {
                    NOTES_MD[..NOTES_MD.find(s).unwrap()]
                        .rfind('\n')
                        .map_or(0, |p| p + 1) as u64
                };
                let d = doc(app);
                let st = |off: u64| d.view.hl.get(off).map(|s| s.in_string());
                let got = (
                    d.effective_lang(),
                    st(line("```python")),
                    st(line("# a comment")),
                    st(line("## After")),
                );
                check(
                    got == (
                        crate::view::highlight::Lang::Markdown,
                        Some(false),
                        Some(true),
                        Some(false),
                    ),
                    format!("{got:?}"),
                )
            }),
        );
        s("code look: taller rows and indent guides; whitespace marks stay off in code while text shows them", Box::new(|app, c| {
            use crate::app::commands::Cmd;
            let Some(ctx) = app.test_ctx() else { return Step::Fail("no context".into()) };
            if c.first() {
                app.settings.show_ws = true;
                app.settings.show_ws_code = false;
                app.open_path(c.file("settings.py"));
                return Step::Wait;
            }
            if !wait_ready(app) || doc(app).view.guides == 0 && c.waited() < Duration::from_secs(3) {
                return Step::Wait;
            }
            let font = egui::FontId::monospace(app.settings.font_size / ctx.zoom_factor());
            let line = ctx.fonts_mut(|f| f.row_height(&font));
            let (row, guides) = (doc(app).view.cell.y, doc(app).view.guides);
            // In code the menu item switches code's whitespace marks, not text's.
            app.run(&ctx, Cmd::ShowWhitespace);
            let toggled = (app.settings.show_ws_code, app.settings.show_ws);
            app.run(&ctx, Cmd::ShowWhitespace);
            app.settings.show_ws = false;
            let ok = row > line + 1.0 && guides > 0 && toggled == (true, true) && !app.settings.show_ws_code;
            check(ok, format!("row {row} line {line} guides {guides} toggled {toggled:?}"))
        }));
        s("screenshot: code", shot_step("selftest-code.png"));
        s("code colours: Monokai paints code apart from the interface's theme and is kept with the session", Box::new(|app, _c| {
            use crate::app::commands::Cmd;
            use crate::app::theme::{code_colors, CodeTheme};
            let Some(ctx) = app.test_ctx() else { return Step::Fail("no context".into()) };
            app.run(&ctx, Cmd::CodeTheme(CodeTheme::Monokai));
            let bg = code_colors(true).bg;
            let saved = app.test_state_round_trip().code_theme;
            check(bg == egui::Color32::from_rgb(0x27, 0x28, 0x22) && saved == Some(CodeTheme::Monokai), format!("bg {bg:?}, saved {saved:?}"))
        }));
        s(
            "screenshot: code in Monokai",
            shot_step("selftest-code-monokai.png"),
        );
        s(
            "a script the built-in fonts lack (Thai) gets a system font, loaded on a worker",
            Box::new(|app, c| {
                if c.first() {
                    std::fs::write(c.file("thai.txt"), "สวัสดีชาวโลก\n").unwrap();
                    app.open_path(c.file("thai.txt"));
                }
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                let font = egui::FontId::monospace(app.settings.font_size / ctx.zoom_factor());
                if wait_ready(app) && ctx.fonts_mut(|f| f.glyph_width(&font, 'ส')) > 0.0 {
                    return Step::Next;
                }
                match c.waited() {
                    t if t < Duration::from_secs(8) => Step::Wait,
                    _ if cfg!(windows) => Step::Fail("no font for Thai after 8 s".into()),
                    _ => Step::Skip("no system font with Thai".into()),
                }
            }),
        );
        s("interface in Chinese: menus translated, a system font with Chinese characters behind the built-in ones", Box::new(|app, c| {
            use crate::app::i18n::{self, Lang};
            let Some(ctx) = app.test_ctx() else { return Step::Fail("no context".into()) };
            if c.first() {
                i18n::set_lang(Lang::Zh);
                let _ = crate::app::fonts::apply_font(&ctx, None);
                return Step::Wait;
            }
            let file = i18n::tr("File");
            let ok = file != "File" && file.chars().any(|ch| ch as u32 > 0x4e00);
            check(ok, format!("File → {file}"))
        }));
        s(
            "screenshot: Chinese interface",
            shot_step("selftest-zh.png"),
        );
        s(
            "interface in Traditional Chinese: Taiwan texts, the same font with Chinese characters",
            Box::new(|app, c| {
                use crate::app::i18n::{self, Lang};
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                if c.first() {
                    i18n::set_lang(Lang::ZhTw);
                    let _ = crate::app::fonts::apply_font(&ctx, None);
                    return Step::Wait;
                }
                // Simplified says 文件 here, so this tells the two tables apart.
                let file = i18n::tr("File");
                let font = egui::FontId::proportional(14.0);
                let drawn = ctx.fonts_mut(|f| f.glyph_width(&font, '檔')) > 0.0;
                check(
                    file == "檔案" && drawn,
                    format!("File → {file}, 檔 drawn: {drawn}"),
                )
            }),
        );
        s(
            "screenshot: Traditional Chinese interface",
            shot_step("selftest-zh-tw.png"),
        );
        s(
            "updates: the first start asks before checking; Escape puts the question off",
            Box::new(|app, c| {
                if c.first() {
                    app.update.test_ask();
                    return Step::Wait;
                }
                if c.frames == 2 {
                    if app.update.test_state() != (false, false, true) || app.update.auto {
                        return Step::Fail(format!(
                            "before: {:?}, auto {}",
                            app.update.test_state(),
                            app.update.auto
                        ));
                    }
                    c.key(Key::Escape, NONE);
                    return Step::Wait;
                }
                let st = app.update.test_state();
                check(
                    st == (false, true, false) && !app.update.auto,
                    format!("after Escape: {st:?}, auto {}", app.update.auto),
                )
            }),
        );
        s(
            "interface back in English",
            Box::new(|app, _c| {
                use crate::app::i18n::{self, Lang};
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                i18n::set_lang(Lang::En);
                let _ = crate::app::fonts::apply_font(&ctx, None);
                check(i18n::tr("File") == "File", "English")
            }),
        );
        s(
            "code colours back to the theme's",
            Box::new(|app, _c| {
                use crate::app::commands::Cmd;
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                app.run(&ctx, Cmd::CodeTheme(crate::app::theme::CodeTheme::Auto));
                check(
                    crate::app::theme::code_colors(true).bg
                        == egui::Color32::from_rgb(0x23, 0x27, 0x2e),
                    "One Dark again",
                )
            }),
        );
        s(
            "brackets and quotes pair themselves in code; Enter after `:` or between `{}` indents",
            Box::new(|app, c| {
                let want = "def f():\n    print(\"hi\"){\n        \n    }\n";
                match c.mark {
                    0 => {
                        if c.first() {
                            app.open_path(c.file("pairs.py"));
                        }
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        doc(app).set_caret(8, false);
                        // `"` and `)` step over their partners; Backspace takes `[]` at once.
                        c.key(Key::Enter, NONE);
                        c.typed("print(\"hi\")[");
                        c.key(Key::Backspace, NONE);
                        c.typed("{");
                        c.key(Key::Enter, NONE);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 if text(app) == want
                        && doc(app).view.caret == want.find("{\n").unwrap() as u64 + 10 =>
                    {
                        c.mark = 0;
                        Step::Next
                    }
                    _ if c.waited() > Duration::from_secs(4) => Step::Fail(format!(
                        "text {:?} caret {}",
                        text(app),
                        doc(app).view.caret
                    )),
                    _ => Step::Wait,
                }
            }),
        );
        s(
            "go to symbol (Ctrl+R): the file's functions and classes, a few letters go to one",
            Box::new(|app, c| {
                let line_of = |s: &str| {
                    SETTINGS_PY[..SETTINGS_PY.find(s).unwrap()]
                        .matches('\n')
                        .count() as u64
                };
                match c.mark {
                    0 => {
                        if c.first() {
                            app.open_path(c.file("settings.py"));
                        }
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        doc(app).set_caret(0, false);
                        c.key(Key::R, CTRL);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 if app
                        .symbols
                        .as_ref()
                        .is_some_and(|s| s.open && s.list.is_some()) =>
                    {
                        c.typed("load");
                        c.key(Key::Enter, NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 if !app.symbols_open() => {
                        c.mark = 0;
                        let names: Vec<String> = app
                            .symbols
                            .as_ref()
                            .and_then(|s| s.list.as_ref())
                            .map(|l| l.iter().map(|s| s.name.clone()).collect())
                            .unwrap_or_default();
                        let d = doc(app);
                        let (line, _) = d.buf.line_of(d.view.caret);
                        check(
                            line == line_of("    def load")
                                && names == ["_bool", "Settings", "load"],
                            format!("line {line}, symbols {names:?}"),
                        )
                    }
                    _ if c.waited() > Duration::from_secs(4) => {
                        Step::Fail(format!("step {}", c.mark))
                    }
                    _ => Step::Wait,
                }
            }),
        );
        s("toggle comment (Ctrl+/): the caret's line gets `# ` and loses it again, the caret moving with the text", Box::new(|app, c| {
            let at = SETTINGS_PY.find("import os").unwrap() as u64 + 3;
            match c.mark {
                0 => {
                    if c.first() {
                        app.open_path(c.file("settings.py"));
                    }
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    doc(app).set_caret(at, false);
                    c.key(Key::Slash, CTRL);
                    c.mark = 1;
                    Step::Wait
                }
                1 if text(app).contains("\n# import os\n") && doc(app).view.caret == at + 2 => {
                    c.key(Key::Slash, CTRL);
                    c.mark = 2;
                    Step::Wait
                }
                2 if text(app) == SETTINGS_PY && doc(app).view.caret == at => {
                    c.mark = 0;
                    Step::Next
                }
                _ if c.waited() > Duration::from_secs(3) => Step::Fail(format!("step {} caret {} at {at}", c.mark, doc(app).view.caret)),
                _ => Step::Wait,
            }
        }));
        s(
            "follow reads the file in chunks, not mapped",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("rot.log"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    doc(app).follow = true;
                    c.mark = 1;
                    return Step::Wait;
                }
                let d = doc(app);
                let kind = d.buf.source.kind_name();
                if kind != "chunked" || d.reloading || !d.is_ready() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("backing {kind}"))
                    } else {
                        Step::Wait
                    };
                }
                check(!d.buf.is_empty() && d.follow, "following")
            }),
        );
        s(
            "follow: a log truncated and written again (copytruncate) is followed from its end",
            Box::new(|app, c| {
                if c.first() {
                    if let Err(e) = std::fs::write(c.file("rot.log"), "fresh 1\nfresh 2\n") {
                        return Step::Fail(format!("could not truncate the followed file: {e}"));
                    }
                    return Step::Wait;
                }
                let t = text(app);
                let d = doc(app);
                if t != "fresh 1\nfresh 2\n" || d.rotations == 0 || d.reloading {
                    return if c.waited() > Duration::from_secs(8) {
                        Step::Fail(format!("rotations {}, text {:?}", doc(app).rotations, t))
                    } else {
                        Step::Wait
                    };
                }
                let d = doc(app);
                check(
                    d.view.caret == d.buf.len()
                        && matches!(d.banner, Some(crate::app::document::Banner::Rotated(_))),
                    format!(
                        "caret {} of {}, banner {:?}",
                        d.view.caret,
                        d.buf.len(),
                        d.banner.is_some()
                    ),
                )
            }),
        );
        s(
            "follow: a log renamed away and created again is followed in the new file",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).banner = None;
                    let r = std::fs::rename(c.file("rot.log"), c.file("rot.log.1"))
                        .and_then(|_| std::fs::write(c.file("rot.log"), "new file line\n"));
                    if let Err(e) = r {
                        return Step::Fail(format!("could not rotate the followed file: {e}"));
                    }
                    return Step::Wait;
                }
                let t = text(app);
                let d = doc(app);
                let to = match &d.banner {
                    Some(crate::app::document::Banner::Rotated(to)) => to.clone(),
                    _ => None,
                };
                if t != "new file line\n" || to.is_none() || d.reloading {
                    return if c.waited() > Duration::from_secs(8) {
                        Step::Fail(format!("text {t:?}, rotated to {to:?}"))
                    } else {
                        Step::Wait
                    };
                }
                let named = to
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .is_some_and(|n| n == "rot.log.1");
                d.follow = false;
                check(
                    named && d.rotations >= 2,
                    format!("rotated to {to:?}, rotations {}", d.rotations),
                )
            }),
        );
        s(
            "an archive lists its files; the one picked (a .gz inside) opens unpacked",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("bundle.zip"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(8);
                if c.mark == 0 {
                    let n = app.archive_picker.as_ref().map(|p| p.members.len());
                    if n != Some(3) {
                        return if waited {
                            Step::Fail(format!("picker {n:?}"))
                        } else {
                            Step::Wait
                        };
                    }
                    app.pick_archive_member("logs/old/app.log.gz");
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some(i) = app
                    .docs
                    .iter()
                    .position(|d| d.title == "bundle.zip › app.log.gz" && d.is_ready())
                else {
                    return if waited {
                        Step::Fail(format!(
                            "tabs {:?}",
                            app.docs.iter().map(|d| d.title.clone()).collect::<Vec<_>>()
                        ))
                    } else {
                        Step::Wait
                    };
                };
                app.active = i;
                let d = doc(app);
                let (ro, temp, member) = (d.read_only, d.temporary, d.member.clone());
                let t = text(app);
                check(
                    t == "packed line\n"
                        && ro
                        && temp
                        && member.as_deref() == Some("logs/old/app.log.gz"),
                    format!("text {t:?}, read-only {ro}, temporary {temp}, member {member:?}"),
                )
            }),
        );
        s(
            "a zip with one file and an .xz file open straight away",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("single.zip"));
                    app.open_path(c.file("small.log.xz"));
                    return Step::Wait;
                }
                let text_of = |app: &BigTextApp, title: &str| {
                    app.docs
                        .iter()
                        .find(|d| d.title == title && d.is_ready())
                        .and_then(|d| d.buf.read(0..d.buf.len()))
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                };
                let (zip, xz) = (
                    text_of(app, "single.zip › only.log"),
                    text_of(app, "small.log.xz"),
                );
                if zip.is_none() || xz.is_none() {
                    return if c.waited() > Duration::from_secs(8) {
                        Step::Fail(format!("zip {zip:?}, xz {xz:?}"))
                    } else {
                        Step::Wait
                    };
                }
                check(
                    zip.as_deref() == Some("only\n")
                        && xz.as_deref() == Some("from xz\n")
                        && app.archive_picker.is_none(),
                    format!("zip {zip:?}, xz {xz:?}"),
                )
            }),
        );
        s(
            "low free space: unpacking asks first, Continue goes on",
            Box::new(|app, c| {
                if c.first() {
                    std::env::set_var("BIGTEXT_FAKE_FREE", "1000");
                    app.open_path(c.file("space.log.gz"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(8);
                if c.mark == 0 {
                    if !app.test_has_confirm() {
                        return if waited {
                            Step::Fail("no low-space question".into())
                        } else {
                            Step::Wait
                        };
                    }
                    app.test_accept_confirm();
                    c.mark = 1;
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return if waited {
                        Step::Fail("the copy did not open after Continue".into())
                    } else {
                        Step::Wait
                    };
                }
                std::env::remove_var("BIGTEXT_FAKE_FREE");
                let n = doc(app).buf.len();
                check(
                    n == 330_000 && doc(app).unpacked_from.is_some(),
                    format!("{n} bytes"),
                )
            }),
        );
        s(
            "low free space: saving asks first, Continue saves",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("space-save.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(8);
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        std::env::set_var("BIGTEXT_FAKE_FREE", "1000");
                        c.key(Key::Home, CTRL);
                        c.typed("x");
                        c.key(Key::S, CTRL);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !app.test_has_confirm() {
                            return if waited {
                                Step::Fail("no low-space question".into())
                            } else {
                                Step::Wait
                            };
                        }
                        std::env::remove_var("BIGTEXT_FAKE_FREE");
                        app.test_accept_confirm();
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        let d = doc(app);
                        if d.save_job.is_some() || d.is_modified() || !d.is_ready() {
                            return if waited {
                                Step::Fail("the save did not finish after Continue".into())
                            } else {
                                Step::Wait
                            };
                        }
                        let disk =
                            std::fs::read_to_string(c.file("space-save.txt")).unwrap_or_default();
                        check(
                            disk.starts_with("xsave me\n"),
                            format!("disk starts {:?}", &disk[..disk.len().min(12)]),
                        )
                    }
                }
            }),
        );
        s(
            "File → Properties counts lines and breaks and hashes the file",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("props.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(8);
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    c.key(Key::I, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some(p) = &app.properties else {
                    return if waited {
                        Step::Fail("Ctrl+I did not open the properties".into())
                    } else {
                        Step::Wait
                    };
                };
                let (st, sha) = {
                    let g = p.data.lock().unwrap();
                    (g.stats, g.sha.clone())
                };
                let Some(st) = st.filter(|s| s.done) else {
                    return if waited {
                        Step::Fail("no figures".into())
                    } else {
                        Step::Wait
                    };
                };
                if c.mark == 1 {
                    if (
                        st.lines,
                        st.crlf,
                        st.lf,
                        st.longest.0,
                        st.longest.1,
                        st.final_break,
                    ) != (4, 1, 2, 16, 2, false)
                    {
                        return Step::Fail(format!("{st:?}"));
                    }
                    c.mark = 2;
                    return Step::Wait;
                }
                if c.mark == 2 {
                    // The Compute button.
                    app.test_properties_sha();
                    c.mark = 3;
                    return Step::Wait;
                }
                let Some(h) = sha else {
                    return if waited {
                        Step::Fail("no SHA-256".into())
                    } else {
                        Step::Wait
                    };
                };
                use sha2::Digest;
                let want: String =
                    sha2::Sha256::digest(std::fs::read(c.file("props.txt")).unwrap_or_default())
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect();
                app.properties = None;
                check(h == want, format!("{h} != {want}"))
            }),
        );
        s(
            "unsaved edits are journaled after a pause, and the journal goes once they are undone",
            Box::new(|app, c| {
                let dir = c.dir.join("recovery");
                if c.first() {
                    app.start_recovery(Some(dir.clone()));
                    app.recovery.enabled = true;
                    app.open_path(c.file("journal.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(8);
                let id = format!("{}-{}", std::process::id(), doc(app).id);
                let pieces = dir.join(format!("{id}.pieces"));
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        c.key(Key::Home, CTRL);
                        c.typed("abc");
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !pieces.exists() {
                            return if waited {
                                Step::Fail("no journal after the pause".into())
                            } else {
                                Step::Wait
                            };
                        }
                        let add = std::fs::read(dir.join(format!("{id}.add"))).unwrap_or_default();
                        if add != b"abc" {
                            return Step::Fail(format!("journaled bytes {add:?}"));
                        }
                        c.key(Key::Z, CTRL);
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        if doc(app).is_modified() || pieces.exists() {
                            return if waited {
                                Step::Fail("the journal stayed after the undo".into())
                            } else {
                                Step::Wait
                            };
                        }
                        Step::Next
                    }
                }
            }),
        );
        s(
            "a journal a crashed BigText left is offered and puts the edits back",
            Box::new(|app, c| {
                use crate::app::recovery::{self, Journal};
                let dir = c.dir.join("recovery");
                if c.first() {
                    let path = c.file("journal.txt");
                    let m = std::fs::metadata(&path).unwrap();
                    let j = Journal {
                        id: "999999-7".into(),
                        title: "journal.txt".into(),
                        path: Some(path.clone()),
                        len: m.len(),
                        mtime: m
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()),
                        codec: bigtext::encoding::Codec::utf8(),
                        pieces: vec![
                            (bigtext::text::Buf::Add, 0, 4),
                            (bigtext::text::Buf::Orig, 0, m.len()),
                        ],
                        add_len: 4,
                        alternate: false,
                        saved: None,
                    };
                    let _ = std::fs::write(dir.join("999999-7.add"), b"NEW ");
                    let _ = std::fs::write(dir.join("999999-7.pieces"), recovery::format(&j));
                    app.scan_recovery();
                    let Some(i) = app.recovery.offered.iter().position(|j| j.id == "999999-7")
                    else {
                        return Step::Fail(format!(
                            "not offered: {:?}",
                            app.recovery
                                .offered
                                .iter()
                                .map(|j| j.id.clone())
                                .collect::<Vec<_>>()
                        ));
                    };
                    app.restore_journal(i);
                    return Step::Wait;
                }
                let exists = dir.join("999999-7.pieces").exists();
                if c.mark == 1 {
                    // Closed without saving: the restored journal is not needed any more.
                    if exists && c.waited() < Duration::from_secs(3) {
                        return Step::Wait;
                    }
                    c.mark = 0;
                    return check(
                        !exists && app.recovery.offered.is_empty(),
                        format!("journal removed {}", !exists),
                    );
                }
                let t = text(app);
                let d = doc(app);
                if t != "NEW first line\nsecond line\n" || !d.is_modified() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("text {t:?}"))
                    } else {
                        Step::Wait
                    };
                }
                // Kept until the document's own journal is written: a crash right after the
                // restore must not lose the edits.
                if !exists {
                    return Step::Fail("the journal went before the document's own one".into());
                }
                let id = d.id;
                app.test_close(id);
                c.mark = 1;
                c.mark_time = Instant::now();
                Step::Wait
            }),
        );
        s(
            "filter DEBUG, delete these lines in place (one undo), then keep only them",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("drop.log"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(8);
                let filtered = |app: &mut BigTextApp| {
                    doc(app)
                        .filter
                        .as_ref()
                        .is_some_and(|r| r.data.lock().unwrap().done)
                };
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        app.search.query = bigtext::search::Query {
                            pattern: "DEBUG".into(),
                            case_sensitive: true,
                            ..Default::default()
                        };
                        app.search.invert = false;
                        app.start_filter();
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !filtered(app) {
                            return if waited {
                                Step::Fail("the filter did not finish".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.remove_filtered_lines(false);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        let t = text(app);
                        if t != "10:00 INFO a\n10:03 INFO d\n10:04 WARN e\n" {
                            return if waited {
                                Step::Fail(format!("after delete {t:?}"))
                            } else {
                                Step::Wait
                            };
                        }
                        c.key(Key::Z, CTRL);
                        c.mark = 3;
                        Step::Wait
                    }
                    3 => {
                        if doc(app).is_modified() {
                            return if waited {
                                Step::Fail("undo did not bring the lines back".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.start_filter();
                        c.mark = 4;
                        Step::Wait
                    }
                    4 => {
                        if !filtered(app) {
                            return if waited {
                                Step::Fail("the filter did not finish".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.remove_filtered_lines(true);
                        c.mark = 5;
                        Step::Wait
                    }
                    _ => {
                        let t = text(app);
                        if t != "10:01 DEBUG b\n10:02 DEBUG c\n10:05 DEBUG f\n" {
                            return if waited {
                                Step::Fail(format!("after keep {t:?}"))
                            } else {
                                Step::Wait
                            };
                        }
                        c.key(Key::Z, CTRL);
                        app.search.show_filter = false;
                        app.search.query = bigtext::search::Query::default();
                        Step::Next
                    }
                }
            }),
        );
        s(
            "UPPERCASE on 72 MB: asks, then rewrites the file on disk",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("big-case.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(30);
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        app.text_op(bigtext::textops::Op::Upper);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !app.test_has_confirm() {
                            return if waited {
                                Step::Fail("no question before changing on disk".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.test_accept_confirm();
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        let d = doc(app);
                        let busy = d.save_job.is_some() || !d.is_ready();
                        let head = d.buf.read(0..16).map(|b| b.to_vec()).unwrap_or_default();
                        if busy || head != b"ABC DEF\nABC DEF\n" {
                            return if waited {
                                Step::Fail(format!("head {:?}", String::from_utf8_lossy(&head)))
                            } else {
                                Step::Wait
                            };
                        }
                        let len = d.buf.len();
                        let disk = std::fs::metadata(c.file("big-case.txt"))
                            .map(|m| m.len())
                            .unwrap_or(0);
                        let id = d.id;
                        app.test_close(id);
                        check(
                            len == 72_000_000 && disk == len,
                            format!("{len} bytes, {disk} on disk"),
                        )
                    }
                }
            }),
        );
        s(
            "Base64 decode the word at the caret, then encode the result back",
            Box::new(|app, c| {
                use bigtext::textops::Op;
                if c.first() {
                    app.open_path(c.file("codec.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(5);
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        doc(app).set_caret(10, false);
                        app.text_op(Op::B64Decode);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let t = text(app);
                        if !t.starts_with("data: hello world\n") {
                            return if waited {
                                Step::Fail(format!("decoded {:?}", &t[..t.len().min(30)]))
                            } else {
                                Step::Wait
                            };
                        }
                        // The decoded text stays selected.
                        app.text_op(Op::B64Encode);
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        let t = text(app);
                        if t != CODEC_TXT {
                            return if waited {
                                Step::Fail(format!("encoded {:?}", &t[..t.len().min(30)]))
                            } else {
                                Step::Wait
                            };
                        }
                        Step::Next
                    }
                }
            }),
        );
        s(
            "a JWT and bytes that are not text are shown, not put in the document",
            Box::new(|app, c| {
                use bigtext::textops::Op;
                if c.first() {
                    app.text_result = None;
                    let at = CODEC_TXT.find("eyJzdWI").unwrap_or(0) as u64;
                    doc(app).set_caret(at, false);
                    app.text_op(Op::B64Decode);
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(5);
                if c.mark == 0 {
                    let Some(r) = &app.text_result else {
                        return if waited {
                            Step::Fail("no JWT window".into())
                        } else {
                            Step::Wait
                        };
                    };
                    if !(r.text.contains("\"name\": \"Ann\"")
                        && r.text.contains("\"alg\": \"HS256\"")
                        && !r.binary)
                    {
                        return Step::Fail(r.text.clone());
                    }
                    app.text_result = None;
                    let at = CODEC_TXT.find("AAEC").unwrap_or(0) as u64 + 1;
                    doc(app).set_caret(at, false);
                    app.text_op(Op::B64Decode);
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some(r) = &app.text_result else {
                    return if waited {
                        Step::Fail("no window for the bytes".into())
                    } else {
                        Step::Wait
                    };
                };
                let ok =
                    r.binary && r.bytes == [0, 1, 2] && r.text.starts_with("00000000  00 01 02");
                let unchanged = text(app) == CODEC_TXT;
                app.text_result = None;
                check(
                    ok && unchanged,
                    format!("result ok {ok}, document unchanged {unchanged}"),
                )
            }),
        );
        s(
            "Shift+Alt+arrows make a block from the keyboard; typing fills every row",
            Box::new(|app, c| {
                const SHIFT_ALT: Modifiers = Modifiers {
                    alt: true,
                    ctrl: false,
                    shift: true,
                    mac_cmd: false,
                    command: false,
                };
                if c.first() {
                    app.open_path(c.file("cols.txt"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    doc(app).set_caret(1, false);
                    c.key(Key::ArrowDown, SHIFT_ALT);
                    c.key(Key::ArrowDown, SHIFT_ALT);
                    c.key(Key::ArrowRight, SHIFT_ALT);
                    c.typed("X");
                    c.mark = 1;
                    return Step::Wait;
                }
                let t = text(app);
                if t != "aXaa\nbXbb\ncXcc\ndddd\n" {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("{t:?}, block {:?}", doc(app).view.block))
                    } else {
                        Step::Wait
                    };
                }
                Step::Next
            }),
        );
        s(
            "Column editor: numbers on the block's rows, then a column down to the end on disk",
            Box::new(|app, c| {
                use bigtext::column_edit::ColumnGen;
                let waited = c.waited() > Duration::from_secs(8);
                match c.mark {
                    0 => {
                        if !app.apply_column_edit(
                            ColumnGen::Numbers {
                                start: 1,
                                step: 1,
                                width: 2,
                                hex: false,
                            },
                            false,
                        ) {
                            return Step::Fail("no block to fill".into());
                        }
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let t = text(app);
                        if t != "aX01aa\nbX02bb\ncX03cc\ndddd\n" {
                            return if waited {
                                Step::Fail(format!("numbered {t:?}"))
                            } else {
                                Step::Wait
                            };
                        }
                        doc(app).view.block = None;
                        doc(app).set_caret(7, false);
                        app.apply_column_edit(ColumnGen::Text(">".into()), true);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        if !app.test_has_confirm() {
                            return if waited {
                                Step::Fail("no question before rewriting".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.test_accept_confirm();
                        c.mark = 3;
                        Step::Wait
                    }
                    _ => {
                        let disk = std::fs::read_to_string(c.file("cols.txt")).unwrap_or_default();
                        let d = doc(app);
                        if disk != "aX01aa\n>bX02bb\n>cX03cc\n>dddd\n"
                            || d.save_job.is_some()
                            || !d.is_ready()
                        {
                            return if waited {
                                Step::Fail(format!("disk {disk:?}"))
                            } else {
                                Step::Wait
                            };
                        }
                        Step::Next
                    }
                }
            }),
        );
        s(
            "Count duplicate lines opens a table, most frequent first",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("dups.txt"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    app.text_op(bigtext::textops::Op::CountDuplicates);
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some(i) = app
                    .docs
                    .iter()
                    .position(|d| d.title == "Line counts of dups.txt" && d.is_ready())
                else {
                    return if c.waited() > Duration::from_secs(8) {
                        Step::Fail("no counts table".into())
                    } else {
                        Step::Wait
                    };
                };
                app.active = i;
                let t = text(app);
                check(
                    t == "count,line\n3,apple\n2,pear\n1,fig\n" && doc(app).table,
                    format!("{t:?}"),
                )
            }),
        );
        s(
            "Remove duplicate lines on 69 MB: sorted on disk through temporary runs",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("sort-big.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(60);
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        app.text_op(bigtext::textops::Op::Unique);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !app.test_has_confirm() {
                            return if waited {
                                Step::Fail("no question before sorting on disk".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.test_accept_confirm();
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        let d = doc(app);
                        if d.save_job.is_some() || !d.is_ready() || d.buf.len() != 60_000 {
                            return if waited {
                                Step::Fail(format!("{} bytes", doc(app).buf.len()))
                            } else {
                                Step::Wait
                            };
                        }
                        let disk =
                            std::fs::read_to_string(c.file("sort-big.txt")).unwrap_or_default();
                        let want: String = (0..10_000).map(|i| format!("k{i:04}\n")).collect();
                        let id = d.id;
                        app.test_close(id);
                        check(disk == want, format!("{} bytes on disk", disk.len()))
                    }
                }
            }),
        );
        s(
            "a second launch opens its file here, at its line",
            Box::new({
                let mut child: Option<std::process::Child> = None;
                move |app, c| {
                    let dir = c.dir.join("instance");
                    if c.first() {
                        app.start_instance_server(dir.join("instance.lock"));
                        let arg = format!("{}:2", c.file("inst.txt").display());
                        match std::process::Command::new(
                            std::env::current_exe().unwrap_or_default(),
                        )
                        .arg(arg)
                        .env("BIGTEXT_INSTANCE_DIR", &dir)
                        .env("BIGTEXT_NO_STATE", "1")
                        .spawn()
                        {
                            Ok(ch) => child = Some(ch),
                            Err(e) => {
                                return Step::Fail(format!("could not start a second BigText: {e}"))
                            }
                        }
                        return Step::Wait;
                    }
                    let exited = child.as_mut().and_then(|ch| ch.try_wait().ok().flatten());
                    // The caret starts at an estimate and moves to the line once it is indexed.
                    let opened = app.docs.iter().position(|d| {
                        d.title == "inst.txt"
                            && d.is_ready()
                            && d.buf.index.is_done()
                            && d.view.pending_goto_line.is_none()
                    });
                    if exited.is_none() || opened.is_none() {
                        if c.waited() > Duration::from_secs(15) {
                            if let Some(ch) = child.as_mut() {
                                let _ = ch.kill();
                            }
                            return Step::Fail(format!(
                                "second launch exited {exited:?}, tab opened {}",
                                opened.is_some()
                            ));
                        }
                        return Step::Wait;
                    }
                    let i = opened.unwrap_or(0);
                    app.active = i;
                    let d = doc(app);
                    let line = d.buf.line_of(d.view.caret).0;
                    check(
                        exited.is_some_and(|s| s.success()) && line == 1,
                        format!("exit {exited:?}, caret line {line}"),
                    )
                }
            }),
        );
        s(
            "Show in folder points at the file, or the archive an unpacked copy came from",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("packed.log.gz"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("the .gz did not open".into())
                    } else {
                        Step::Wait
                    };
                }
                let id = doc(app).id;
                let p = app.shell_path(id);
                let cmd = p
                    .as_deref()
                    .map(|p| crate::app::shell::command(crate::app::shell::ShellAction::Reveal, p));
                let args: Vec<String> = cmd
                    .as_ref()
                    .map(|c| {
                        c.get_args()
                            .map(|a| a.to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                app.test_close(id);
                let ok = p.as_deref().is_some_and(|p| p.ends_with("packed.log.gz"))
                    && (!cfg!(windows)
                        || args.first().is_some_and(|a| {
                            a.starts_with("/select,") && a.contains("packed.log.gz")
                        }));
                check(ok, format!("{p:?} {args:?}"))
            }),
        );
        s(
            "Ctrl+Shift+V lists what was copied; Down, Enter pastes the one before",
            Box::new(|app, c| {
                if c.first() {
                    app.clips.items.clear();
                    app.open_path(c.file("cols.txt"));
                    return Step::Wait;
                }
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        if let Some(ctx) = app.test_ctx() {
                            ctx.copy_text("first clip".into());
                            ctx.copy_text("second clip".into());
                        }
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if app.clips.items.len() < 2 {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail(format!("history {:?}", app.clips.items))
                            } else {
                                Step::Wait
                            };
                        }
                        doc(app).set_caret(0, false);
                        c.key(Key::V, CTRL_SHIFT);
                        c.key(Key::ArrowDown, NONE);
                        c.key(Key::Enter, NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        let t = text(app);
                        if !t.starts_with("first clip") {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail(format!(
                                    "{:?}, window {:?}",
                                    &t[..t.len().min(20)],
                                    app.clips.open
                                ))
                            } else {
                                Step::Wait
                            };
                        }
                        c.key(Key::Z, CTRL);
                        check(
                            app.clips.open.is_none() && app.clips.items[0] == "first clip",
                            format!("{:?}", app.clips.items),
                        )
                    }
                }
            }),
        );
        s(
            "Copy as Markdown: a fenced log block captioned file:line",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("md.log"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    let len = doc(app).buf.len();
                    doc(app).select(0, len);
                    c.copied.clear();
                    if let Some(ctx) = app.test_ctx() {
                        app.copy_as(&ctx, crate::app::copy_as::CopyAs::Markdown);
                    }
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some(got) = c.copied.last().cloned() else {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail("nothing copied".into())
                    } else {
                        Step::Wait
                    };
                };
                check(got == "md.log:1\n```log\n2024-05-01 10:00:00 INFO start\n2024-05-01 10:00:01 ERROR <boom>\n```\n", format!("{got:?}"))
            }),
        );
        s(
            "Export lines between two times",
            Box::new(|app, c| {
                if c.first() {
                    let _ = std::fs::remove_file(c.file("levels-between.log"));
                    app.open_path(c.file("levels.log"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    let t = |s: &str| bigtext::timestamp::parse(s);
                    app.export_times(
                        t("2024-05-01 10:00:01"),
                        t("10:00:03"),
                        Some(c.file("levels-between.log")),
                    );
                    c.mark = 1;
                    return Step::Wait;
                }
                let out = std::fs::read_to_string(c.file("levels-between.log")).unwrap_or_default();
                if out.is_empty() || !app.tasks.is_empty() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("nothing written".into())
                    } else {
                        Step::Wait
                    };
                }
                check(
                    out.starts_with("2024-05-01 10:00:01 DEBUG") && out.lines().count() == 3,
                    format!("{out:?}"),
                )
            }),
        );
        s(
            "compare files (streaming diff)",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("diff-a.txt"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    c.mark = 1;
                    app.start_diff(c.file("diff-b.txt"));
                    return Step::Wait;
                }
                let Some(r) = &app.diff else {
                    return Step::Fail("no diff results".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let got: Vec<(u64, u64, u64, u64)> = g
                    .hunks
                    .iter()
                    .map(|h| (h.a_line, h.a_count, h.b_line, h.b_count))
                    .collect();
                drop(g);
                check(
                    got == vec![(100, 1, 100, 1), (1501, 0, 1501, 1)],
                    format!("{got:?}"),
                )
            }),
        );
        s(
            "F7 / Shift+F7 step through the differences, around the ends",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).set_caret(0, false);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                let line = doc(app).buf.line_of(caret).0;
                let want = [None, Some(100), Some(1501), Some(100), Some(1501)];
                if let Some(w) = want[c.mark as usize] {
                    if line != w {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail(format!("stage {}: line {line}, want {w}", c.mark))
                        } else {
                            Step::Wait
                        };
                    }
                }
                if c.mark as usize == want.len() - 1 {
                    c.mark = 0;
                    app.diff = None;
                    return Step::Next;
                }
                c.key(Key::F7, if c.mark == 3 { SHIFT } else { NONE });
                c.mark += 1;
                Step::Wait
            }),
        );
        s(
            "side by side: the other file opens beside, its lines marked, scrolling along",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("diff-a.txt"));
                    app.side_by_side = true;
                    app.start_diff(c.file("diff-b.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(5);
                let Some(r) = &app.diff else {
                    return Step::Fail("no comparison".into());
                };
                let done = r.data.lock().unwrap().done;
                let b_ready = r.side.as_ref().is_some_and(|s| s.doc.is_ready());
                if !done || !b_ready {
                    return if waited {
                        Step::Fail(format!("done {done}, B ready {b_ready}"))
                    } else {
                        Step::Wait
                    };
                }
                let b_top = r
                    .side
                    .as_ref()
                    .map(|s| s.doc.buf.line_of(s.doc.view.top).0)
                    .unwrap_or(0);
                let spans = crate::app::extras::diff_spans(
                    &r.data.lock().unwrap().hunks,
                    0..u64::MAX,
                    false,
                )
                .len();
                if c.mark == 0 {
                    let Some((off, true)) = doc(app).buf.line_start(1600) else {
                        return Step::Wait;
                    };
                    doc(app).view.top = off;
                    doc(app).view.scroll_to_caret = false;
                    c.mark = 1;
                    return Step::Wait;
                }
                if b_top != 1601 && !waited {
                    return Step::Wait;
                }
                // The other file's right-click menu only copies; a command would go to A.
                if c.mark == 1 {
                    let rect = r.side.as_ref().and_then(|s| s.doc.view.text_rect);
                    let Some(rect) = rect else {
                        return Step::Fail("B has not been shown".into());
                    };
                    c.right_click(rect.left_top() + egui::vec2(20.0, 20.0));
                    c.mark = 2;
                    return Step::Wait;
                }
                let menu = menu_labels(app);
                app.side_by_side = false;
                app.diff = None;
                if menu != ["Copy", "Select all"] {
                    return Step::Fail(format!("B's right-click menu: {menu:?}"));
                }
                check(
                    b_top == 1601 && spans == 2,
                    format!("B top line {b_top}, {spans} spans in B"),
                )
            }),
        );
        s(
            "compare two tables by key: changed, removed and added rows open as a table",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("cmp-a.csv"));
                    return Step::Wait;
                }
                // A table's dialect is known once it has been shown.
                let id = |app: &BigTextApp, name: &str| {
                    app.docs
                        .iter()
                        .find(|d| {
                            d.title == name && d.is_ready() && d.table_state.dialect.is_some()
                        })
                        .map(|d| d.id)
                };
                if c.mark == 0 {
                    if id(app, "cmp-a.csv").is_none() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail("cmp-a.csv did not open as a table".into())
                        } else {
                            Step::Wait
                        };
                    }
                    app.open_path(c.file("cmp-b.csv"));
                    c.mark = 1;
                    return Step::Wait;
                }
                if c.mark == 1 {
                    let (Some(a), Some(b)) = (id(app, "cmp-a.csv"), id(app, "cmp-b.csv")) else {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail("cmp-b.csv did not open as a table".into())
                        } else {
                            Step::Wait
                        };
                    };
                    app.start_table_compare(crate::app::table_compare::CompareTablesDialog {
                        a,
                        key_a: 0,
                        b,
                        key_b: 0,
                        all: false,
                    });
                    c.mark = 2;
                    return Step::Wait;
                }
                let Some(i) = app
                    .docs
                    .iter()
                    .position(|d| d.title == "cmp-a.csv vs cmp-b.csv" && d.is_ready())
                else {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail("no result table".into())
                    } else {
                        Step::Wait
                    };
                };
                app.active = i;
                let want = "status,id,changed,name,qty\nchanged,1,qty,apple,5 → 6\nremoved,2,,banana,7\nadded,4,,date,1\n";
                let (got, table) = (text(app), doc(app).table);
                check(got == want && table, format!("table {table}: {got:?}"))
            }),
        );
        s(
            "lines only in one log, timestamps ignored, whatever the order",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("only-a.log"));
                    app.open_path(c.file("only-b.log"));
                    return Step::Wait;
                }
                let id = |app: &BigTextApp, name: &str| {
                    app.docs
                        .iter()
                        .find(|d| d.title == name && d.is_ready())
                        .map(|d| d.id)
                };
                if c.mark == 0 {
                    let (Some(a), Some(b)) = (id(app, "only-a.log"), id(app, "only-b.log")) else {
                        return Step::Wait;
                    };
                    app.start_only_in(
                        a,
                        b,
                        crate::app::extras::DiffSwitches {
                            timestamps: true,
                            ..Default::default()
                        },
                    );
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some(r) = &app.only_in else {
                    return Step::Fail("no results".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let (counts, lines) = (g.counts, g.lines.clone());
                drop(g);
                let text = app
                    .docs
                    .iter()
                    .find(|d| d.id == r.doc)
                    .and_then(|d| lines.first().and_then(|&o| d.buf.read(o..o + 35)))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                app.only_in = None;
                let ok = counts
                    == Some(bigtext::setdiff::Counts {
                        only: 1,
                        common: 50,
                    })
                    && lines.len() == 1
                    && text.starts_with("2024-05-01 10:01:00 ERROR disk full");
                check(
                    ok,
                    format!("{counts:?}, {} lines, first {text:?}", lines.len()),
                )
            }),
        );
        s(
            "save the comparison as a .diff and apply it to a copy: it becomes B",
            Box::new(|app, c| {
                if c.first() {
                    let _ = std::fs::remove_file(c.file("a-b.diff"));
                    app.open_path(c.file("diff-a.txt"));
                    app.start_diff(c.file("diff-b.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(10);
                match c.mark {
                    0 => {
                        if !app
                            .diff
                            .as_ref()
                            .is_some_and(|r| r.data.lock().unwrap().done)
                        {
                            return if waited {
                                Step::Fail("the comparison did not finish".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.export_diff(c.file("a-b.diff"));
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !c.file("a-b.diff").exists() || !app.tasks.is_empty() {
                            return if waited {
                                Step::Fail("no .diff written".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.diff = None;
                        app.open_path(c.file("patch-me.txt"));
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        app.apply_patch_file(c.file("a-b.diff"));
                        c.mark = 3;
                        Step::Wait
                    }
                    3 => {
                        if !doc(app).is_modified() {
                            return if waited {
                                Step::Fail("the patch was not applied".into())
                            } else {
                                Step::Wait
                            };
                        }
                        let want =
                            std::fs::read_to_string(c.file("diff-b.txt")).unwrap_or_default();
                        let got = text(app);
                        if got != want {
                            return Step::Fail(format!(
                                "patched text differs from B ({} vs {} bytes)",
                                got.len(),
                                want.len()
                            ));
                        }
                        c.key(Key::Z, CTRL);
                        c.mark = 4;
                        Step::Wait
                    }
                    _ => {
                        if doc(app).is_modified() {
                            return if waited {
                                Step::Fail("undo did not restore the file".into())
                            } else {
                                Step::Wait
                            };
                        }
                        check(
                            text(app)
                                == std::fs::read_to_string(c.file("diff-a.txt"))
                                    .unwrap_or_default(),
                            "after undo",
                        )
                    }
                }
            }),
        );
        s(
            "a .gz name saves compressed: the .diff.gz opens as an unpacked copy",
            Box::new(|app, c| {
                if c.first() {
                    let _ = std::fs::remove_file(c.file("a-b.diff.gz"));
                    app.open_path(c.file("diff-a.txt"));
                    app.start_diff(c.file("diff-b.txt"));
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(10);
                match c.mark {
                    0 => {
                        if !app
                            .diff
                            .as_ref()
                            .is_some_and(|r| r.data.lock().unwrap().done)
                        {
                            return if waited {
                                Step::Fail("the comparison did not finish".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.export_diff(c.file("a-b.diff.gz"));
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if !c.file("a-b.diff.gz").exists() || !app.tasks.is_empty() {
                            return if waited {
                                Step::Fail("no .diff.gz written".into())
                            } else {
                                Step::Wait
                            };
                        }
                        app.diff = None;
                        app.open_path(c.file("a-b.diff.gz"));
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        if !wait_ready(app) {
                            return if waited {
                                Step::Fail("the .gz did not open".into())
                            } else {
                                Step::Wait
                            };
                        }
                        let from = doc(app).unpacked_from.clone();
                        let t = text(app);
                        let packed = std::fs::metadata(c.file("a-b.diff.gz"))
                            .map(|m| m.len())
                            .unwrap_or(0);
                        let ok = from.as_deref().is_some_and(|p| p.ends_with("a-b.diff.gz"))
                            && t.contains("+row one hundred\n")
                            && t.contains("\n+extra line\n")
                            && (packed as usize) < t.len();
                        check(
                            ok,
                            format!("from {from:?}, {} bytes from {packed}", t.len()),
                        )
                    }
                }
            }),
        );
        s(
            "compare with the saved file shows unsaved edits; after a save, with the .bak",
            Box::new({
                let mut backup_was = false;
                move |app, c| {
                    use crate::app::extras::DiffOther;
                    if c.first() {
                        app.open_path(c.file("cmp-saved.txt"));
                        return Step::Wait;
                    }
                    let result = |app: &BigTextApp| {
                        let r = app.diff.as_ref()?;
                        let g = r.data.lock().unwrap();
                        g.done.then(|| {
                            (
                                r.other.clone(),
                                g.hunks
                                    .iter()
                                    .map(|h| (h.a_line, h.a_count, h.b_line, h.b_count))
                                    .collect::<Vec<_>>(),
                            )
                        })
                    };
                    let waited = c.waited() > Duration::from_secs(10);
                    match c.mark {
                        0 => {
                            if !wait_ready(app) {
                                return Step::Wait;
                            }
                            c.key(Key::Home, CTRL);
                            c.typed("NEW ");
                            c.mark = 1;
                            Step::Wait
                        }
                        1 => {
                            if !doc(app).is_modified() {
                                return if waited {
                                    Step::Fail("typing did not modify the file".into())
                                } else {
                                    Step::Wait
                                };
                            }
                            app.start_diff_with(DiffOther::Saved);
                            c.mark = 2;
                            Step::Wait
                        }
                        2 => match result(app) {
                            None => Step::Wait,
                            Some((DiffOther::Saved, h)) if h == vec![(0, 1, 0, 1)] => {
                                c.mark = 3;
                                backup_was = app.settings.backup_on_save;
                                app.settings.backup_on_save = true;
                                c.key(Key::S, CTRL);
                                Step::Wait
                            }
                            Some(other) => Step::Fail(format!("saved compare: {other:?}")),
                        },
                        3 => {
                            let d = doc(app);
                            if d.save_job.is_some() || d.is_modified() {
                                return if waited {
                                    Step::Fail("save did not finish".into())
                                } else {
                                    Step::Wait
                                };
                            }
                            app.settings.backup_on_save = backup_was;
                            if app.diff.is_some() {
                                return Step::Fail(
                                    "the comparison with the saved file was kept through the save"
                                        .into(),
                                );
                            }
                            let bak = bigtext::save::backup_path_for(&c.file("cmp-saved.txt"));
                            if !bak.exists() {
                                return Step::Fail("no .bak after saving".into());
                            }
                            app.start_diff_with(DiffOther::Backup(bak));
                            c.mark = 4;
                            Step::Wait
                        }
                        _ => match result(app) {
                            None => Step::Wait,
                            Some((other, h)) => {
                                app.diff = None;
                                check(
                                    matches!(other, DiffOther::Backup(_))
                                        && h == vec![(0, 1, 0, 1)],
                                    format!("backup compare: {other:?} {h:?}"),
                                )
                            }
                        },
                    }
                }
            }),
        );
        s(
            "compare ignoring timestamps and a mask: logs that differ only there are the same",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("times-a.log"));
                    return Step::Wait;
                }
                let hunks = |app: &BigTextApp| {
                    let r = app.diff.as_ref()?;
                    let g = r.data.lock().unwrap();
                    g.done.then(|| g.hunks.len())
                };
                match c.mark {
                    0 => {
                        if !wait_ready(app) {
                            return Step::Wait;
                        }
                        app.diff_switches = Default::default();
                        app.start_diff(c.file("times-b.log"));
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => match hunks(app) {
                        None => Step::Wait,
                        Some(0) => Step::Fail("plain compare found no differences".into()),
                        Some(_) => {
                            app.diff_switches.timestamps = true;
                            app.diff_switches.mask = "req=r[0-9]+".into();
                            app.start_diff(c.file("times-b.log"));
                            c.mark = 2;
                            Step::Wait
                        }
                    },
                    _ => match hunks(app) {
                        None => Step::Wait,
                        Some(n) => {
                            let summary = app
                                .diff
                                .as_ref()
                                .and_then(|r| r.switches.summary())
                                .unwrap_or_default();
                            app.diff = None;
                            app.diff_switches = Default::default();
                            check(
                                n == 0 && summary.contains("req=r"),
                                format!("{n} hunks, summary {summary:?}"),
                            )
                        }
                    },
                }
            }),
        );
        s(
            "CSV opens as a table (semicolon detected)",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("table.csv"));
                    return Step::Wait;
                }
                if !wait_ready(app) || doc(app).table_state.header_cells.is_empty() {
                    return Step::Wait;
                }
                let d = doc(app);
                let delim = d.table_state.dialect.map(|x| x.delim);
                let cols = d.table_state.header_cells.len();
                check(
                    d.table && delim == Some(b';') && cols == 4,
                    format!("table {} delimiter {delim:?} columns {cols}", d.table),
                )
            }),
        );
        s(
            "CSV: click and Ctrl+click select columns",
            Box::new(|app, c| {
                if c.first() {
                    let cells = &doc(app).table_state.header_cells;
                    let at = |col: usize| {
                        cells
                            .iter()
                            .find(|(c, _)| *c == col)
                            .map(|(_, r)| r.center())
                    };
                    let (Some(a), Some(b)) = (at(1), at(3)) else {
                        return Step::Fail("header cells missing".into());
                    };
                    c.click(a, NONE);
                    c.click(b, CTRL);
                    return Step::Wait;
                }
                let sel: Vec<usize> = doc(app).table_state.selected.iter().copied().collect();
                check(sel == vec![1, 3], format!("selected {sel:?}"))
            }),
        );
        s(
            "CSV: Delete asks, removes the columns and their values; Ctrl+Z restores",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::Delete, NONE);
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !app.test_has_confirm() {
                        return Step::Fail("no confirmation".into());
                    }
                    // Screenshot of the selection and the question once the dialog has faded in.
                    if c.waited() < Duration::from_millis(600) {
                        return Step::Wait;
                    }
                    c.pending_shot = c.shot.clone().map(|d| d.join("selftest-csv-delete.png"));
                    c.mark = 3;
                    return Step::Wait;
                }
                if c.mark == 3 {
                    let shot = c.shot.clone().map(|d| d.join("selftest-csv-delete.png"));
                    if shot.is_some_and(|p| !p.exists()) && c.waited() < Duration::from_secs(3) {
                        return Step::Wait;
                    }
                    app.test_accept_confirm();
                    c.mark = 1;
                    return Step::Wait;
                }
                if c.mark == 1 {
                    if doc(app).save_job.is_some() {
                        return Step::Wait;
                    }
                    let t = text(app);
                    if t != CSV_WITHOUT_NAME_CITY || !doc(app).table_state.selected.is_empty() {
                        return Step::Fail(format!("after delete {t:?}"));
                    }
                    c.mark = 2;
                    c.key(Key::Z, CTRL);
                    return Step::Wait;
                }
                check(
                    text(app) == CSV && !doc(app).is_modified(),
                    format!("after undo {:?}", text(app)),
                )
            }),
        );
        s(
            "CSV: sort by a column, move a column, rename a header; each undoes",
            Box::new(|app, c| {
                use crate::view::table_view::TableAction;
                const SORTED: &str = "id;name;age;city\r\n3;Cy;25;Bukhara\r\n2;\"Bob; Jr\";41;Samarkand\r\n1;Ann;30;Tashkent\r\n";
                const MOVED: &str = "id;age;name;city\r\n1;30;Ann;Tashkent\r\n2;41;\"Bob; Jr\";Samarkand\r\n3;25;Cy;Bukhara\r\n";
                const RENAMED: &str = "\"No; 1\";name;age;city\r\n1;Ann;30;Tashkent\r\n2;\"Bob; Jr\";41;Samarkand\r\n3;Cy;25;Bukhara\r\n";
                // Each stage: start an action, wait for its result, undo, wait for the original.
                let stage = c.mark / 2;
                if doc(app).save_job.is_some() {
                    return Step::Wait;
                }
                let t = text(app);
                if c.mark % 2 == 0 {
                    if t != CSV {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail(format!("stage {stage}: not back to the original: {t:?}"))
                        } else {
                            Step::Wait
                        };
                    }
                    match stage {
                        0 => app.on_table_action(TableAction::Sort {
                            col: 3,
                            desc: false,
                        }),
                        1 => app.on_table_action(TableAction::Move {
                            col: 2,
                            right: false,
                        }),
                        2 => {
                            app.on_table_action(TableAction::Rename {
                                col: 0,
                                name: "id".into(),
                            });
                            app.test_rename("No; 1");
                        }
                        _ => return Step::Next,
                    }
                    c.mark += 1;
                    return Step::Wait;
                }
                let want = [SORTED, MOVED, RENAMED][stage as usize];
                if t != want {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("stage {stage}: {t:?}"))
                    } else {
                        Step::Wait
                    };
                }
                c.mark += 1;
                c.key(Key::Z, CTRL);
                Step::Wait
            }),
        );
        s(
            "CSV: column statistics",
            Box::new(|app, c| {
                if c.first() {
                    app.on_table_action(crate::view::table_view::TableAction::Stats { col: 2 });
                    return Step::Wait;
                }
                let Some((_, s)) = app.csv.stats.clone() else {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail("no statistics".into())
                    } else {
                        Step::Wait
                    };
                };
                app.csv.stats = None;
                check(
                    s.name == "age"
                        && s.rows == 3
                        && s.numeric == 3
                        && s.sum == 96.0
                        && s.max == Some(41.0),
                    format!("{s:?}"),
                )
            }),
        );
        s(
            "CSV: the arrow keys, Home, End and Ctrl+End move from cell to cell",
            Box::new(|app, c| {
                let t = text(app);
                let at = |s: &str| t.find(s).map(|i| i as u64);
                // Where the caret should be after each group of keys: the start of a field.
                let want = [
                    at("41"),
                    at("Ann"),
                    at("Tashkent"),
                    at("\n1;").map(|i| i + 1),
                    at("\n3;").map(|i| i + 1),
                    at("Bukhara"),
                    at("\n3;").map(|i| i + 1),
                ];
                if c.first() {
                    let Some(r) = doc(app)
                        .table_state
                        .header_cells
                        .iter()
                        .find(|(col, _)| *col == 1)
                        .map(|(_, r)| *r)
                    else {
                        return Step::Fail("header cells missing".into());
                    };
                    // The first data row's second cell, then right and down.
                    c.click(Pos2::new(r.center().x, r.bottom() + r.height() / 2.0), NONE);
                    c.key(Key::ArrowRight, NONE);
                    c.key(Key::ArrowDown, NONE);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                let i = c.mark as usize;
                if Some(caret) != want[i] {
                    return Step::Fail(format!("group {i}: caret {caret}, wanted {:?}", want[i]));
                }
                // The table follows the caret sideways: to a column past a wide one, and back.
                let scroll_x = doc(app).table_state.scroll_x;
                if (i == 5 && scroll_x <= 0.0) || (i == 6 && scroll_x != 0.0) {
                    return Step::Fail(format!("group {i}: scrolled to {scroll_x}"));
                }
                match i {
                    // Up stops at the first data row: the header is not a cell to move to.
                    0 => {
                        c.key(Key::ArrowLeft, NONE);
                        c.key(Key::ArrowUp, NONE);
                        c.key(Key::ArrowUp, NONE);
                    }
                    1 => c.key(Key::End, NONE),
                    2 => c.key(Key::Home, NONE),
                    // Down stops at the last row, not on the empty line after it.
                    3 => {
                        c.key(Key::End, CTRL);
                        c.key(Key::ArrowDown, NONE);
                    }
                    4 => {
                        let st = &mut doc(app).table_state;
                        st.widths[2] = 5000.0;
                        st.fixed[2] = true;
                        for _ in 0..3 {
                            c.key(Key::ArrowRight, NONE);
                        }
                    }
                    5 => c.key(Key::Home, NONE),
                    _ => {
                        let st = &mut doc(app).table_state;
                        st.widths[2] = 0.0;
                        st.fixed[2] = false;
                        return Step::Next;
                    }
                }
                c.mark += 1;
                Step::Wait
            }),
        );
        s(
            "CSV: Find next in the table view scrolls sideways to the cell it found",
            Box::new(|app, c| {
                if c.first() {
                    // A wide third column puts the fourth (city) out of sight.
                    let d = doc(app);
                    d.table_state.widths[2] = 5000.0;
                    d.table_state.fixed[2] = true;
                    d.table_state.scroll_x = 0.0;
                    d.set_caret(0, false);
                    c.mark = 1;
                    c.push(vec![], NONE);
                    return Step::Wait;
                }
                if c.mark == 1 {
                    if doc(app).table_state.scroll_x != 0.0 {
                        return Step::Fail("not at the left edge before Find next".into());
                    }
                    c.mark = 2;
                    app.search.query.pattern = "Bukhara".into();
                    c.key(Key::F3, NONE);
                    c.push(vec![], NONE);
                    return Step::Wait;
                }
                let t = text(app);
                let d = doc(app);
                let (sel, scroll_x) = (d.selection(), d.table_state.scroll_x);
                d.table_state.widths[2] = 0.0;
                d.table_state.fixed[2] = false;
                app.search.query.pattern = "foo".into();
                let at = t.find("Bukhara").map(|i| i as u64);
                check(
                    at.is_some_and(|i| sel == (i, i + 7)) && scroll_x > 0.0,
                    format!("selection {sel:?} (Bukhara at {at:?}), scrolled to {scroll_x}"),
                )
            }),
        );
        s(
            "CSV: Esc in the table drops the selected columns, then closes the find bar",
            Box::new(|app, c| {
                if c.first() {
                    app.search.open = true;
                    doc(app).table_state.selected.insert(1);
                    c.key(Key::Escape, NONE);
                    c.push(vec![], NONE);
                    return Step::Wait;
                }
                let (open, selected) = (app.search.open, doc(app).table_state.selected.len());
                let editing = doc(app).table_state.editing.is_some();
                match c.mark {
                    0 => {
                        if !open || selected != 0 {
                            app.search.open = true;
                            return Step::Fail(format!(
                                "first Esc: find bar open {open}, {selected} columns selected"
                            ));
                        }
                        c.key(Key::Escape, NONE);
                    }
                    1 => {
                        if open {
                            app.search.open = true;
                            return Step::Fail(
                                "the second Esc in the table left the find bar open".into(),
                            );
                        }
                        // The Esc that cancels a cell edit leaves the find bar open.
                        app.search.open = true;
                        let Some(ann) = text(app).find("Ann") else {
                            return Step::Fail("no Ann".into());
                        };
                        doc(app).set_caret(ann as u64, false);
                        c.key(Key::Enter, NONE);
                    }
                    2 => {
                        if !editing {
                            return Step::Fail("Enter did not open the cell".into());
                        }
                        c.key(Key::Escape, NONE);
                    }
                    _ => {
                        let state = format!("editing {editing}, find bar open {open}");
                        app.search.open = true;
                        return check(!editing && open, format!("Esc in the cell editor: {state}"));
                    }
                }
                c.mark += 1;
                c.push(vec![], NONE);
                Step::Wait
            }),
        );
        s(
            "CSV: Enter edits a cell in place, typing replaces it, Escape cancels, Tab saves; each undoes",
            Box::new(|app, c| {
                const EDITED: &str = "id;name;age;city\r\n1;Annie;30;Tashkent\r\n2;\"Bob; Jr\";41;Samarkand\r\n3;Cy;25;Bukhara\r\n";
                const QUOTED: &str = "id;name;age;city\r\n1;Annie;30;Tashkent\r\n2;\"Q;R\";41;Samarkand\r\n3;Cy;25;Bukhara\r\n";
                if c.first() {
                    // "Ann" (a click there now would be a double click with the last step's,
                    // which opens the text view): Enter opens it with the cursor at the end;
                    // Enter saves and goes down.
                    let Some(ann) = text(app).find("Ann") else {
                        return Step::Fail("no Ann".into());
                    };
                    doc(app).set_caret(ann as u64, false);
                    c.key(Key::Enter, NONE);
                    c.typed("ie");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                let t = text(app);
                let d = doc(app);
                let editing = d.table_state.editing.as_ref().map(|e| e.text.clone());
                let caret = d.view.caret;
                let at = |s: &str| t.find(s).map(|i| i as u64);
                let state = format!("text {t:?}, editing {editing:?}, caret {caret}");
                match c.mark {
                    0 => {
                        if t != EDITED || editing.is_some() || Some(caret) != at("\"Bob") {
                            return Step::Fail(format!("after Enter: {state}"));
                        }
                        // Typing over "Bob; Jr" opens it with what was typed.
                        c.typed("Z");
                    }
                    1 => {
                        if editing.as_deref() != Some("Z") {
                            return Step::Fail(format!("typing over: {state}"));
                        }
                        c.pending_shot = c.shot.clone().map(|d| d.join("selftest-cell-edit.png"));
                        c.mark = 10;
                        return Step::Wait;
                    }
                    10 => {
                        let shot = c.shot.clone().map(|d| d.join("selftest-cell-edit.png"));
                        if shot.is_some_and(|p| !p.exists()) && c.waited() < Duration::from_secs(5)
                        {
                            return Step::Wait;
                        }
                        c.key(Key::Escape, NONE);
                        c.mark = 2;
                        return Step::Wait;
                    }
                    2 => {
                        if t != EDITED || editing.is_some() {
                            return Step::Fail(format!("after Escape: {state}"));
                        }
                        // A quoted field stays quoted; Tab saves and goes right.
                        c.typed("Q;R");
                        c.key(Key::Tab, NONE);
                    }
                    3 => {
                        if t != QUOTED || editing.is_some() || Some(caret) != at("41") {
                            return Step::Fail(format!("after Tab: {state}"));
                        }
                        c.key(Key::Z, CTRL);
                        c.key(Key::Z, CTRL);
                    }
                    _ => return check(t == CSV, format!("after two undos: {state}")),
                }
                c.mark += 1;
                Step::Wait
            }),
        );
        s(
            "CSV: a double click on a cell edits it in place",
            Box::new(|app, c| {
                if c.first() {
                    c.mark_time = Instant::now();
                    return Step::Wait;
                }
                let d = doc(app);
                let editing = d.table_state.editing.as_ref().map(|e| e.text.clone());
                let (table, version) = (d.table, d.version);
                match c.mark {
                    // Away from earlier clicks, so the first click here is a single one.
                    0 if c.mark_time.elapsed() < Duration::from_millis(500) => Step::Wait,
                    0 => {
                        let Some(r) = d
                            .table_state
                            .header_cells
                            .iter()
                            .find(|(col, _)| *col == 1)
                            .map(|(_, r)| *r)
                        else {
                            return Step::Fail("header cells missing".into());
                        };
                        // "Ann", the first data row's second cell.
                        let p = Pos2::new(r.center().x, r.bottom() + r.height() / 2.0);
                        c.click(p, NONE);
                        c.click(p, NONE);
                        c.push(vec![], NONE);
                        c.mark = 1;
                        c.mark_time = Instant::now();
                        Step::Wait
                    }
                    1 if editing.is_none() && c.mark_time.elapsed() < Duration::from_secs(3) => {
                        Step::Wait
                    }
                    1 => {
                        if !table || editing.as_deref() != Some("Ann") {
                            return Step::Fail(format!(
                                "table view {table}, editing {editing:?}"
                            ));
                        }
                        c.key(Key::Escape, NONE);
                        c.push(vec![], NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => check(
                        editing.is_none() && table && text(app) == CSV,
                        format!("after Escape: editing {editing:?}, table view {table}, version {version}"),
                    ),
                }
            }),
        );
        s(
            "CSV: a record whose quoted fields hold line breaks is one row",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("multiline.csv"));
                    return Step::Wait;
                }
                let ready = wait_ready(app);
                let d = doc(app);
                let indexed = d
                    .records
                    .as_ref()
                    .is_some_and(|r| r.data.lock().unwrap().done);
                if !indexed || !d.table || d.table_state.shown.len() < 4 || !ready {
                    if c.waited() > Duration::from_secs(5) {
                        let idx = d.records.as_ref().map(|r| {
                            let i = r.data.lock().unwrap();
                            (r.version == d.version, i.done, i.multiline, i.scanned)
                        });
                        return Step::Fail(format!(
                            "index {idx:?}, table {}, dialect {:?}, shown {:?}",
                            d.table, d.table_state.dialect, d.table_state.shown
                        ));
                    }
                    return Step::Wait;
                }
                let shown = &doc(app).table_state.shown;
                let rows: Vec<(&str, &str)> = shown[shown.len() - 4..]
                    .iter()
                    .map(|(a, b)| (a.as_str(), b.as_str()))
                    .collect();
                let want = [
                    ("2", "first second line"),
                    ("4", "plain"),
                    ("5", "a,\"b\" c d"),
                    ("8", "last"),
                ];
                // The index finishes between frames, so the rows drawn last may still be the
                // lines before it: they are checked again on the next frames.
                if rows != want {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("rows {shown:?}"))
                    } else {
                        Step::Wait
                    };
                }
                let shot = c.shot.clone().map(|d| d.join("selftest-csv-multiline.png"));
                if c.mark == 0 {
                    c.pending_shot = shot;
                    c.mark = 1;
                    return Step::Wait;
                }
                if shot.is_some_and(|p| !p.exists()) && c.waited() < Duration::from_secs(3) {
                    return Step::Wait;
                }
                Step::Next
            }),
        );
        s(
            "right click in the table: a cell's value, a filter by it",
            parts(vec![
                Box::new(|app, c| {
                    c.copied.clear();
                    let p = table_pos(app, 2, Some(1));
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let want = [
                        "Filter by this text",
                        "Filter out this text",
                        "Undo",
                        "Redo",
                        "Copy",
                    ];
                    let menu = menu_labels(app);
                    ensure(menu == want, format!("the menu is {menu:?}"))?;
                    menu_click(app, c, "Copy")
                }),
                Box::new(|app, c| {
                    let want = ["a,\"b\"\nc\nd"];
                    ensure(c.copied == want, format!("copied {:?}", c.copied))?;
                    app.search.filter_column = Some(0);
                    let p = table_pos(app, 1, Some(1));
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Filter by this text")),
                Box::new(|app, c| {
                    let q = app.search.query.pattern.clone();
                    let column = doc(app).filter.as_ref().map(|f| f.spec.column.is_some());
                    ensure(
                        q == "plain" && column == Some(false),
                        format!("filter by {q:?}, one column: {column:?}"),
                    )?;
                    doc(app).filter = None;
                    app.search.open = false;
                    app.search.query = Default::default();
                    c.push(vec![], NONE);
                    Ok(())
                }),
            ]),
        );
        s(
            "right click again and again in the table: cells and a row number",
            parts(vec![
                Box::new(|app, c| {
                    let p = table_pos(app, 3, Some(2));
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(menu_enabled(app, "Copy"), "no menu on the first cell")?;
                    let p = table_pos(app, 1, Some(1));
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(
                        menu_enabled(app, "Copy"),
                        "the second right click closed it",
                    )?;
                    c.copied.clear();
                    menu_click(app, c, "Copy")
                }),
                Box::new(|app, c| {
                    ensure(c.copied == ["plain"], format!("copied {:?}", c.copied))?;
                    let p = table_pos(app, 1, Some(1));
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let p = table_pos(app, 0, None);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(menu_enabled(app, "Copy lines"), "no menu on the row number")?;
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
            ]),
        );
        s(
            "right click on a row number of the table: the whole record",
            parts(vec![
                Box::new(|app, c| {
                    c.copied.clear();
                    let p = table_pos(app, 0, None);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(!menu_labels(app).contains(&"Paste"), "Paste in the table")?;
                    menu_click(app, c, "Copy lines")
                }),
                Box::new(|app, c| {
                    let want = ["1,\"first\nsecond line\",5\n"];
                    ensure(c.copied == want, format!("copied {:?}", c.copied))?;
                    let p = table_pos(app, 0, None);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Duplicate line")),
                Box::new(|app, c| {
                    let t = text(app);
                    let row = "1,\"first\nsecond line\",5\n";
                    let want = format!("id,note,qty\n{row}{row}2,plain,6\n");
                    ensure(t.starts_with(&want), format!("duplicated: {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
            ]),
        );
        s("the records after the undo", records_step());
        s(
            "right click on a row number while a cell is edited: the edit is saved first",
            parts(vec![
                Box::new(|app, c| {
                    let p = table_pos(app, 1, Some(1));
                    c.click(p, NONE);
                    c.key(Key::Enter, NONE);
                    Ok(())
                }),
                Box::new(|_, c| {
                    c.typed(" longer");
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(doc(app).table_state.editing.is_some(), "no cell editor")?;
                    let p = table_pos(app, 3, None);
                    c.right_click(p);
                    Ok(())
                }),
                // The press saved the cell, which moved the rows (they are lines until the
                // records are read again): that click opens no menu on them.
                Box::new(|app, _| {
                    ensure(
                        doc(app).table_state.editing.is_none(),
                        "the cell was not saved",
                    )?;
                    let menu = menu_labels(app);
                    ensure(
                        menu.is_empty(),
                        format!("a menu on the moved rows: {menu:?}"),
                    )
                }),
            ]),
        );
        s("the records after the save", records_step());
        s(
            "right click on a row number after the save: Delete lines",
            parts(vec![
                Box::new(|app, c| {
                    let p = table_pos(app, 3, None);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Delete lines")),
                Box::new(|app, c| {
                    let t = text(app);
                    let want = MULTILINE_CSV
                        .replace("plain", "plain longer")
                        .replace("4,last,8\n", "");
                    ensure(t == want, format!("left {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
            ]),
        );
        s("the records after the undo of both", records_step());
        s(
            "right click on a row number of the table: Delete lines, undo, Esc",
            parts(vec![
                Box::new(|app, c| {
                    ensure(text(app) == MULTILINE_CSV, "undo failed")?;
                    let p = table_pos(app, 2, None);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| menu_click(app, c, "Delete lines")),
                Box::new(|app, c| {
                    let t = text(app);
                    ensure(t.ends_with("2,plain,6\n4,last,8\n"), format!("left {t:?}"))?;
                    c.key(Key::Z, CTRL);
                    Ok(())
                }),
                Box::new(|app, c| {
                    ensure(text(app) == MULTILINE_CSV, "undo failed")?;
                    app.search.open = true;
                    c.push(vec![], NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let p = table_pos(app, 1, Some(1));
                    c.right_click(p);
                    Ok(())
                }),
            ]),
        );
        s(
            "screenshot: a table cell's right-click menu",
            shot_step("selftest-cell-menu.png"),
        );
        s(
            "Esc closes the table's menu only",
            parts(vec![
                Box::new(|app, c| {
                    ensure(!app.context_entries.is_empty(), "no menu")?;
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
                Box::new(|app, _| {
                    let open = app.search.open;
                    app.search.open = false;
                    ensure(app.context_entries.is_empty(), "the menu is still open")?;
                    ensure(open, "Esc closed the find bar too")
                }),
            ]),
        );
        s(
            "right click on a cell too long to show whole: Copy does not copy a part of it",
            Box::new(|app, c| {
                if c.first() {
                    c.copied.clear();
                    app.open_path(c.file("long-cell.csv"));
                    return Step::Wait;
                }
                if !wait_ready(app) || doc(app).table_state.header_cells.len() < 2 {
                    return Step::Wait;
                }
                c.mark += 1;
                match c.mark {
                    1 => {
                        let p = table_pos(app, 0, Some(1));
                        c.right_click(p);
                        Step::Wait
                    }
                    2 if menu_enabled(app, "Filter by this text") => {
                        Step::Fail("a filter by a part of the value".into())
                    }
                    2 => match menu_click(app, c, "Copy") {
                        Ok(()) => Step::Wait,
                        Err(e) => Step::Fail(e),
                    },
                    3 => {
                        if !c.copied.is_empty() {
                            return Step::Fail(format!("copied {} bytes", c.copied[0].len()));
                        }
                        // The cell before it is there whole.
                        let p = table_pos(app, 0, Some(0));
                        c.right_click(p);
                        Step::Wait
                    }
                    4 => match menu_click(app, c, "Copy") {
                        Ok(()) => Step::Wait,
                        Err(e) => Step::Fail(e),
                    },
                    _ => {
                        let id = doc(app).id;
                        app.test_close(id);
                        check(c.copied == ["1"], format!("copied {:?}", c.copied))
                    }
                }
            }),
        );
        s(
            "share safely: the preview hides the e-mail, the token and the password",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("secrets.log"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    c.key(Key::A, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                if c.mark == 1 {
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    app.run(&ctx, crate::app::commands::Cmd::ShareSafely);
                    c.mark = 2;
                    return Step::Wait;
                }
                let shot = c.shot.clone().map(|d| d.join("selftest-share.png"));
                if c.mark == 2 {
                    let p = app.share.preview().to_string();
                    if p.is_empty() {
                        return Step::Wait;
                    }
                    let hidden = !p.contains("ann@example.com")
                        && !p.contains("abc123")
                        && !p.contains("hunter2");
                    if !(hidden && p.contains("<email-") && p.contains("\"password\":")) {
                        return Step::Fail(format!("preview {p:?}"));
                    }
                    // When the preview was ready, in tenths of a second: the shot waits for the
                    // window to fade in.
                    c.mark = 100 + c.waited().as_millis() as u64 / 100;
                    return Step::Wait;
                }
                if c.mark >= 100 {
                    if (c.waited().as_millis() as u64 / 100) < c.mark - 100 + 6 {
                        return Step::Wait;
                    }
                    c.pending_shot = shot;
                    c.mark = 3;
                    return Step::Wait;
                }
                if shot.is_some_and(|p| !p.exists()) && c.waited() < Duration::from_secs(10) {
                    return Step::Wait;
                }
                app.share.open = false;
                Step::Next
            }),
        );
        s(
            "command line: FILE:LINE with --find searches from that line",
            Box::new(|app, c| {
                if c.first() {
                    let (path, line) = crate::cli::split_line(
                        &format!("{}:2", c.file("cli.log").display()),
                        |p| p.exists(),
                    );
                    let find = bigtext::search::Query {
                        pattern: "10:0".into(),
                        case_sensitive: true,
                        ..Default::default()
                    };
                    app.apply_start(crate::app::StartOptions {
                        files: vec![(path, line)],
                        find: Some(find),
                        ..Default::default()
                    });
                    return Step::Wait;
                }
                let d = doc(app);
                let sel = d.selection();
                if !d.is_ready() || sel != (19, 23) {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("title {} selection {sel:?}", d.title))
                    } else {
                        Step::Wait
                    };
                }
                app.search.open = false;
                Step::Next
            }),
        );
        s("open time.log", open_step("time.log"));
        s(
            "go to time (Ctrl+Shift+T) and the Δt of a selection",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::T, CTRL_SHIFT);
                    c.push(vec![], NONE);
                    c.typed("10:00:30");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                if caret != 58 {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("caret {caret}"))
                    } else {
                        Step::Wait
                    };
                }
                doc(app).select(0, 80);
                let dt = doc(app).selection_time_delta();
                doc(app).select(0, 0);
                check(dt == Some(60_000), format!("Δt {dt:?}"))
            }),
        );
        s(
            "time gaps: largest first, click one to go there; Δ to the previous time",
            Box::new(|app, c| {
                if c.first() {
                    app.gaps.min_secs = 30.0;
                    app.open_gaps();
                    return Step::Wait;
                }
                let Some(r) = doc(app).gaps.as_ref() else {
                    return Step::Fail("no gaps".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let got: Vec<i64> = g.gaps.gaps.iter().map(|x| x.ms()).collect();
                let after_b = g.gaps.gaps.first().map(|x| x.after);
                drop(g);
                if got != [55_000, 3_540_000] || !app.gaps.open {
                    return Step::Fail(format!("gaps {got:?}"));
                }
                // The caret on "b" (after the trace line): 55 s since "a".
                doc(app).set_caret(after_b.unwrap_or(0), false);
                let delta = app.caret_time_delta();
                app.gaps.open = false;
                check(delta == Some(55_000), format!("Δ {delta:?}"))
            }),
        );
        s(
            "save in another encoding (UTF-16 LE with BOM)",
            Box::new(|app, c| {
                let target = c.file("time-utf16.log");
                if c.first() {
                    let id = doc(app).id;
                    let spec = crate::app::ops::WriteSpec::Transcode {
                        enc: bigtext::encoding::Encoding::Utf16Le,
                        bom: true,
                        eol: None,
                    };
                    app.start_write(id, target, spec, false);
                    return Step::Wait;
                }
                let d = doc(app);
                if d.save_job.is_some()
                    || !d.is_ready()
                    || !d
                        .path
                        .as_ref()
                        .is_some_and(|p| p.ends_with("time-utf16.log"))
                {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("state {:?} path {:?}", d.state, d.path))
                    } else {
                        Step::Wait
                    };
                }
                let enc = d.buf.codec.enc;
                let bytes = std::fs::read(&target).unwrap_or_default();
                let t = text(app);
                check(
                    enc == bigtext::encoding::Encoding::Utf16Le
                        && bytes.starts_with(&[0xFF, 0xFE, b'2', 0])
                        && t.starts_with("\u{feff}2024-05-01 10:00:00 start\n"),
                    format!(
                        "encoding {enc:?}, first bytes {:?}, text {:?}",
                        &bytes[..bytes.len().min(6)],
                        &t[..t.len().min(30)]
                    ),
                )
            }),
        );
        s("open levels.log", open_step("levels.log"));
        s(
            "log level bar: ERROR lines in the filter, F8 / Shift+F8",
            Box::new(|app, c| {
                use bigtext::loglevel::{Level, Levels};
                let line = |n: usize| {
                    LEVELS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    if !app.level_bar_visible() {
                        return Step::Fail("the level bar is not shown for a .log file".into());
                    }
                    app.filter_levels(Levels::only(Level::Error));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let Some(r) = doc(app).filter.as_ref() else {
                        return Step::Fail("no filter".into());
                    };
                    let g = r.data.lock().unwrap();
                    if !g.done {
                        return Step::Wait;
                    }
                    if g.lines != vec![line(3), line(5)]
                        || r.levels != Some(Levels::only(Level::Error))
                    {
                        return Step::Fail(format!("filter lines {:?}", g.lines));
                    }
                    drop(g);
                    c.mark = 1;
                    doc(app).set_caret(0, false);
                    c.key(Key::F8, NONE);
                    return Step::Wait;
                }
                // F8 from the top: ERROR, then [error], then around to ERROR; Shift+F8 back to [error].
                let want = [
                    (1, line(3) + 20, line(3) + 25),
                    (2, line(5) + 20, line(5) + 27),
                    (3, line(3) + 20, line(3) + 25),
                    (4, line(5) + 20, line(5) + 27),
                ];
                let (_, s0, e0) = want[(c.mark - 1) as usize];
                let sel = doc(app).selection();
                if sel != (s0, e0) || doc(app).find_job.is_some() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!(
                            "step {} selection {sel:?}, want {:?}",
                            c.mark,
                            (s0, e0)
                        ))
                    } else {
                        Step::Wait
                    };
                }
                if c.mark == 4 {
                    c.mark = 0;
                    app.filter_levels(Levels::default());
                    return check(
                        doc(app).filter.is_none(),
                        "an empty level set keeps the filter",
                    );
                }
                c.mark += 1;
                c.key(Key::F8, if c.mark == 4 { SHIFT } else { NONE });
                Step::Wait
            }),
        );
        s(
            "filter with ±1 context line: hits and dimmed lines around them",
            Box::new(|app, c| {
                use bigtext::loglevel::{Level, Levels};
                let line = |n: usize| {
                    LEVELS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    app.settings.filter_context = 1;
                    app.filter_levels(Levels::only(Level::Error));
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return Step::Fail("no filter".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let kinds: Vec<bool> = (0..g.lines.len()).map(|i| g.is_context(i)).collect();
                let ok = g.lines == vec![line(2), line(3), line(4), line(5)]
                    && kinds == [true, false, true, false]
                    && g.hits == 2
                    && r.spec.before == 1;
                let got = format!("lines {:?} context {kinds:?} hits {}", g.lines, g.hits);
                drop(g);
                app.settings.filter_context = 0;
                app.filter_levels(Levels::default());
                check(ok, got)
            }),
        );
        s(
            "back and forward: Alt+Left returns from an F8 jump, Alt+Right goes again",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).set_caret(0, false);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                let line = doc(app).buf.line_of(caret).0;
                let (want, next_key) = match c.mark {
                    0 => (None, Some((Key::F8, NONE))),
                    1 => (Some(line == 3), Some((Key::ArrowLeft, ALT))),
                    2 => (Some(caret == 0), Some((Key::ArrowRight, ALT))),
                    _ => (Some(line == 3), None),
                };
                match want {
                    Some(false) => {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("stage {}: caret {caret} line {line}", c.mark))
                        } else {
                            Step::Wait
                        }
                    }
                    Some(true) if next_key.is_none() => {
                        c.mark = 0;
                        return Step::Next;
                    }
                    _ => {}
                }
                let (k, m) = next_key.expect("a key");
                c.key(k, m);
                c.mark += 1;
                Step::Wait
            }),
        );
        s(
            "time range: the level bar only between 10:00:02 and 10:00:04",
            Box::new(|app, c| {
                use bigtext::loglevel::{Level, Levels};
                let line = |n: usize| {
                    LEVELS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    app.apply_range("10:00:02".into(), "10:00:04".into());
                    app.filter_levels(Levels::only(Level::Error));
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("no filter".into())
                    } else {
                        Step::Wait
                    };
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let ok = g.lines == vec![line(3)] && r.spec.range == Some((line(2), line(5)));
                let got = format!("lines {:?} range {:?}", g.lines, r.spec.range);
                drop(g);
                app.apply_range(String::new(), String::new());
                app.filter_levels(Levels::default());
                check(ok && app.range.active.is_none(), got)
            }),
        );
        s(
            "a log without an extension is recognised by its timestamps",
            open_step("journal"),
        );
        s("open ai.log", open_step("ai.log"));
        s(
            "AI: “find all errors” runs the level filter and answers with line links (fake model)",
            {
                let mut server: Option<bigtext::ai::fake::FakeServer> = None;
                Box::new(move |app, c| {
                    use crate::app::ai_panel::Entry;
                    use bigtext::ai::fake::{FakeReply, FakeServer};
                    if c.first() {
                        let s = match FakeServer::start(vec![
                            FakeReply::openai_tool("levels", r#"{"levels":["error"]}"#),
                            FakeReply::openai_text("2 error lines: L4 (db timeout) and L6."),
                        ]) {
                            Ok(s) => s,
                            Err(e) => return Step::Fail(e.to_string()),
                        };
                        fake_ai(app, &s.url);
                        server = Some(s);
                        app.ai_ask("find all errors".into());
                        return Step::Wait;
                    }
                    if let Some(e) = app.ai.entries.iter().find_map(|e| match e {
                        Entry::Error(e) => Some(e.clone()),
                        _ => None,
                    }) {
                        return Step::Fail(e);
                    }
                    let answer = app.ai.entries.iter().find_map(|e| match e {
                        Entry::Answer(a) => Some(a.clone()),
                        _ => None,
                    });
                    let lines = doc(app)
                        .filter
                        .as_ref()
                        .map(|f| f.data.lock().unwrap())
                        .filter(|g| g.done)
                        .map(|g| g.lines.len());
                    if answer.is_none() || app.ai.busy() || lines.is_none() {
                        return if c.waited() > Duration::from_secs(10) {
                            Step::Fail(format!(
                                "{} entries, filter {lines:?}",
                                app.ai.entries.len()
                            ))
                        } else {
                            Step::Wait
                        };
                    }
                    let reqs = server.as_ref().map(|s| s.requests()).unwrap_or_default();
                    let result = reqs
                        .get(1)
                        .and_then(|r| {
                            r.json()["messages"]
                                .as_array()?
                                .iter()
                                .find(|m| m["role"] == "tool")?["content"]
                                .as_str()
                                .map(str::to_string)
                        })
                        .unwrap_or_default();
                    let shot = c.shot.clone().map(|d| d.join("selftest-ai-panel.png"));
                    if c.mark == 0 {
                        if lines != Some(2) || reqs.len() != 2 || !result.contains("\"error\":2") {
                            return Step::Fail(format!(
                                "filter lines {lines:?}, {} requests, tool result {result}",
                                reqs.len()
                            ));
                        }
                        c.pending_shot = shot;
                        c.mark = 1;
                        return Step::Wait;
                    }
                    if shot.is_some_and(|p| !p.exists()) && c.waited() < Duration::from_secs(3) {
                        return Step::Wait;
                    }
                    // Bookmark these lines: L4 and L6 become bookmarks.
                    let starts: Vec<u64> = [3usize, 5]
                        .iter()
                        .map(|&n| {
                            LEVELS_LOG
                                .split_inclusive('\n')
                                .take(n)
                                .map(str::len)
                                .sum::<usize>() as u64
                        })
                        .collect();
                    app.ai_bookmark(vec![4, 6]);
                    let marks = doc(app).bookmarks.clone();
                    doc(app).bookmarks.clear();
                    check(
                        answer.as_deref() == Some("2 error lines: L4 (db timeout) and L6.")
                            && marks == starts,
                        format!("answer {answer:?}, bookmarks {marks:?}, want {starts:?}"),
                    )
                })
            },
        );
        s(
            "AI: the search bar's AI button writes a pattern, BigText checks it, Find All uses it (fake model)",
            {
                let mut server: Option<bigtext::ai::fake::FakeServer> = None;
                Box::new(move |app, c| {
                    use bigtext::ai::fake::{FakeReply, FakeServer};
                    if c.first() {
                        let s = match FakeServer::start(vec![
                            // Does not compile: goes back to the model with the error.
                            FakeReply::openai_text(r#"{"pattern": "(ERROR|\\[error\\]", "regex": true, "ignore_case": false, "whole_word": false, "explanation": "x"}"#),
                            FakeReply::openai_text(r#"{"pattern": "ERROR|\\[error\\]", "regex": true, "ignore_case": false, "whole_word": false, "explanation": "Error lines in both styles."}"#),
                        ]) {
                            Ok(s) => s,
                            Err(e) => return Step::Fail(e.to_string()),
                        };
                        fake_ai(app, &s.url);
                        app.ai.open = false;
                        server = Some(s);
                        doc(app).set_caret(0, false);
                        app.open_ai_regex();
                        app.ai_regex.text = "error lines".into();
                        app.ai_regex_start();
                        return Step::Wait;
                    }
                    if c.mark == 0 {
                        match &app.ai_regex.result {
                            None if c.waited() < Duration::from_secs(10) => return Step::Wait,
                            None => return Step::Fail("no pattern".into()),
                            Some(Err(e)) => return Step::Fail(e.clone()),
                            Some(Ok(idea)) => {
                                if idea.pattern.text != r"ERROR|\[error\]" || idea.first != (2, 6) {
                                    return Step::Fail(format!("{idea:?}"));
                                }
                            }
                        }
                        let fixed = server
                            .as_ref()
                            .and_then(|s| s.requests().get(1).map(|r| r.body.contains("does not compile")))
                            .unwrap_or(false);
                        if !fixed {
                            return Step::Fail("the compile error did not go back to the model".into());
                        }
                        app.ai_regex_use(true);
                        c.mark = 1;
                        return Step::Wait;
                    }
                    let found = doc(app)
                        .results
                        .as_ref()
                        .map(|r| r.data.lock().unwrap())
                        .filter(|g| g.done)
                        .map(|g| g.matches.len());
                    match found {
                        None if c.waited() < Duration::from_secs(5) => Step::Wait,
                        _ => {
                            let ok = found == Some(2) && app.search.query.regex && !app.ai_regex.open;
                            app.search.open = false;
                            app.search.show_results = false;
                            check(ok, format!("Find All {found:?}, query {:?}", app.search.query))
                        }
                    }
                })
            },
        );
        s(
            "AI: Explain the selection and the report from bookmarks read only what the user chose (fake model)",
            {
                let mut server: Option<bigtext::ai::fake::FakeServer> = None;
                Box::new(move |app, c| {
                    use crate::app::ai_panel::Entry;
                    use bigtext::ai::fake::{FakeReply, FakeServer};
                    let answers = |app: &BigTextApp| {
                        app.ai
                            .entries
                            .iter()
                            .filter(|e| matches!(e, Entry::Answer(_)))
                            .count()
                    };
                    let line4: u64 = LEVELS_LOG
                        .split_inclusive('\n')
                        .take(3)
                        .map(str::len)
                        .sum::<usize>() as u64;
                    if c.first() {
                        let s = match FakeServer::start(vec![
                            FakeReply::openai_tool("selection", "{}"),
                            FakeReply::openai_text("L4: a database call timed out."),
                            FakeReply::openai_tool("bookmarks", "{}"),
                            FakeReply::openai_text("# Incident\n\nThe database timed out (L4)."),
                        ]) {
                            Ok(s) => s,
                            Err(e) => return Step::Fail(e.to_string()),
                        };
                        fake_ai(app, &s.url);
                        server = Some(s);
                        let d = doc(app);
                        d.view.anchor = line4;
                        d.view.caret = line4 + 36;
                        app.ai_explain();
                        return Step::Wait;
                    }
                    if let Some(e) = app.ai.entries.iter().find_map(|e| match e {
                        Entry::Error(e) => Some(e.clone()),
                        _ => None,
                    }) {
                        return Step::Fail(e);
                    }
                    let want = c.mark as usize + 1;
                    if answers(app) < want || app.ai.busy() {
                        return if c.waited() > Duration::from_secs(10) {
                            Step::Fail(format!("{} answers, want {want}", answers(app)))
                        } else {
                            Step::Wait
                        };
                    }
                    let reqs = server.as_ref().map(|s| s.requests()).unwrap_or_default();
                    let tool_result = |i: usize| {
                        reqs.get(i)
                            .and_then(|r| {
                                r.json()["messages"]
                                    .as_array()?
                                    .iter()
                                    .rev()
                                    .find(|m| m["role"] == "tool")?["content"]
                                    .as_str()
                                    .map(str::to_string)
                            })
                            .unwrap_or_default()
                    };
                    if c.mark == 0 {
                        let r = tool_result(1);
                        if !r.contains("ERROR db timeout") || r.contains("INFO start") {
                            return Step::Fail(format!("the selection step gave {r}"));
                        }
                        doc(app).set_caret(0, false);
                        doc(app).bookmarks = vec![line4];
                        app.ai_report();
                        c.mark = 1;
                        return Step::Wait;
                    }
                    let r = tool_result(3);
                    doc(app).bookmarks.clear();
                    app.ai.clear();
                    app.ai.open = false;
                    check(
                        r.contains("\"bookmark\":4") && r.contains("ERROR db timeout"),
                        format!("the bookmarks step gave {r}"),
                    )
                })
            },
        );
        s(
            "AI: a change waits for Apply, then Replace All makes it and Undo takes it back",
            {
                let mut server: Option<bigtext::ai::fake::FakeServer> = None;
                Box::new(move |app, c| {
                    use crate::app::ai_panel::{Entry, State};
                    use bigtext::ai::fake::{FakeReply, FakeServer};
                    if c.first() {
                        let s = match FakeServer::start(vec![
                            FakeReply::openai_tool(
                                "replace_all",
                                r#"{"pattern":"db timeout","replacement":"database timeout"}"#,
                            ),
                            FakeReply::openai_text("Changed 1 match."),
                        ]) {
                            Ok(s) => s,
                            Err(e) => return Step::Fail(e.to_string()),
                        };
                        fake_ai(app, &s.url);
                        server = Some(s);
                        app.ai_ask("rename db timeout to database timeout".into());
                        return Step::Wait;
                    }
                    let review = app.ai.cards.iter().position(|k| k.state == State::Review);
                    match c.mark {
                        0 => {
                            let Some(i) = review else {
                                if let Some(k) = app.ai.cards.first() {
                                    if let State::Failed(e) = &k.state {
                                        return Step::Fail(e.clone());
                                    }
                                }
                                return if c.waited() > Duration::from_secs(10) {
                                    Step::Fail(format!(
                                        "no change to review; {} cards",
                                        app.ai.cards.len()
                                    ))
                                } else {
                                    Step::Wait
                                };
                            };
                            let preview = app.ai.cards[i]
                                .output
                                .as_ref()
                                .and_then(|o| o.preview.first().cloned());
                            if text(app) != LEVELS_LOG
                                || !preview
                                    .as_ref()
                                    .is_some_and(|p| p.0 == 4 && p.2 == "database timeout")
                            {
                                return Step::Fail(format!(
                                    "changed before Apply, or preview {preview:?}"
                                ));
                            }
                            app.ai_apply(i);
                            c.mark = 1;
                            Step::Wait
                        }
                        1 => {
                            let answered =
                                app.ai.entries.iter().any(|e| matches!(e, Entry::Answer(_)));
                            let t = text(app);
                            if !t.contains("ERROR database timeout") || !answered || app.ai.busy() {
                                return if c.waited() > Duration::from_secs(10) {
                                    Step::Fail(format!("answered {answered}, text {t:?}"))
                                } else {
                                    Step::Wait
                                };
                            }
                            let applied = server
                                .as_ref()
                                .and_then(|s| {
                                    s.requests().get(1).map(|r| r.body.contains("applied"))
                                })
                                .unwrap_or(false);
                            if !applied {
                                return Step::Fail(
                                    "the model was not told the change was applied".into(),
                                );
                            }
                            doc(app).undo();
                            c.mark = 2;
                            Step::Wait
                        }
                        _ => {
                            let ok = text(app) == LEVELS_LOG;
                            app.ai.clear();
                            app.ai.cfg = crate::app::ai_settings::AiConfig::default();
                            app.ai.open = false;
                            app.filter_levels(bigtext::loglevel::Levels::default());
                            check(ok, format!("after Undo: {:?}", text(app)))
                        }
                    }
                })
            },
        );
        s(
            "AI forms: the settings window and the Ask panel open",
            Box::new(|app, c| {
                use bigtext::ai::keys::{KeyStore, Kind};
                fake_ai(app, "http://127.0.0.1:9/v1");
                // A file of this test's, not the keychain of the computer running it.
                app.ai.store = KeyStore {
                    kind: Kind::File(c.file("ai-keys.dat")),
                    passphrase: None,
                };
                app.ai.settings.open = true;
                Step::Next
            }),
        );
        s(
            "screenshot: AI settings",
            shot_step("selftest-ai-settings.png"),
        );
        s(
            "AI forms: the find bar's AI window opens",
            Box::new(|app, _c| {
                app.ai.settings.open = false;
                app.open_ai_regex();
                app.ai_regex.text = "IPv4 addresses".into();
                Step::Next
            }),
        );
        s("screenshot: AI pattern", shot_step("selftest-ai-regex.png"));
        s(
            "AI forms: closed",
            Box::new(|app, _c| {
                app.ai_regex.open = false;
                app.ai.open = false;
                app.ai.clear();
                app.ai.cfg = crate::app::ai_settings::AiConfig::default();
                app.ai.store = bigtext::ai::keys::KeyStore::for_this_copy();
                check(!app.ai.settings.open, "the settings window stayed open")
            }),
        );
        s("open requests.log", open_step("requests.log"));
        s(
            "follow an id: chips for the caret line, Ctrl+Shift+I filters to its entries",
            Box::new(|app, c| {
                let line = |n: usize| {
                    REQUESTS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    doc(app).set_caret(line(1) + 5, false);
                    let ids = app.caret_ids();
                    if ids.len() != 1 || ids[0].value != "r-2" || ids[0].key != "request_id" {
                        return Step::Fail(format!("ids {ids:?}"));
                    }
                    c.key(Key::I, CTRL_SHIFT);
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("no filter".into())
                    } else {
                        Step::Wait
                    };
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let ok = g.lines == vec![line(1), line(3), line(4), line(5), line(6)]
                    && g.hits == 3
                    && g.summary.errors == 1
                    && r.follow.as_deref() == Some("r-2");
                let span = g.summary.describe();
                let got = format!("lines {:?} hits {} summary {span}", g.lines, g.hits);
                drop(g);
                check(
                    ok && span.contains("10:00:01") && span.contains("10:00:05"),
                    got,
                )
            }),
        );
        s(
            "narrow a filter: + “failed”, remove it, then without “done”",
            Box::new(|app, c| {
                let line = |n: usize| {
                    REQUESTS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                let wants = [
                    vec![line(3), line(4), line(5)],
                    vec![line(1), line(3), line(4), line(5), line(6)],
                    vec![line(1), line(3), line(4), line(5)],
                ];
                if c.first() {
                    app.narrow_filter("failed", false);
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return Step::Fail("no filter".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let (lines, terms) = (g.lines.clone(), r.terms.len());
                drop(g);
                let k = c.mark as usize;
                if lines != wants[k] || terms != [1, 0, 1][k] {
                    return Step::Fail(format!("stage {k}: lines {lines:?} terms {terms}"));
                }
                c.mark += 1;
                match k {
                    0 => app.remove_filter_term(0),
                    1 => app.narrow_filter("done", true),
                    _ => {
                        c.mark = 0;
                        return Step::Next;
                    }
                }
                Step::Wait
            }),
        );
        s(
            "message patterns: templates by count; a template filters its lines",
            Box::new(|app, c| {
                let line = |n: usize| {
                    REQUESTS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    app.patterns.only_filter = false;
                    app.open_patterns();
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let Some(r) = doc(app).patterns.as_ref() else {
                        return Step::Fail("no patterns".into());
                    };
                    let g = r.data.lock().unwrap();
                    if !g.done {
                        return Step::Wait;
                    }
                    let Some(p) = g.p.clone() else {
                        return Step::Fail("no result".into());
                    };
                    drop(g);
                    let top = &p.templates[0];
                    if p.lines != 7
                        || p.templates.len() != 6
                        || top.text != "INFO request_id=r-<n> done"
                        || top.count != 2
                    {
                        return Step::Fail(format!(
                            "{} lines, templates {:?}",
                            p.lines,
                            p.templates
                                .iter()
                                .map(|t| (&t.text, t.count))
                                .collect::<Vec<_>>()
                        ));
                    }
                    c.mark = 1;
                    app.filter_by_template(&top.text, false);
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return Step::Fail("no filter".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let lines = g.lines.clone();
                drop(g);
                c.mark = 0;
                app.patterns.open = false;
                check(lines == vec![line(2), line(6)], format!("lines {lines:?}"))
            }),
        );
        s(
            "Find All → Top values of a capture group, as a table",
            Box::new(|app, c| {
                if c.first() {
                    app.search.query = bigtext::search::Query {
                        pattern: "request_id=(?P<rid>r-[0-9])".into(),
                        regex: true,
                        case_sensitive: true,
                        whole_word: false,
                        dot_all: false,
                    };
                    app.find_all();
                    return Step::Wait;
                }
                match c.mark {
                    0 => {
                        let done = doc(app).results.as_ref().is_some_and(|r| !r.is_running());
                        if !done {
                            return Step::Wait;
                        }
                        app.open_values(ValuesTo::Top);
                        if app.values.is_none() {
                            return Step::Fail("no group dialog for a pattern with a group".into());
                        }
                        app.values = None;
                        app.run_values(ValuesTo::Top, 1);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let d = doc(app);
                        if !d.title.starts_with("Values of") || !d.is_ready() {
                            return if c.waited() > Duration::from_secs(5) {
                                Step::Fail(format!("active tab {:?}", d.title))
                            } else {
                                Step::Wait
                            };
                        }
                        let t = text(app);
                        if t != "value,matches,percent\nr-2,3,60.00\nr-1,2,40.00\n" {
                            return Step::Fail(format!("text {t:?}"));
                        }
                        c.copied = vec![doc(app)
                            .path
                            .clone()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()];
                        c.key(Key::W, CTRL);
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        if PathBuf::from(&c.copied[0]).exists() {
                            return if c.waited() > Duration::from_secs(5) {
                                Step::Fail("the temporary table was not removed".into())
                            } else {
                                Step::Wait
                            };
                        }
                        c.copied.clear();
                        c.mark = 0;
                        Step::Next
                    }
                }
            }),
        );
        s(
            "Find All → Matching lines ▾ → Open in a new tab (clicked), Matches ▾ → new tab and Copy, of a group",
            Box::new(|app, c| {
                const LINES: &str = "2024-05-01 10:00:00 INFO request_id=r-1 GET /a
2024-05-01 10:00:01 INFO request_id=r-2 GET /b
2024-05-01 10:00:02 INFO request_id=r-1 done
2024-05-01 10:00:03 ERROR request_id=r-2 failed
2024-05-01 10:00:05 INFO request_id=r-2 done
";
                const MATCHES: &str = "r-1
r-2
r-1
r-2
r-2
";
                let late = |c: &Ctx, what: String| {
                    if c.waited() > Duration::from_secs(15) {
                        Step::Fail(what)
                    } else {
                        Step::Wait
                    }
                };
                // A temporary tab of lines or matches: its text, editable, then closed.
                let check_tab = |app: &mut BigTextApp, c: &mut Ctx, title: &str, want: &str| {
                    let d = doc(app);
                    if !d.title.starts_with(title) || !wait_ready(app) {
                        return Some(late(c, format!("active tab {:?}", doc(app).title)));
                    }
                    let t = text(app);
                    let d = doc(app);
                    if t != want || !d.temporary || d.read_only {
                        return Some(Step::Fail(format!(
                            "text {t:?}, temporary {}, read-only {}",
                            d.temporary, d.read_only
                        )));
                    }
                    c.copied = vec![d.path.clone().unwrap_or_default().to_string_lossy().into_owned()];
                    c.key(Key::W, CTRL);
                    None
                };
                let gone = |c: &Ctx| !PathBuf::from(&c.copied[0]).exists();
                match c.mark {
                    0 => {
                        // The results of the step before, of request_id=(?P<rid>r-[0-9]).
                        let done = doc(app).results.as_ref().is_some_and(|r| !r.is_running());
                        let Some(b) = app.search.send_buttons[0].filter(|_| done) else {
                            return late(c, "no Matching lines ▾ button".into());
                        };
                        c.click(b.center(), NONE);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let Some(&(_, r)) =
                            app.search.send_items.iter().find(|(t, _)| *t == SendTo::NewTab)
                        else {
                            return late(c, "the Matching lines ▾ menu did not open".into());
                        };
                        c.click(r.center(), NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        if let Some(s) = check_tab(app, c, "Lines with", LINES) {
                            return s;
                        }
                        c.mark = 3;
                        Step::Wait
                    }
                    3 => {
                        if !gone(c) {
                            return late(c, "the temporary lines were not removed".into());
                        }
                        app.run_values(ValuesTo::Lines(SendTo::NewTab), 1);
                        c.mark = 4;
                        Step::Wait
                    }
                    4 => {
                        if let Some(s) = check_tab(app, c, "Matches of", MATCHES) {
                            return s;
                        }
                        c.mark = 5;
                        Step::Wait
                    }
                    5 => {
                        if !gone(c) {
                            return late(c, "the temporary matches were not removed".into());
                        }
                        app.open_values(ValuesTo::Lines(SendTo::Clipboard));
                        if app.values.is_none() {
                            return Step::Fail("no group dialog for a pattern with a group".into());
                        }
                        app.values = None;
                        c.copied.clear();
                        app.run_values(ValuesTo::Lines(SendTo::Clipboard), 1);
                        c.mark = 6;
                        Step::Wait
                    }
                    _ => {
                        let got = c.copied.last().cloned().unwrap_or_default();
                        if got != MATCHES {
                            return late(c, format!("copied {got:?}"));
                        }
                        c.copied.clear();
                        c.mark = 0;
                        Step::Next
                    }
                }
            }),
        );
        s(
            "F4 / Shift+F4 step through Find All; Ctrl+1, Ctrl+9, Ctrl+PageUp pick tabs",
            Box::new(|app, c| {
                if c.first() {
                    c.copied = vec![app.active.to_string()];
                    doc(app).set_caret(0, false);
                    c.key(Key::F4, NONE);
                    return Step::Wait;
                }
                let home: usize = c.copied[0].parse().unwrap_or(0);
                let last = app.docs.len() - 1;
                let matches = app.docs[home]
                    .results
                    .as_ref()
                    .map(|r| r.data.lock().unwrap().matches.clone())
                    .unwrap_or_default();
                let sel = app.docs[home].selection();
                let ok = match c.mark {
                    0 => matches.len() > 1 && sel == matches[0],
                    1 => sel == matches[1],
                    2 => sel == matches[0],
                    3 => app.active == 0,
                    4 => app.active == last,
                    _ => app.active == last - 1,
                };
                if !ok {
                    return Step::Fail(format!(
                        "stage {}: selection {sel:?}, matches {matches:?}, active {} of {}",
                        c.mark,
                        app.active,
                        last + 1
                    ));
                }
                let next = match c.mark {
                    0 => Some((Key::F4, NONE)),
                    1 => Some((Key::F4, SHIFT)),
                    2 => Some((Key::Num1, CTRL)),
                    3 => Some((Key::Num9, CTRL)),
                    4 => Some((Key::PageUp, CTRL)),
                    _ => None,
                };
                c.mark += 1;
                match next {
                    Some((k, m)) => {
                        c.key(k, m);
                        Step::Wait
                    }
                    None => {
                        app.active = home;
                        c.mark = 0;
                        c.copied.clear();
                        Step::Next
                    }
                }
            }),
        );
        s(
            "journal: log highlighting and level bar",
            Box::new(|app, _c| {
                let d = doc(app);
                check(
                    d.effective_lang() == crate::view::highlight::Lang::Log
                        && app.level_bar_visible(),
                    format!("lang {:?}", doc(app).effective_lang()),
                )
            }),
        );
        s("open merge-a.log", open_step("merge-a.log"));
        s("open merge-b.log", open_step("merge-b.log"));
        s(
            "merge logs by time: a new read-only document with coloured file labels",
            Box::new(|app, c| {
                if c.first() {
                    app.open_merge();
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let ids: Vec<u64> = app
                        .docs
                        .iter()
                        .filter(|d| d.title.starts_with("merge-"))
                        .map(|d| d.id)
                        .collect();
                    if ids.len() != 2 || !app.merge.open {
                        return Step::Fail(format!(
                            "{} merge files open, window open {}",
                            ids.len(),
                            app.merge.open
                        ));
                    }
                    app.test_pick_for_merge(&ids);
                    app.start_merge();
                    c.mark = 1;
                    return Step::Wait;
                }
                let d = doc(app);
                if !d.title.starts_with("Merged:") || !d.is_ready() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("active tab {:?}", d.title))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                let (ro, temp, tags) = (
                    d.read_only,
                    d.temporary,
                    d.merged.as_ref().map(|t| t.labels.clone()),
                );
                let want = "merge-a.log │ 2024-05-01 10:00:00 a1\nmerge-b.log │ 2024-05-01 10:00:01 b1\nmerge-a.log │ 2024-05-01 10:00:02 a2\nmerge-a.log │   at x()\nmerge-b.log │ 2024-05-01 10:00:03 b2\n";
                let t = text(app);
                let hl = app.view_highlights(true);
                let d = doc(app);
                let label_colors = [
                    crate::app::marks::fill(0, true),
                    crate::app::marks::fill(1, true),
                ];
                let painted = hl(&d.buf, 0..d.buf.len())
                    .iter()
                    .filter(|h| label_colors.contains(&h.2))
                    .count();
                check(
                t == want && ro && temp && tags == Some(vec!["merge-a.log".into(), "merge-b.log".into()]) && painted == 5,
                format!("text {t:?} read-only {ro} temporary {temp} tags {tags:?} painted labels {painted}"),
            )
            }),
        );
        s(
            "closing the merged log deletes its temporary file",
            Box::new(|app, c| {
                if c.first() {
                    let temp = doc(app).path.clone().unwrap_or_default();
                    if !temp.exists() {
                        return Step::Fail(format!("{temp:?} missing"));
                    }
                    c.copied = vec![temp.to_string_lossy().into_owned()];
                    c.key(Key::W, CTRL);
                    return Step::Wait;
                }
                let temp = PathBuf::from(&c.copied[0]);
                if temp.exists() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("{temp:?} still exists"))
                    } else {
                        Step::Wait
                    };
                }
                c.copied.clear();
                Step::Next
            }),
        );
        s("back to levels.log", open_step("levels.log"));
        s(
            "time histogram: lines and errors per second; a click on a bar jumps there",
            Box::new(|app, c| {
                let line = |n: usize| {
                    LEVELS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    app.timeline.count = crate::app::timeline::Count::Errors;
                    app.open_timeline();
                    doc(app).set_caret(0, false);
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let Some(t) = doc(app).timeline.as_ref() else {
                        return Step::Fail("no histogram".into());
                    };
                    let g = t.data.lock().unwrap();
                    let Some(h) = g.hist.as_ref().filter(|_| g.done) else {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail("histogram not done".into())
                        } else {
                            Step::Wait
                        };
                    };
                    let got = (h.lines, h.hits, h.buckets.len(), h.untimed, h.dated);
                    if got != (6, 2, 6, 0, true) {
                        return Step::Fail(format!(
                            "lines, hits, buckets, untimed, dated = {got:?}"
                        ));
                    }
                    drop(g);
                    // Click once the bars have kept their place for a frame (the panel settles).
                    let bar = app.timeline.bars.get(3).map(|b| format!("{:?}", b.0));
                    if app.timeline.bars.len() != 6 || c.copied.last() != bar.as_ref() {
                        c.copied = bar.into_iter().collect();
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("{} bars drawn", app.timeline.bars.len()))
                        } else {
                            Step::Wait
                        };
                    }
                    c.copied.clear();
                    c.mark = 1;
                    let r = app.timeline.bars[3].0;
                    c.click(Pos2::new(r.center().x, r.bottom() - 2.0), NONE);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                if caret != line(3) {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("caret {caret}, want {}", line(3)))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                app.timeline.open = false;
                Step::Next
            }),
        );
        s(
            "find in files: the *.log files of a folder and its sub-folders",
            Box::new(|app, c| {
                if c.first() {
                    app.open_find_in_files();
                    app.files.dir = c.file("tree").to_string_lossy().into_owned();
                    app.files.names = "*.log".into();
                    app.files.recursive = true;
                    app.search.query = bigtext::search::Query {
                        pattern: "NEEDLE".into(),
                        case_sensitive: true,
                        ..Default::default()
                    };
                    app.start_find_in_files();
                    return Step::Wait;
                }
                let Some(r) = app.files.results.as_ref() else {
                    return Step::Fail("no results".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("still searching".into())
                    } else {
                        Step::Wait
                    };
                }
                let got: Vec<(String, u64, String)> = g
                    .hits
                    .iter()
                    .map(|(f, h)| {
                        (
                            g.files[*f]
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            h.line,
                            h.text.clone(),
                        )
                    })
                    .collect();
                let want = vec![
                    ("a.log".to_string(), 2, "two NEEDLE".to_string()),
                    ("b.log".to_string(), 1, "NEEDLE x".to_string()),
                ];
                check(
                    got == want && g.total == 2 && g.searched == 2 && !app.files.open,
                    format!("hits {got:?}, {} of {} files", g.searched, g.total),
                )
            }),
        );
        s(
            "a match from Find in files opens its file with the match selected",
            Box::new(|app, c| {
                if c.first() {
                    app.open_files_hit(1);
                    return Step::Wait;
                }
                let d = doc(app);
                if d.title != "b.log" || !d.is_ready() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("active tab {:?}", d.title))
                    } else {
                        Step::Wait
                    };
                }
                let sel = d.selection();
                if let Some(r) = app.files.results.take() {
                    r.cancel.cancel();
                }
                check(sel == (0, 6), format!("selection {sel:?}"))
            }),
        );
        s(
            "folder side bar: a click expands a sub-folder, another opens its file",
            Box::new(|app, c| {
                let tree = c.file("tree");
                if c.first() {
                    app.open_folder(tree.clone());
                    return Step::Wait;
                }
                let rect = |app: &mut BigTextApp, p: &Path| {
                    app.folder
                        .drawn
                        .iter()
                        .find(|(q, _)| q == p)
                        .map(|(_, r)| *r)
                };
                let late = c.waited() > Duration::from_secs(5);
                match c.mark {
                    0 => {
                        let Some(r) = rect(app, &tree.join("sub")) else {
                            return if late {
                                Step::Fail(format!("rows {:?}", app.folder.drawn))
                            } else {
                                Step::Wait
                            };
                        };
                        c.click(r.center(), NONE);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let Some(r) = rect(app, &tree.join("sub").join("b.log")) else {
                            return if late {
                                Step::Fail("sub-folder not expanded".into())
                            } else {
                                Step::Wait
                            };
                        };
                        c.click(r.center(), NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        let d = doc(app);
                        if d.title != "b.log" || !d.is_ready() {
                            return if late {
                                Step::Fail(format!("active tab {:?}", d.title))
                            } else {
                                Step::Wait
                            };
                        }
                        // With --screenshot, a picture of the side bar first.
                        if let Some(p) = c.shot.clone().map(|d| d.join("selftest-folder.png")) {
                            if c.mark == 2 {
                                let _ = std::fs::remove_file(&p);
                                c.pending_shot = Some(p);
                                c.mark = 3;
                                return Step::Wait;
                            }
                            if !p.exists() {
                                return if late {
                                    Step::Fail("no screenshot".into())
                                } else {
                                    Step::Wait
                                };
                            }
                        }
                        // Folders first, then files by name; the open file's row is the selected one.
                        let order: Vec<String> = app
                            .folder
                            .drawn
                            .iter()
                            .map(|(p, _)| {
                                p.strip_prefix(&tree)
                                    .unwrap_or(p)
                                    .to_string_lossy()
                                    .replace('\\', "/")
                            })
                            .collect();
                        c.mark = 0;
                        check(
                            order == ["sub", "sub/b.log", "a.log", "c.txt"]
                                && app.folder.expanded.contains(&tree.join("sub")),
                            format!("rows {order:?}"),
                        )
                    }
                }
            }),
        );
        s(
            "a folder to open goes to the side bar, not into a tab; it is kept with the session",
            Box::new(|app, c| {
                let sub = c.file("tree").join("sub");
                if c.first() {
                    app.open_path(sub.clone());
                    return Step::Wait;
                }
                let root = app.folder.root.clone();
                if root.as_deref() != Some(sub.as_path()) {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("root {root:?}"))
                    } else {
                        Step::Wait
                    };
                }
                let tabs = app
                    .docs
                    .iter()
                    .filter(|d| d.path.as_deref() == Some(sub.as_path()))
                    .count();
                let st = app.test_state_round_trip();
                let ok = tabs == 0
                    && app.folder.visible
                    && st.folder.as_deref() == Some(sub.as_path())
                    && st.folder_open == Some(true);
                let got = format!(
                    "tabs {tabs}, visible {}, saved {:?} {:?}",
                    app.folder.visible, st.folder, st.folder_open
                );
                app.close_folder();
                check(ok && app.folder.root.is_none(), got)
            }),
        );
        s(
            "go to file (Ctrl+P): a few letters of a name in the folder open it, at :line",
            Box::new(|app, c| {
                let tree = c.file("tree");
                let late = c.waited() > Duration::from_secs(5);
                match c.mark {
                    0 => {
                        app.open_folder(tree.clone());
                        c.key(Key::P, CTRL);
                        c.mark = 1;
                        Step::Wait
                    }
                    // Once the folder is listed: "blog" finds sub/b.log.
                    1 if app.quick_open.is_some() && app.file_index.files.len() == 3 => {
                        c.typed("blog:1");
                        c.key(Key::Enter, NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 if app.quick_open.is_none()
                        && app.active_doc().is_some_and(|d| {
                            d.path.as_deref().is_some_and(|p| {
                                p.ends_with(Path::new("tree").join("sub").join("b.log"))
                            }) && d.is_ready()
                        }) =>
                    {
                        c.mark = 0;
                        let files = app.file_index.files.clone();
                        app.close_folder();
                        check(
                            files == ["a.log", "c.txt", "sub/b.log"],
                            format!("{files:?}"),
                        )
                    }
                    _ if late => {
                        let active = app.active_doc().map(|d| (d.path.clone(), d.is_ready()));
                        let q = app.quick_open.as_ref().map(|q| q.query.clone());
                        Step::Fail(format!(
                            "step {} files {:?} query {q:?} active {active:?}",
                            c.mark, app.file_index.files
                        ))
                    }
                    _ => Step::Wait,
                }
            }),
        );
        s("side bar: New file… creates and opens a file, Rename… renames it with its tab, Move to the Recycle Bin asks first", Box::new(|app, c| {
            use crate::app::file_ops::NameKind;
            let tree = c.file("tree");
            let late = c.waited() > Duration::from_secs(5);
            let tab_ends = |app: &mut BigTextApp, name: &str| app.active_doc().is_some_and(|d| d.is_ready() && d.path.as_deref().is_some_and(|p| p.ends_with(Path::new("tree").join(name))));
            match c.mark {
                0 => {
                    let _ = std::fs::remove_file(tree.join("new.txt"));
                    let _ = std::fs::remove_file(tree.join("renamed.txt"));
                    app.open_folder(tree.clone());
                    app.ask_name(NameKind::NewFile, tree.clone());
                    c.mark = 1;
                    Step::Wait
                }
                1 if c.waited() > Duration::from_millis(300) => {
                    c.typed("new.txt");
                    c.key(Key::Enter, NONE);
                    c.mark = 2;
                    Step::Wait
                }
                2 if app.file_ops.dialog.is_none() && tree.join("new.txt").is_file() && tab_ends(app, "new.txt") => {
                    // The name is selected without its extension: typing replaces "new".
                    app.ask_name(NameKind::Rename, tree.join("new.txt"));
                    c.mark = 3;
                    Step::Wait
                }
                3 if c.waited() > Duration::from_millis(300) => {
                    c.typed("renamed");
                    c.key(Key::Enter, NONE);
                    c.mark = 4;
                    Step::Wait
                }
                4 if app.file_ops.dialog.is_none() && tree.join("renamed.txt").is_file() && !tree.join("new.txt").exists() && tab_ends(app, "renamed.txt") => {
                    app.ask_trash(tree.join("renamed.txt"));
                    let asks = app.test_confirm_title();
                    app.test_cancel_confirm();
                    let tabs = app.docs.iter().filter(|d| d.path.as_deref().is_some_and(|p| p.ends_with("renamed.txt"))).count();
                    c.mark = 0;
                    if let Some(id) = app.active_doc().map(|d| d.id) {
                        app.close_tab(id, true);
                    }
                    let _ = std::fs::remove_file(tree.join("renamed.txt"));
                    app.close_folder();
                    check(asks.as_deref() == Some(crate::app::file_ops::trash_label()) && tabs == 1, format!("confirm {asks:?}, tabs {tabs}"))
                }
                _ if late => Step::Fail(format!("step {} dialog {:?}", c.mark, app.file_ops.dialog.as_ref().map(|d| (d.name.clone(), d.error.clone())))),
                _ => Step::Wait,
            }
        }));
        s(
            "open remote: a web address downloads as a task and opens read-only",
            Box::new(|app, c| {
                if c.first() {
                    // A local server answering one request.
                    let Ok(listener) = std::net::TcpListener::bind("127.0.0.1:0") else {
                        return Step::Skip("no local port".into());
                    };
                    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
                    std::thread::spawn(move || {
                        use std::io::{Read, Write};
                        if let Ok((mut s, _)) = listener.accept() {
                            let mut buf = [0u8; 2048];
                            let _ = s.read(&mut buf);
                            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 18\r\nConnection: close\r\n\r\nserved 1\nserved 2\n");
                        }
                    });
                    if let Err(e) = app.open_remote(
                        &format!("http://127.0.0.1:{port}/logs/served.log"),
                        crate::app::remote::How::Whole,
                    ) {
                        return Step::Fail(e);
                    }
                    return Step::Wait;
                }
                let ok = app.active_doc().is_some_and(|d| {
                    d.is_ready() && d.title == "served.log" && d.read_only && d.temporary
                });
                if ok && text(app) == "served 1\nserved 2\n" {
                    if let Some(id) = app.active_doc().map(|d| d.id) {
                        app.close_tab(id, true);
                    }
                    return Step::Next;
                }
                if c.waited() > Duration::from_secs(8) {
                    return Step::Fail(format!(
                        "doc {:?}",
                        app.active_doc().map(|d| (d.title.clone(), d.is_ready()))
                    ));
                }
                Step::Wait
            }),
        );
        s("remote in place: a 24 MB web file opens with its first megabyte read, and its end with a block more", Box::new({
            // The file is written and served on a thread (24 MB would hold up a frame).
            let mut served: Option<std::sync::mpsc::Receiver<Result<String, String>>> = None;
            move |app, c| {
            const TOTAL: u64 = 24 << 20;
            if c.first() {
                // Lines of 64 bytes: line n starts at n * 64.
                let path = c.file("remote-in-place.log");
                let (tx, rx) = std::sync::mpsc::channel();
                served = Some(rx);
                std::thread::spawn(move || {
                    let r = (|| -> Result<String, String> {
                        if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(TOTAL) {
                            let mut w = std::io::BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
                            for n in 0..TOTAL / 64 {
                                writeln!(w, "{:<63}", format!("line {n:07} of the remote file")).map_err(|e| e.to_string())?;
                            }
                            w.flush().map_err(|e| e.to_string())?;
                        }
                        bigtext::remote::serve_for_test(path, true).map_err(|e| e.to_string())
                    })();
                    let _ = tx.send(r);
                });
                return Step::Wait;
            }
            if let Some(rx) = &served {
                let url = match rx.try_recv() {
                    Ok(Ok(u)) => u,
                    Ok(Err(e)) => return Step::Fail(e),
                    Err(_) => return Step::Wait,
                };
                served = None;
                if let Err(e) = app.open_remote(&url, crate::app::remote::How::InPlace) {
                    return Step::Fail(e);
                }
                return Step::Wait;
            }
            let waited = c.waited();
            let Some(d) = app.active_doc() else { return Step::Wait };
            if !d.is_ready() || !d.buf.source.is_remote() {
                return if waited > Duration::from_secs(10) { Step::Fail(format!("doc {:?} ready {} remote {}", d.title, d.is_ready(), d.buf.source.is_remote())) } else { Step::Wait };
            }
            if c.mark == 0 {
                // Opened with its first megabyte read (the encoding, the length of its lines).
                let read = d.buf.source.bytes_read();
                if read > 1 << 20 || !d.read_only || d.title != "remote-in-place.log" || d.buf.index.is_done() || d.banner.is_none() || d.buf.len() != TOTAL {
                    return Step::Fail(format!("read {read}, read-only {}, title {:?}, indexed {}, len {}", d.read_only, d.title, d.buf.index.is_done(), d.buf.len()));
                }
                let len = d.buf.len();
                d.set_caret(len, false);
                c.mark = 1;
                return Step::Wait;
            }
            let len = d.buf.len();
            let Some(end) = d.buf.read(len - 64..len).map(|b| b.into_owned()) else {
                return if waited > Duration::from_secs(10) { Step::Fail("the end never came".into()) } else { Step::Wait };
            };
            let read = d.buf.source.bytes_read();
            let last = format!("{:<63}\n", format!("line {:07} of the remote file", TOTAL / 64 - 1));
            c.mark = 0;
            check(end == last.as_bytes() && read <= (1 << 20) + 2 * bigtext::file::REMOTE_BLOCK, format!("{read} bytes read of {TOTAL}; end {:?}", String::from_utf8_lossy(&end)))
            }
        }));
        s(
            "screenshot: a web file read in place",
            shot_step("selftest-remote.png"),
        );
        s("remote in place: Find next reads the web file as it goes and finds a line in its middle", Box::new(|app, c| {
            const LINE: u64 = 196_608;
            if c.first() {
                if !app.active_doc().is_some_and(|d| d.buf.source.is_remote()) {
                    return Step::Fail("no remote document".into());
                }
                app.search.query.pattern = format!("line {LINE:07} of");
                app.search.query.regex = false;
                doc(app).set_caret(0, false);
                app.find_next(true);
                return Step::Wait;
            }
            let (s, e) = doc(app).selection();
            if s == LINE * 64 && e == s + 15 {
                let read = doc(app).buf.source.bytes_read();
                let id = doc(app).id;
                app.test_close(id);
                return check(read >= LINE * 64, format!("found at {s}, {read} bytes read"));
            }
            if c.waited() > Duration::from_secs(20) {
                return Step::Fail(format!("selection {s}..{e}, status {:?}", app.search.status));
            }
            Step::Wait
        }));
        s("remote in place over SSH: opens with its first megabyte, and Find All runs on the server (needs BIGTEXT_SELFTEST_SSH)", Box::new(|app, c| {
            // An address like root@test-host:/var/log/app/big.log, with keys and known hosts set up.
            let Ok(addr) = std::env::var("BIGTEXT_SELFTEST_SSH") else { return Step::Skip("BIGTEXT_SELFTEST_SSH is not set".into()) };
            if c.first() {
                if let Err(e) = app.open_remote(&addr, crate::app::remote::How::InPlace) {
                    return Step::Fail(e);
                }
                return Step::Wait;
            }
            let waited = c.waited();
            if let Some(e) = app.test_error() {
                return Step::Fail(e);
            }
            let Some(d) = app.active_doc() else { return Step::Wait };
            if !d.is_ready() || d.remote_ssh.is_none() {
                return if waited > Duration::from_secs(20) { Step::Fail(format!("doc {:?} ready {}", d.title, d.is_ready())) } else { Step::Wait };
            }
            if c.mark == 0 {
                let read = d.buf.source.bytes_read();
                if read > 1 << 20 {
                    return Step::Fail(format!("{read} bytes read at open"));
                }
                app.search.query.pattern = "ERROR".into();
                app.search.query.regex = false;
                app.find_all();
                c.mark = 1;
                return Step::Wait;
            }
            let Some(r) = doc(app).results.as_ref() else { return Step::Fail("no results".into()) };
            let (done, server, n, error) = {
                let g = r.data.lock().unwrap();
                (g.done, g.server, g.matches.len(), g.error.clone())
            };
            if !done {
                return if waited > Duration::from_secs(60) { Step::Fail("the search never finished".into()) } else { Step::Wait };
            }
            let read = doc(app).buf.source.bytes_read();
            let id = doc(app).id;
            app.test_close(id);
            c.mark = 0;
            check(server && error.is_none() && n > 0 && read < 4 << 20, format!("{n} matches on the server, error {error:?}, {read} bytes read"))
        }));
        s(
            "remote in place: a web server that sends only whole files gets a download",
            Box::new(|app, c| {
                if c.first() {
                    let path = c.file("whole-only.log");
                    if std::fs::write(&path, "only whole\nfiles here\n").is_err() {
                        return Step::Fail("could not write the file".into());
                    }
                    let url = match bigtext::remote::serve_for_test(path, false) {
                        Ok(u) => u,
                        Err(e) => return Step::Skip(format!("no local server: {e}")),
                    };
                    if let Err(e) = app.open_remote(&url, crate::app::remote::How::InPlace) {
                        return Step::Fail(e);
                    }
                    return Step::Wait;
                }
                let done = app.active_doc().is_some_and(|d| {
                    d.is_ready()
                        && d.title == "whole-only.log"
                        && !d.buf.source.is_remote()
                        && d.temporary
                });
                if done && text(app) == "only whole\nfiles here\n" {
                    let id = doc(app).id;
                    app.test_close(id);
                    return Step::Next;
                }
                if c.waited() > Duration::from_secs(10) {
                    return Step::Fail(format!(
                        "doc {:?}",
                        app.active_doc().map(|d| (
                            d.title.clone(),
                            d.is_ready(),
                            d.buf.source.is_remote()
                        ))
                    ));
                }
                Step::Wait
            }),
        );
        s("private S3: an s3:// object opens in place, each request signed (a local S3 server checks the signatures)", Box::new({
            let mut log: Option<bigtext::remote::S3Log> = None;
            move |app, c| {
            let body: String = (0..5000).map(|n| format!("line {n:05} of the private S3 object\n")).collect();
            let fail = |e: String| {
                bigtext::s3::set_config_for_test(None);
                Step::Fail(e)
            };
            if c.first() {
                let root = c.file("s3-store");
                let dir = root.join("logs").join("app").join("2026");
                let written = std::fs::create_dir_all(&dir)
                    .and_then(|_| std::fs::write(dir.join("app.log"), &body))
                    .and_then(|_| std::fs::write(dir.join("whole.log"), "downloaded whole\nin signed parts\n"));
                if let Err(e) = written {
                    return Step::Fail(format!("could not write the objects: {e}"));
                }
                // Made-up keys: the self-test never reads the real ones.
                let creds = bigtext::s3::Credentials::new("AKIDSELFTEST", "self/test+SECRET", None, "the self-test");
                let (endpoint, seen) = match bigtext::remote::serve_s3_for_test(root, creds.clone(), "eu-central-1") {
                    Ok(x) => x,
                    Err(e) => return Step::Skip(format!("no local server: {e}")),
                };
                log = Some(seen);
                bigtext::s3::set_config_for_test(Some(bigtext::s3::Config {
                    creds: Some(creds),
                    endpoint: Some(endpoint),
                    ..Default::default()
                }));
                if let Err(e) = app.open_remote("s3://logs/app/2026/app.log", crate::app::remote::How::InPlace) {
                    return fail(e);
                }
                return Step::Wait;
            }
            if let Some(e) = app.test_error() {
                app.test_dismiss();
                return fail(e);
            }
            let ready = app.active_doc().is_some_and(|d| d.is_ready() && d.buf.source.is_remote() && d.title == "app.log");
            if !ready {
                return if c.waited() > Duration::from_secs(10) {
                    fail(format!("doc {:?}", app.active_doc().map(|d| (d.title.clone(), d.is_ready(), d.buf.source.is_remote()))))
                } else {
                    Step::Wait
                };
            }
            let t = text(app);
            let d = doc(app);
            let banner = d.banner.is_some() && d.read_only;
            let seen = log.as_ref().map(|l| l.lock().unwrap().join("\n")).unwrap_or_default();
            // us-east-1 first (none was set), then the region the server named.
            let signed = seen.contains("Credential=AKIDSELFTEST/")
                && seen.contains("/us-east-1/s3/aws4_request")
                && seen.contains("/eu-central-1/s3/aws4_request")
                && seen.contains(&format!("x-amz-content-sha256: {}", bigtext::s3::EMPTY_SHA256))
                && seen.contains("GET /logs/app/2026/app.log HTTP/1.1");
            let secret_shown = seen.contains("self/test+SECRET");
            let note = crate::app::remote::s3_note(&bigtext::s3::config());
            if t != body || !banner || !signed || secret_shown || !note.contains("the self-test") || !note.contains("127.0.0.1") {
                return fail(format!("text {} of {} bytes, banner {banner}, signed {signed}, secret shown {secret_shown}, note {note:?}", t.len(), body.len()));
            }
            Step::Next
            }
        }));
        s(
            "screenshot: a private S3 object read in place",
            shot_step("selftest-s3.png"),
        );
        s("private S3: an object downloads whole in signed parts, and a wrong secret key is named", Box::new(|app, c| {
            use crate::app::remote::How;
            let fail = |e: String| {
                bigtext::s3::set_config_for_test(None);
                Step::Fail(e)
            };
            if c.first() {
                // Never the real S3: only the server the step before started.
                if !bigtext::s3::config().endpoint.is_some_and(|e| e.starts_with("http://127.0.0.1:")) {
                    return fail("the local S3 server is not set up (the step before failed)".into());
                }
                if let Some(id) = app.active_doc().filter(|d| d.title == "app.log").map(|d| d.id) {
                    app.test_close(id);
                }
                if let Err(e) = app.open_remote("s3://logs/app/2026/whole.log", How::Whole) {
                    return fail(e);
                }
                return Step::Wait;
            }
            let waited = c.waited();
            if c.mark == 0 {
                if let Some(e) = app.test_error() {
                    app.test_dismiss();
                    return fail(e);
                }
                let done = app.active_doc().is_some_and(|d| d.is_ready() && d.title == "whole.log" && !d.buf.source.is_remote() && d.temporary);
                if !done {
                    return if waited > Duration::from_secs(10) { fail("the download never opened".into()) } else { Step::Wait };
                }
                let t = text(app);
                if t != "downloaded whole\nin signed parts\n" {
                    return fail(format!("downloaded {t:?}"));
                }
                let id = doc(app).id;
                app.test_close(id);
                // The same access key with another secret.
                let mut cfg = bigtext::s3::config();
                cfg.creds = Some(bigtext::s3::Credentials::new("AKIDSELFTEST", "not the secret", None, "the self-test's wrong key"));
                bigtext::s3::set_config_for_test(Some(cfg));
                if let Err(e) = app.open_remote("s3://logs/app/2026/app.log", How::InPlace) {
                    return fail(e);
                }
                c.mark = 1;
                return Step::Wait;
            }
            let Some(e) = app.test_error() else {
                if waited > Duration::from_secs(10) {
                    c.mark = 0;
                    return fail("no error for a wrong secret key".into());
                }
                return Step::Wait;
            };
            app.test_dismiss();
            bigtext::s3::set_config_for_test(None);
            c.mark = 0;
            let tab = app.active_doc().is_some_and(|d| d.title == "app.log");
            check(
                e.contains("SignatureDoesNotMatch") && e.contains("the self-test's wrong key") && !e.contains("not the secret") && !tab,
                format!("{e:?}, tab left {tab}"),
            )
        }));
        s("parquet: a Parquet file opens as a table of its rows (nested values as text, times in UTC), read-only", Box::new(|app, c| {
            #[cfg(not(feature = "parquet"))]
            {
                let _ = (app, c);
                Step::Skip("built without the parquet feature".into())
            }
            #[cfg(feature = "parquet")]
            {
                if c.first() {
                    // 4.6 KB of Parquet, 1.4 MB of CSV: the tab opens while the rest is read.
                    let path = c.file("sales.parquet");
                    if let Err(e) = std::fs::write(&path, SALES_PARQUET) {
                        return Step::Fail(e.to_string());
                    }
                    app.open_path(path);
                    return Step::Wait;
                }
                let Some(d) = tab_titled(app, "sales.parquet") else { return Step::Wait };
                if let crate::app::document::DocState::Failed(e) = &d.state {
                    return Step::Fail(e.clone());
                }
                if !d.is_ready() || d.growing.is_some() || d.reloading || d.buf.line_count().0 < 30_001 {
                    return if c.waited() > Duration::from_secs(20) {
                        Step::Fail(format!("ready {} growing {} lines {:?}", d.is_ready(), d.growing.is_some(), d.buf.line_count()))
                    } else {
                        Step::Wait
                    };
                }
                let banner = matches!(&d.banner, Some(Banner::Info(b)) if b.contains("(Parquet)"));
                let flags = (d.table, d.read_only, d.temporary, d.columnar.is_some());
                let t = text(app);
                let head: Vec<&str> = t.lines().take(3).collect();
                let last = t.lines().last().unwrap_or_default().to_string();
                check(
                    banner
                        && flags == (true, true, true, true)
                        && head == ["id,city,at,tags,amount", "0,Tashkent,2026-12-08T00:00:00Z,[0],0.00", "1,Samarkand,2026-12-08T00:00:01Z,[1],0.25"]
                        && last == "29999,Khiva,2026-12-08T08:19:59Z,[9],7499.75",
                    format!("banner {banner} flags {flags:?} head {head:?} last {last:?}"),
                )
            }
        }));
        s(
            "screenshot: a Parquet file as a table",
            shot_step("selftest-parquet.png"),
        );
        s("parquet: File → Parquet / Arrow file info… shows its columns, statistics and row groups", Box::new(|app, c| {
            #[cfg(not(feature = "parquet"))]
            {
                let _ = (app, c);
                Step::Skip("built without the parquet feature".into())
            }
            #[cfg(feature = "parquet")]
            {
                if c.first() {
                    let Some(ctx) = app.test_ctx() else { return Step::Fail("no context".into()) };
                    app.run(&ctx, crate::app::commands::Cmd::ColumnarInfo);
                    return Step::Wait;
                }
                let col = &app.columnar;
                if let Some(e) = &col.error {
                    return Step::Fail(e.clone());
                }
                let Some(i) = col.info.clone() else {
                    return if c.waited() > Duration::from_secs(10) { Step::Fail(format!("open {} running {}", col.open, col.running())) } else { Step::Wait };
                };
                let f = |n: &str| i.fields.iter().find(|f| f.name == n).map(|f| (f.min.clone().unwrap_or_default(), f.max.clone().unwrap_or_default()));
                let stats = (f("id"), f("at"), f("amount"));
                let want = (
                    Some(("0".to_string(), "29999".to_string())),
                    Some(("2026-12-08T00:00:00Z".to_string(), "2026-12-08T08:19:59Z".to_string())),
                    Some(("0.00".to_string(), "7499.75".to_string())),
                );
                let stored = i.columns.iter().any(|c| c.path == "tags.list.element" && c.compression == "SNAPPY");
                check(
                    col.open && i.rows == Some(30_000) && i.groups.len() == 3 && stats == want && stored && col.checked == [true; 5],
                    format!("rows {:?} groups {} stats {stats:?} stored {stored}", i.rows, i.groups.len()),
                )
            }
        }));
        s(
            "screenshot: Parquet / Arrow file info",
            shot_step("selftest-parquet-info.png"),
        );
        s(
            "parquet: the checked columns open as a table, and the file as JSON Lines",
            Box::new(|app, c| {
                #[cfg(not(feature = "parquet"))]
                {
                    let _ = (app, c);
                    Step::Skip("built without the parquet feature".into())
                }
                #[cfg(feature = "parquet")]
                {
                    use bigtext::columnar::Output;
                    let waited = c.waited();
                    let wait = |what: String| {
                        if waited > Duration::from_secs(20) {
                            Step::Fail(what)
                        } else {
                            Step::Wait
                        }
                    };
                    if c.first() {
                        app.columnar.checked = vec![false, true, false, false, true];
                        app.columnar_open_checked(Output::Csv);
                        return Step::Wait;
                    }
                    let title = if c.mark == 0 {
                        "sales.parquet (city, amount)"
                    } else {
                        "sales.parquet.jsonl"
                    };
                    let Some(d) = tab_titled(app, title) else {
                        return wait(format!("no tab {title}"));
                    };
                    if let crate::app::document::DocState::Failed(e) = &d.state {
                        c.mark = 0;
                        return Step::Fail(e.clone());
                    }
                    if !d.is_ready() || d.growing.is_some() || d.reloading {
                        return wait(format!("{title} ready {}", d.is_ready()));
                    }
                    let (id, table) = (d.id, d.table);
                    // A part is not the file: the session keeps only the whole file's tab, and a
                    // case cannot point into it.
                    let part = (
                        d.columnar_part,
                        crate::app::case_window::origin(d).is_none(),
                    );
                    let saved = app
                        .current_session()
                        .tabs
                        .iter()
                        .filter(|t| t.0.path.ends_with("sales.parquet"))
                        .count();
                    let active = app.active_doc().is_some_and(|a| a.id == id);
                    let t = text(app);
                    if c.mark == 0 {
                        if !(active
                            && table
                            && part == (true, true)
                            && saved == 1
                            && t.starts_with("city,amount\nTashkent,0.00\nSamarkand,0.25\n")
                            && t.lines().count() == 30_001)
                        {
                            return Step::Fail(format!(
                                "table {table} active {active} part {part:?} saved {saved} start {:?}",
                                &t[..t.len().min(80)]
                            ));
                        }
                        app.test_close(id);
                        app.columnar.checked.fill(true);
                        app.columnar_open_checked(Output::Jsonl);
                        c.mark = 1;
                        return Step::Wait;
                    }
                    c.mark = 0;
                    app.test_close(id);
                    let first = t.lines().next().unwrap_or_default().to_string();
                    check(
                    !table
                        && t.lines().count() == 30_000
                        && first.starts_with("{\"id\":0,\"city\":\"Tashkent\",\"at\":\"2026-12-08T00:00:00Z\",\"tags\":[0],\"amount\":"),
                    format!("table {table} lines {} first {first:?}", t.lines().count()),
                )
                }
            }),
        );
        s(
            "parquet: an Arrow IPC file opens as a table, and a damaged Parquet file says so",
            Box::new(|app, c| {
                #[cfg(not(feature = "parquet"))]
                {
                    let _ = (app, c);
                    Step::Skip("built without the parquet feature".into())
                }
                #[cfg(feature = "parquet")]
                {
                    let waited = c.waited();
                    let wait = |what: String| {
                        if waited > Duration::from_secs(15) {
                            Step::Fail(what)
                        } else {
                            Step::Wait
                        }
                    };
                    if c.first() {
                        app.columnar.open = false;
                        if let Some(id) = tab_titled(app, "sales.parquet").map(|d| d.id) {
                            app.test_close(id);
                        }
                        let (arrow, cut) = (c.file("events.arrow"), c.file("cut.parquet"));
                        let whole = std::fs::read(c.file("sales.parquet")).unwrap_or_default();
                        if let Err(e) = std::fs::write(&arrow, EVENTS_ARROW) {
                            return Step::Fail(e.to_string());
                        }
                        // Half of the file, its end mark kept: it looks like Parquet but is not whole.
                        if whole.len() < 100
                            || std::fs::write(&cut, [&whole[..whole.len() / 2], b"PAR1"].concat())
                                .is_err()
                        {
                            return Step::Fail("could not write cut.parquet".into());
                        }
                        app.open_path(arrow);
                        return Step::Wait;
                    }
                    if c.mark == 0 {
                        let Some(d) = tab_titled(app, "events.arrow") else {
                            return wait("no events.arrow tab".into());
                        };
                        if !d.is_ready() || d.growing.is_some() {
                            return wait(format!(
                                "events.arrow ready {} state failed {}",
                                d.is_ready(),
                                matches!(d.state, crate::app::document::DocState::Failed(_))
                            ));
                        }
                        let (id, table, arrow) = (
                            d.id,
                            d.table,
                            d.columnar == Some(bigtext::columnar::Kind::Arrow),
                        );
                        let t = text(app);
                        if !(table && arrow && t == "id,msg\n1,a\n2,\"b,c\"\n3,\n") {
                            return Step::Fail(format!("table {table} arrow {arrow} text {t:?}"));
                        }
                        app.test_close(id);
                        app.open_path(c.file("cut.parquet"));
                        c.mark = 1;
                        return Step::Wait;
                    }
                    let Some(d) = tab_titled(app, "cut.parquet") else {
                        return wait("no cut.parquet tab".into());
                    };
                    let crate::app::document::DocState::Failed(e) = &d.state else {
                        return wait(format!("cut.parquet ready {}", d.is_ready()));
                    };
                    let (e, id) = (e.clone(), d.id);
                    app.test_close(id);
                    c.mark = 0;
                    check(
                        e.contains("The Parquet file is damaged or not supported: "),
                        e,
                    )
                }
            }),
        );
        s(
            "right-to-left text: Hebrew and Arabic read in order; the caret and a click land where the letters show",
            Box::new(|app, c| {
                use bigtext::text::rows;
                if c.first() {
                    if let Err(e) = std::fs::write(c.file("bidi.txt"), BIDI_TXT) {
                        return Step::Fail(e.to_string());
                    }
                    app.open_path(c.file("bidi.txt"));
                    return Step::Wait;
                }
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                let font = egui::FontId::monospace(app.settings.font_size / ctx.zoom_factor());
                let glyphs = ['ש', 'ف']
                    .iter()
                    .all(|&ch| ctx.fonts_mut(|f| f.glyph_width(&font, ch)) > 0.0);
                let ready = wait_ready(app);
                if !ready || !glyphs {
                    return match c.waited() {
                        t if t < Duration::from_secs(8) => Step::Wait,
                        _ if cfg!(windows) => {
                            Step::Fail(format!("ready {ready}, Hebrew and Arabic glyphs {glyphs}"))
                        }
                        _ => Step::Skip("no system font with Hebrew and Arabic".into()),
                    };
                }
                if c.mark == 0 {
                    let d = doc(app);
                    let buf = &d.buf;
                    // Row starts: "ab שלום cd\n" is 15 bytes, the Arabic line 46, "שלום world 123\n" 19.
                    let row = |at: u64| rows::row_at(buf, at, None).ok();
                    let (Some(r0), Some(r1), Some(r2), Some(r3)) =
                        (row(0), row(15), row(61), row(80))
                    else {
                        return Step::Fail("rows not read".into());
                    };
                    let shown = |r: &rows::Row| rows::visual(buf, r).ok().flatten();
                    let cell = |r: &rows::Row, off: u64| rows::shown_cell_of_offset(buf, r, off).ok();
                    let at = |r: &rows::Row, col: u32| rows::shown_char_at_cell(buf, r, col).ok();
                    let v0 = shown(&r0).map(|v| (v.width, v.rtl));
                    let v2 = shown(&r2).map(|v| (v.width, v.rtl));
                    // "ab םולש cd": the caret before ש is at the right edge of the Hebrew word.
                    let carets = [cell(&r0, 3), cell(&r0, 5), cell(&r0, 11)];
                    // "ERROR 42 مداخلاب لاصتالا لشف": the number comes first after "ERROR ".
                    let four = at(&r1, 6).map(|o| o - r1.start);
                    // "world 123 םולש": a line that starts in Hebrew reads right to left.
                    let w = at(&r2, 0).map(|o| o - r2.start);
                    let plain = shown(&r3).is_none() && cell(&r3, 85) == Some(5);
                    if !(v0 == Some((10, false))
                        && carets == [Some(7), Some(6), Some(7)]
                        && four == Some(43)
                        && v2 == Some((14, true))
                        && w == Some(9)
                        && plain)
                    {
                        return Step::Fail(format!(
                            "row 0 {v0:?} carets {carets:?}; row 1 cell 6 {four:?}; row 2 {v2:?} cell 0 {w:?}; plain row {plain}"
                        ));
                    }
                    // Cell 6 shows ש's left edge, where ל meets it: the caret goes between them
                    // (offset 5), not to the logical cell 6 (offset 9).
                    let p = pos(app, 0, 6.0);
                    c.click(p, NONE);
                    c.mark = 1;
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                if caret != 5 {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail(format!("caret after the click {caret}"))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                // "b ש" selected: it shows as two pieces, "b " and ש at the right of the word.
                let d = doc(app);
                d.set_caret(1, false);
                d.set_caret(5, true);
                Step::Next
            }),
        );
        s(
            "screenshot: right-to-left text in reading order",
            shot_step("selftest-bidi.png"),
        );
        s(
            "right-to-left text: View → Right-to-left text in reading order turns it off and on, and is remembered",
            Box::new(|app, _c| {
                use crate::app::commands::Cmd;
                use bigtext::text::{bidi, rows};
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                let probe = |app: &mut BigTextApp| {
                    let saved = app.test_state_round_trip().bidi;
                    let on = (app.settings.bidi, bidi::enabled(), saved);
                    let d = doc(app);
                    let row = rows::row_at(&d.buf, 0, None).ok();
                    let shown = row.map(|r| {
                        (
                            rows::visual(&d.buf, &r).ok().flatten().is_some(),
                            rows::shown_cell_of_offset(&d.buf, &r, 3).ok(),
                        )
                    });
                    (on, shown)
                };
                app.run(&ctx, Cmd::ReadingOrder);
                let off = probe(app);
                app.run(&ctx, Cmd::ReadingOrder);
                let on = probe(app);
                check(
                    off == ((false, false, Some(false)), Some((false, Some(3))))
                        && on == ((true, true, Some(true)), Some((true, Some(7)))),
                    format!("off {off:?}, on {on:?}"),
                )
            }),
        );
        s(
            "right-to-left text: Arabic and Hebrew cells of a CSV table read in order",
            Box::new(|app, c| {
                if c.first() {
                    if let Err(e) = std::fs::write(c.file("rtl.csv"), RTL_CSV) {
                        return Step::Fail(e.to_string());
                    }
                    app.open_path(c.file("rtl.csv"));
                    return Step::Wait;
                }
                if !wait_ready(app) || doc(app).table_state.header_cells.is_empty() {
                    return if c.waited() > Duration::from_secs(8) {
                        Step::Fail(format!("table {}", doc(app).table))
                    } else {
                        Step::Wait
                    };
                }
                let d = doc(app);
                let (table, cols) = (d.table, d.table_state.header_cells.len());
                let t = text(app);
                let cell = t
                    .lines()
                    .nth(2)
                    .and_then(|l| l.split(',').nth(1))
                    .unwrap_or_default()
                    .to_string();
                let pieces = bigtext::text::bidi::display_pieces(&cell).map(|(p, rtl)| {
                    (
                        p.iter()
                            .map(|(r, _)| cell[r.clone()].to_string())
                            .collect::<Vec<_>>(),
                        rtl,
                    )
                });
                check(
                    table
                        && cols == 3
                        && t == RTL_CSV
                        && pieces == Some((vec!["עולם".into(), " ".into(), "שלום".into()], true)),
                    format!("table {table} columns {cols} cell {cell:?} pieces {pieces:?}"),
                )
            }),
        );
        s(
            "screenshot: right-to-left cells in a table",
            shot_step("selftest-bidi-table.png"),
        );
        s(
            "right-to-left text: tabs closed",
            Box::new(|app, _c| {
                let ids: Vec<u64> = app
                    .docs
                    .iter()
                    .filter(|d| d.title == "bidi.txt" || d.title == "rtl.csv")
                    .map(|d| d.id)
                    .collect();
                let n = ids.len();
                for id in ids {
                    app.test_close(id);
                }
                let left = app
                    .docs
                    .iter()
                    .filter(|d| d.title == "bidi.txt" || d.title == "rtl.csv")
                    .count();
                check(n == 2 && left == 0, format!("closed {n}, left {left}"))
            }),
        );
        s("open alerts.log", open_step("alerts.log"));
        s(
            "alerts on new lines: a pattern set on a followed log",
            Box::new(|app, _c| {
                let real = std::env::var_os("BIGTEXT_SELFTEST_NOTIFY").is_some();
                if !real {
                    crate::app::notify::capture();
                }
                doc(app).follow = true;
                let q = bigtext::search::Query {
                    pattern: "ERROR".into(),
                    regex: false,
                    case_sensitive: true,
                    ..Default::default()
                };
                if let Err(e) = app.add_alert(q) {
                    return Step::Fail(e);
                }
                let len = doc(app).buf.len();
                let scanned = doc(app).alerts.as_ref().map(|a| a.scanned);
                check(
                    scanned == Some(len),
                    format!("scanned {scanned:?} of {len}"),
                )
            }),
        );
        s("alerts: a matching line added alerts once; the line already there and an unfinished one do not", Box::new(|app, c| {
            if c.first() {
                use std::io::Write;
                let r = std::fs::OpenOptions::new().append(true).open(c.file("alerts.log")).and_then(|mut f| f.write_all(b"INFO ok\nERROR boom\nERROR half"));
                if let Err(e) = r {
                    return Step::Fail(e.to_string());
                }
                return Step::Wait;
            }
            let Some(a) = doc(app).alerts.as_ref() else { return Step::Fail("no alerts".into()) };
            let hits: Vec<String> = a.hits.iter().map(|h| h.text.clone()).collect();
            if a.total == 0 {
                return if c.waited() > Duration::from_secs(10) { Step::Fail(format!("no alert; doc {} bytes", doc(app).buf.len())) } else { Step::Wait };
            }
            if c.waited() < Duration::from_millis(600) {
                return Step::Wait;
            }
            let sent = crate::app::notify::captured();
            let real = std::env::var_os("BIGTEXT_SELFTEST_NOTIFY").is_some();
            check(
                a.total == 1 && hits == ["ERROR boom"] && (real || (sent.len() == 1 && sent[0].0 == "BigText: alerts.log" && sent[0].1 == "ERROR boom" && sent[0].2)),
                format!("total {}, hits {hits:?}, sent {sent:?}", a.total),
            )
        }));
        s(
            "alerts: the finished line alerts; its notification waits for the ten seconds",
            Box::new(|app, c| {
                if c.first() {
                    use std::io::Write;
                    let r = std::fs::OpenOptions::new()
                        .append(true)
                        .open(c.file("alerts.log"))
                        .and_then(|mut f| f.write_all(b"\nINFO done\n"));
                    if let Err(e) = r {
                        return Step::Fail(e.to_string());
                    }
                    return Step::Wait;
                }
                let Some(a) = doc(app).alerts.as_ref() else {
                    return Step::Fail("no alerts".into());
                };
                if a.total < 2 {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail(format!("total {}", a.total))
                    } else {
                        Step::Wait
                    };
                }
                let last = a.hits.back().map(|h| h.text.clone());
                let sent = crate::app::notify::captured().len();
                let real = std::env::var_os("BIGTEXT_SELFTEST_NOTIFY").is_some();
                check(
                    a.total == 2 && last.as_deref() == Some("ERROR half") && (real || sent == 1),
                    format!("total {}, last {last:?}, sent {sent}", a.total),
                )
            }),
        );
        s(
            "alerts: the window with the lines that matched",
            Box::new(|app, c| {
                if c.first() {
                    app.open_alerts();
                    return Step::Wait;
                }
                if c.waited() < Duration::from_millis(300) {
                    return Step::Wait;
                }
                check(app.alerts.open, "window not open")
            }),
        );
        s(
            "smart alerts: muted, a surge of error lines and a new message pattern are listed, not announced",
            Box::new(|app, c| {
                let real = std::env::var_os("BIGTEXT_SELFTEST_NOTIFY").is_some();
                if c.first() {
                    use std::io::Write;
                    app.alerts.muted = Some(None);
                    let rules = bigtext::smart_alerts::Rules {
                        surge: Some((2, 1)),
                        new_patterns: Some(true),
                        slow: None,
                    };
                    if let Err(e) = app.set_alert_rules(rules) {
                        return Step::Fail(e);
                    }
                    let r = std::fs::OpenOptions::new()
                        .append(true)
                        .open(c.file("alerts.log"))
                        .and_then(|mut f| f.write_all(b"ERROR boom\nERROR boom\nERROR disk full\n"));
                    if let Err(e) = r {
                        return Step::Fail(e.to_string());
                    }
                    return Step::Wait;
                }
                let Some(a) = doc(app).alerts.as_ref() else {
                    return Step::Fail("no alerts".into());
                };
                if a.total < 7 {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail(format!("total {}", a.total))
                    } else {
                        Step::Wait
                    };
                }
                if c.waited() < Duration::from_millis(600) {
                    return Step::Wait;
                }
                let hits: Vec<String> = a.hits.iter().skip(2).map(|h| h.text.clone()).collect();
                let sent = crate::app::notify::captured().len();
                check(
                    a.total == 7
                        && hits
                            == [
                                "ERROR boom",
                                "ERROR boom",
                                "ERROR disk full",
                                "3 error lines in 1 minutes: ERROR disk full",
                                "New message pattern: ERROR disk full",
                            ]
                        && (real || sent == 1),
                    format!("total {}, hits {hits:?}, sent {sent}", a.total),
                )
            }),
        );
        s(
            "screenshot: alerts on new lines",
            shot_step("selftest-alerts.png"),
        );
        s("alerts: a real system notification is taken by the system (needs BIGTEXT_SELFTEST_NOTIFY)", Box::new(|_app, _c| {
            if std::env::var_os("BIGTEXT_SELFTEST_NOTIFY").is_none() {
                return Step::Skip("BIGTEXT_SELFTEST_NOTIFY is not set".into());
            }
            let shown = crate::app::notify::show("BigText: alerts.log", "ERROR boom\n(+1 more lines)", true);
            check(shown, "the system did not take the notification")
        }));
        s(
            "alerts: removing the last pattern and the smart alerts ends the alerts",
            Box::new(|app, _c| {
                app.remove_alert(0);
                if doc(app).alerts.is_none() {
                    return Step::Fail("the smart alerts went with the pattern".into());
                }
                let _ = app.set_alert_rules(bigtext::smart_alerts::Rules::default());
                app.alerts.muted = None;
                app.alerts.open = false;
                let gone = doc(app).alerts.is_none();
                doc(app).follow = false;
                check(gone, "alerts still there")
            }),
        );
        s("open shop.sql", open_step("shop.sql"));
        s(
            "SQL dump tables: the tables of a mysqldump with their rows",
            Box::new(|app, c| {
                if c.first() {
                    app.open_sql_dump();
                    return Step::Wait;
                }
                let Some(r) = doc(app).sql_dump.as_ref() else {
                    return Step::Fail("no dump".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail("still reading".into())
                    } else {
                        Step::Wait
                    };
                }
                let Some(d) = g.d.as_ref() else {
                    return Step::Fail(format!("no result: {:?}", g.error));
                };
                let tables: Vec<(String, u64, bool)> = d
                    .tables
                    .iter()
                    .map(|t| (t.name.clone(), t.rows, t.created))
                    .collect();
                check(
                    d.dialect == bigtext::sqldump::Dialect::MySql
                        && tables
                            == [
                                ("customers".to_string(), 3, true),
                                ("orders".to_string(), 4, true),
                            ]
                        && !d.other.is_empty(),
                    format!("{:?} {tables:?}, other {}", d.dialect, d.other.len()),
                )
            }),
        );
        s(
            "SQL dump tables: a click goes to the table's CREATE TABLE",
            Box::new(|app, c| {
                let first = doc(app)
                    .sql_dump
                    .as_ref()
                    .and_then(|r| r.data.lock().unwrap().d.as_ref().map(|d| d.tables[1].first));
                let Some(off) = first else {
                    return Step::Fail("no table".into());
                };
                if c.first() {
                    doc(app).goto_offset(off);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                check(
                    SHOP_SQL[caret as usize..].starts_with("CREATE TABLE `orders`"),
                    format!("caret {caret}"),
                )
            }),
        );
        s(
            "SQL dump rows: a table's INSERT values in a grid, named by its CREATE TABLE",
            Box::new(|app, c| {
                use bigtext::sqldump::rows::Cell;
                if c.first() {
                    app.preview_dump_rows("customers".into());
                    return Step::Wait;
                }
                let Some(rv) = app.sql_dump.rows.as_ref() else {
                    return Step::Fail("no preview".into());
                };
                let data = rv.data.lock().unwrap();
                let Some(r) = data.as_ref() else {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("still reading".into())
                    } else {
                        Step::Wait
                    };
                };
                let Ok(p) = r else {
                    return Step::Fail(format!("{r:?}"));
                };
                let raw = |s: &str| Cell::Raw(s.into());
                let text = |s: &str| Cell::Text(s.into());
                check(
                    p.columns == ["id", "name"]
                        && p.rows
                            == [
                                vec![raw("1"), text("Ann; the first")],
                                vec![raw("2"), text("Bob")],
                                vec![raw("3"), text("Dan")],
                            ]
                        && !p.more,
                    format!("{p:?}"),
                )
            }),
        );
        s(
            "screenshot: SQL dump tables",
            shot_step("selftest-sql-dump.png"),
        );
        s(
            "SQL dump tables: a table opens in a tab of its own, with the dump's settings",
            Box::new(|app, c| {
                if c.first() {
                    app.save_dump_tables(vec!["orders".into()], true);
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let d = doc(app);
                    if d.title != "orders (shop)" || !d.is_ready() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("active tab {:?}", d.title))
                        } else {
                            Step::Wait
                        };
                    }
                    let t = text(app);
                    let ok = t.starts_with("-- MySQL dump")
                        && t.contains("SET NAMES utf8mb4")
                        && t.contains("CREATE TABLE `orders`")
                        && t.contains("(10,1),(11,2),(12,3),(13,1);")
                        && !t.contains("customers")
                        && !t.contains("VIEW")
                        && t.trim_end()
                            .ends_with("Dump completed on 2026-11-13 10:00:00");
                    if !ok {
                        return Step::Fail(format!("text {t:?}"));
                    }
                    c.key(Key::W, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                if app.docs.iter().any(|d| d.title == "orders (shop)") {
                    return Step::Wait;
                }
                c.mark = 0;
                Step::Next
            }),
        );
        s(
            "SQL dump rows: a table's rows open as a CSV table",
            Box::new(|app, c| {
                if c.first() {
                    app.dump_rows_table("customers".into());
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let d = doc(app);
                    if d.title != "customers (rows)" || !d.is_ready() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("active tab {:?}", d.title))
                        } else {
                            Step::Wait
                        };
                    }
                    let (t, table) = (text(app), doc(app).table);
                    if t != "id,name\n1,Ann; the first\n2,Bob\n3,Dan\n" || !table {
                        return Step::Fail(format!("table {table}, text {t:?}"));
                    }
                    c.key(Key::W, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                if app.docs.iter().any(|d| d.title == "customers (rows)") {
                    return Step::Wait;
                }
                c.mark = 0;
                Step::Next
            }),
        );
        s(
            "SQL dump rows: saved as JSON Lines, numbers as numbers",
            Box::new(|app, c| {
                let path = c.file("orders.jsonl");
                if c.first() {
                    let _ = std::fs::remove_file(&path);
                    let Some((dump, _, snap)) = app.dump_parts() else {
                        return Step::Fail("no dump".into());
                    };
                    app.save_dump_rows_to(
                        snap,
                        dump,
                        1,
                        bigtext::sqldump::rows::RowFormat::Jsonl,
                        path,
                    );
                    return Step::Wait;
                }
                let t = std::fs::read_to_string(&path).unwrap_or_default();
                if t.is_empty() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("no file".into())
                    } else {
                        Step::Wait
                    };
                }
                app.sql_dump.open = false;
                app.sql_dump.rows = None;
                check(
                    t.lines().next() == Some(r#"{"id":10,"customer_id":1}"#)
                        && t.lines().count() == 4,
                    format!("{t:?}"),
                )
            }),
        );
        s(
            "container and service logs: a command's output and errors in one followed tab",
            Box::new(|app, c| {
                if c.first() {
                    let mut cmd = if cfg!(windows) {
                        let mut c = std::process::Command::new("cmd");
                        c.args(["/C", "echo out1&echo err1 1>&2&echo out2"]);
                        c
                    } else {
                        let mut c = std::process::Command::new("sh");
                        c.args(["-c", "echo out1; echo err1 >&2; echo out2"]);
                        c
                    };
                    cmd.stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::piped());
                    bigtext::remote::hide_console(&mut cmd);
                    let r = crate::app::remote::temp_copy("merged.log").and_then(|(path, file)| {
                        app.follow_process(cmd, "merged (docker)".into(), path, file, "cmd")
                    });
                    if let Err(e) = r {
                        return Step::Fail(e);
                    }
                    return Step::Wait;
                }
                let t = text(app);
                let ok = app
                    .active_doc()
                    .is_some_and(|d| d.title == "merged (docker)" && d.follow && d.read_only);
                if ok && ["out1", "err1", "out2"].iter().all(|x| t.contains(x)) {
                    if let Some(id) = app.active_doc().map(|d| d.id) {
                        app.close_tab(id, true);
                    }
                    return Step::Next;
                }
                if c.waited() > Duration::from_secs(10) {
                    return Step::Fail(format!(
                        "{:?}: {t:?}",
                        app.active_doc().map(|d| d.title.clone())
                    ));
                }
                Step::Wait
            }),
        );
        s(
            "container and service logs: the picker with a cluster's pods",
            Box::new(|app, c| {
                use bigtext::logsources::Pod;
                if c.first() {
                    let pod = |ns: &str,
                               name: &str,
                               status: &str,
                               ready: (u32, u32),
                               restarts: u32,
                               containers: &[&str]| Pod {
                        namespace: ns.into(),
                        name: name.into(),
                        status: status.into(),
                        ready,
                        restarts,
                        containers: containers.iter().map(|c| c.to_string()).collect(),
                        init_containers: Vec::new(),
                    };
                    let listing = crate::app::log_sources::Listing {
                        contexts: vec!["prod-eu".into(), "staging".into()],
                        current_context: Some("prod-eu".into()),
                        pods: vec![
                            pod(
                                "shop",
                                "payment-7d9f4c-x2k4m",
                                "Running",
                                (2, 2),
                                0,
                                &["app", "proxy"],
                            ),
                            pod("shop", "cart-5b8d6f-q9r2t", "Running", (1, 1), 0, &["cart"]),
                            pod(
                                "shop",
                                "worker-6c4f8b-z7k1p",
                                "CrashLoopBackOff",
                                (0, 1),
                                12,
                                &["worker"],
                            ),
                            pod(
                                "kube-system",
                                "coredns-ccb96694c-9nxvd",
                                "Running",
                                (1, 1),
                                0,
                                &["coredns"],
                            ),
                        ],
                        ..Default::default()
                    };
                    app.test_log_listing(crate::app::log_sources::Tab::Kubernetes, listing);
                    app.log_sources.selected = Some("shop/payment-7d9f4c-x2k4m".into());
                    return Step::Wait;
                }
                if c.waited() < Duration::from_millis(300) {
                    return Step::Wait;
                }
                check(app.log_sources.open, "picker not open")
            }),
        );
        s(
            "screenshot: the container and service log picker",
            shot_step("selftest-log-sources.png"),
        );
        s(
            "close the picker",
            Box::new(|app, _c| {
                app.log_sources.open = false;
                app.log_sources.selected = None;
                Step::Next
            }),
        );
        s(
            "a Docker container's log, followed (needs BIGTEXT_SELFTEST_DOCKER)",
            log_source_step(
                "BIGTEXT_SELFTEST_DOCKER",
                crate::app::log_sources::Tab::Docker,
                true,
                false,
            ),
        );
        s(
            "a Kubernetes pod's container, read once (needs BIGTEXT_SELFTEST_K8S)",
            log_source_step(
                "BIGTEXT_SELFTEST_K8S",
                crate::app::log_sources::Tab::Kubernetes,
                false,
                false,
            ),
        );
        s(
            "a crashed pod's previous run (needs BIGTEXT_SELFTEST_K8S_PREVIOUS)",
            log_source_step(
                "BIGTEXT_SELFTEST_K8S_PREVIOUS",
                crate::app::log_sources::Tab::Kubernetes,
                false,
                true,
            ),
        );
        s(
            "a systemd unit's journal over SSH, followed (needs BIGTEXT_SELFTEST_JOURNAL)",
            log_source_step(
                "BIGTEXT_SELFTEST_JOURNAL",
                crate::app::log_sources::Tab::Journal,
                true,
                false,
            ),
        );
        s(
            "open remote: what a followed command sends grows in its tab; closing the tab ends it",
            Box::new(|app, c| {
                if c.first() {
                    let mut cmd = if cfg!(windows) {
                        let mut c = std::process::Command::new("cmd");
                        c.args(["/C", "echo line1&echo line2"]);
                        c
                    } else {
                        let mut c = std::process::Command::new("sh");
                        c.args(["-c", "printf 'line1\\nline2\\n'"]);
                        c
                    };
                    cmd.stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::piped());
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        cmd.creation_flags(0x0800_0000);
                    }
                    if let Err(e) = app.test_follow(cmd, "follow.log") {
                        return Step::Fail(e);
                    }
                    return Step::Wait;
                }
                let t = text(app);
                let following = app
                    .active_doc()
                    .is_some_and(|d| d.title == "follow.log" && d.follow && d.read_only);
                if following && t.contains("line2") {
                    if let Some(id) = app.active_doc().map(|d| d.id) {
                        app.close_tab(id, true);
                    }
                    return check(t.starts_with("line1"), format!("{t:?}"));
                }
                if c.waited() > Duration::from_secs(8) {
                    return Step::Fail(format!("following {following}, text {t:?}"));
                }
                Step::Wait
            }),
        );
        s("open epoch.log", open_step("epoch.log"));
        s(
            "go to time in a log of Unix times",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::T, CTRL_SHIFT);
                    c.push(vec![], NONE);
                    c.typed("2024-05-01 14:33:30");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                // The first line at or after 14:33:30 is the third one.
                let want = "1714573925 start\n1714573985 middle\n".len() as u64;
                let caret = doc(app).view.caret;
                if caret != want {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("caret {caret}, want {want}"))
                    } else {
                        Step::Wait
                    };
                }
                doc(app).select(0, want);
                let dt = doc(app).selection_time_delta();
                doc(app).select(0, 0);
                check(dt == Some(60_000), format!("Δt {dt:?}"))
            }),
        );
        s("levels.log again", open_step("levels.log"));
        s(
            "saved search: saved with its \"!\", applied as a filter later",
            Box::new(|app, c| {
                let line = |n: usize| {
                    LEVELS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    app.search.query = bigtext::search::Query {
                        pattern: "INFO".into(),
                        case_sensitive: true,
                        ..Default::default()
                    };
                    app.search.invert = true;
                    app.save_search("Not info");
                    app.search.query.pattern = "something else".into();
                    app.search.invert = false;
                    let Some(i) = app.settings.saved.iter().position(|s| s.name == "Not info")
                    else {
                        return Step::Fail("not saved".into());
                    };
                    app.apply_saved(i);
                    return Step::Wait;
                }
                let d = doc(app);
                let Some(r) = d.filter.as_ref() else {
                    return Step::Fail("no filter".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let ok = g.lines == vec![line(1), line(2), line(3), line(5)]
                    && r.spec.invert
                    && r.query.pattern == "INFO";
                let got = format!(
                    "lines {:?} invert {} pattern {:?}",
                    g.lines, r.spec.invert, r.query.pattern
                );
                drop(g);
                if let Some(r) = doc(app).filter.take() {
                    r.cancel.cancel();
                }
                app.search.invert = false;
                app.search.open = false;
                check(ok, got)
            }),
        );
        s("open multi.txt", open_step("multi.txt"));
        s(
            "Ctrl+D: the word, then its next occurrences as cursors; typing changes all",
            Box::new(|app, c| {
                if c.first() {
                    let p = pos(app, 0, 1.0);
                    c.click(p, NONE);
                    c.key(Key::D, CTRL);
                    return Step::Wait;
                }
                let n = doc(app).view.extra.len();
                match c.mark {
                    // The word, then two more occurrences.
                    0 | 1
                        if doc(app).find_job.is_none()
                            && n == c.mark as usize
                            && doc(app).selection() != (1, 1) =>
                    {
                        c.mark += 1;
                        c.key(Key::D, CTRL);
                        Step::Wait
                    }
                    2 if doc(app).find_job.is_none() && n == 2 => {
                        c.mark = 3;
                        c.typed("bar");
                        Step::Wait
                    }
                    3 if text(app).starts_with("bar x bar y bar\n") => {
                        c.mark = 4;
                        c.key(Key::Escape, NONE);
                        Step::Wait
                    }
                    4 if n == 0 => {
                        c.mark = 0;
                        Step::Next
                    }
                    _ if c.waited() > Duration::from_secs(5) => Step::Fail(format!(
                        "step {}: {n} extra cursors, selection {:?}, text {:?}",
                        c.mark,
                        doc(app).selection(),
                        text(app)
                    )),
                    _ => Step::Wait,
                }
            }),
        );
        s(
            "Alt+click adds a cursor; Backspace at both",
            Box::new(|app, c| {
                if c.first() {
                    let (a, b) = (pos(app, 1, 5.0), pos(app, 2, 6.0));
                    c.click(a, NONE);
                    c.click(b, ALT);
                    c.key(Key::Backspace, NONE);
                    return Step::Wait;
                }
                let t = text(app);
                if !t.ends_with("firs\nsecon\n") {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!(
                            "text {t:?}, {} extra cursors",
                            doc(app).view.extra.len()
                        ))
                    } else {
                        Step::Wait
                    };
                }
                c.key(Key::Escape, NONE);
                Step::Next
            }),
        );
        s(
            "Ctrl+Alt+Down, Alt+F3, Alt+Shift+I and Ctrl+click make cursors; typing changes all",
            Box::new(|app, c| {
                const BEFORE: &str = "bar x bar y bar\nfirs\nsecon\n";
                const ALT_SHIFT: Modifiers = Modifiers {
                    alt: true,
                    ctrl: false,
                    shift: true,
                    mac_cmd: false,
                    command: false,
                };
                if c.first() {
                    if text(app) != BEFORE {
                        return Step::Fail(format!("the text is {:?}", text(app)));
                    }
                    let p = pos(app, 0, 0.0);
                    c.click(p, NONE);
                    c.key(Key::ArrowDown, CTRL_ALT);
                    c.key(Key::ArrowDown, CTRL_ALT);
                    c.typed(">");
                    return Step::Wait;
                }
                let (t, n) = (text(app), doc(app).view.extra.len());
                let idle = doc(app).find_job.is_none();
                match c.mark {
                    0 if t == ">bar x bar y bar\n>firs\n>secon\n" => {
                        c.mark = 1;
                        c.key(Key::Escape, NONE);
                        c.key(Key::Z, CTRL);
                        Step::Wait
                    }
                    // Alt+F3 in "bar": every whole "bar" gets a cursor.
                    1 if t == BEFORE && n == 0 => {
                        c.mark = 2;
                        let p = pos(app, 0, 1.0);
                        c.click(p, NONE);
                        c.key(Key::F3, ALT);
                        Step::Wait
                    }
                    2 if idle && n == 2 => {
                        c.mark = 3;
                        c.typed("baz");
                        Step::Wait
                    }
                    3 if t == "baz x baz y baz\nfirs\nsecon\n" => {
                        c.mark = 4;
                        c.key(Key::Escape, NONE);
                        // One undo step per letter typed.
                        for _ in 0..3 {
                            c.key(Key::Z, CTRL);
                        }
                        Step::Wait
                    }
                    // Alt+Shift+I on the last two lines: a selection on each.
                    4 if t == BEFORE && n == 0 => {
                        c.mark = 5;
                        doc(app).select(16, 27);
                        c.key(Key::I, ALT_SHIFT);
                        c.typed("!");
                        Step::Wait
                    }
                    5 if t == "bar x bar y bar\n!\n!\n" => {
                        c.mark = 6;
                        c.key(Key::Escape, NONE);
                        c.key(Key::Z, CTRL);
                        Step::Wait
                    }
                    // Ctrl+click adds a cursor at the end of "secon".
                    6 if t == BEFORE && n == 0 => {
                        c.mark = 7;
                        let (a, b) = (pos(app, 1, 4.0), pos(app, 2, 5.0));
                        c.click(a, NONE);
                        c.click(b, CTRL);
                        c.typed("?");
                        Step::Wait
                    }
                    7 if t == "bar x bar y bar\nfirs?\nsecon?\n" => {
                        c.mark = 8;
                        c.key(Key::Escape, NONE);
                        c.key(Key::Z, CTRL);
                        Step::Wait
                    }
                    8 if t == BEFORE && n == 0 => {
                        c.mark = 0;
                        Step::Next
                    }
                    _ if c.waited() > Duration::from_secs(5) => Step::Fail(format!(
                        "step {}: {n} extra cursors, selection {:?}, text {t:?}",
                        c.mark,
                        doc(app).selection()
                    )),
                    _ => Step::Wait,
                }
            }),
        );
        s("open brackets.json", open_step("brackets.json"));
        s(
            "the bracket pair at the caret is highlighted; Ctrl+] jumps between them",
            Box::new(|app, c| {
                use bigtext::brackets::Pair;
                let close = BRACKETS_JSON.trim_end().len() as u64 - 1;
                let inner = BRACKETS_JSON.find("{\"b").unwrap() as u64;
                if c.first() {
                    doc(app).set_caret(0, false);
                    if app.caret_pair() != Some(Pair::Brackets(0, close)) {
                        return Step::Fail(format!("pair {:?}", app.caret_pair()));
                    }
                    c.key(Key::CloseBracket, CTRL);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                match c.mark {
                    0 if caret == close => {
                        c.mark = 1;
                        c.key(Key::CloseBracket, CTRL);
                        Step::Wait
                    }
                    1 if caret == 0 => {
                        // Inside "b": to the brace around it.
                        c.mark = 2;
                        doc(app).set_caret(inner + 3, false);
                        c.key(Key::CloseBracket, CTRL);
                        Step::Wait
                    }
                    2 if caret == inner => {
                        c.mark = 0;
                        Step::Next
                    }
                    _ if c.waited() > Duration::from_secs(3) => {
                        Step::Fail(format!("step {} caret {caret}", c.mark))
                    }
                    _ => Step::Wait,
                }
            }),
        );
        s("open ws.txt", open_step("ws.txt"));
        s(
            "show whitespace",
            Box::new(|app, _c| {
                app.settings.show_ws = true;
                Step::Next
            }),
        );
        s(
            "whitespace shown as · → ↵ keeps every character in its place",
            Box::new(|app, c| {
                if c.mark == 0 {
                    c.mark = 1;
                    // "a b" then a one-cell tab: "c" is in cell 4.
                    let p = pos(app, 0, 4.0);
                    c.click(p, NONE);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                if caret != 4 {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("caret {caret}"))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                app.settings.show_ws = false;
                Step::Next
            }),
        );
        let mut before = (0.0f32, 0usize);
        s(
            "column ruler: the text starts below it and a click still lands in its cell; line breaks have their own switch",
            Box::new(move |app, c| {
                use crate::app::commands::Cmd;
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                let top = |app: &mut BigTextApp| doc(app).view.text_rect.map_or(0.0, |r| r.top());
                if c.mark == 0 {
                    before = (top(app), doc(app).view.rows_on_screen);
                    app.settings.show_ws = true;
                    app.run(&ctx, Cmd::ColumnRuler);
                    app.run(&ctx, Cmd::ShowBreaks);
                    c.mark = 1;
                    return Step::Wait;
                }
                if c.mark == 1 {
                    let (now, rows) = (top(app), doc(app).view.rows_on_screen);
                    if now <= before.0 || rows > before.1 {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail(format!("text top {} → {now}, rows {} → {rows}", before.0, before.1))
                        } else {
                            Step::Wait
                        };
                    }
                    c.mark = 2;
                    // "a b" then a one-cell tab: "c" is in cell 4.
                    let p = pos(app, 0, 4.0);
                    c.click(p, NONE);
                    return Step::Wait;
                }
                let caret = doc(app).view.caret;
                let on = (app.settings.column_ruler, app.settings.show_breaks);
                if caret != 4 || on != (true, true) {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("caret {caret}, ruler and breaks {on:?}"))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                Step::Next
            }),
        );
        s(
            "screenshot: column ruler, whitespace, line breaks and [EOF]",
            shot_step("selftest-ruler.png"),
        );
        s(
            "column ruler and line breaks off again",
            Box::new(|app, _c| {
                app.settings.column_ruler = false;
                app.settings.show_breaks = false;
                app.settings.show_ws = false;
                Step::Next
            }),
        );
        s("open outline.json", open_step("outline.json"));
        s(
            "JSON structure: the top level's keys in the side panel",
            Box::new(|app, c| {
                if c.first() {
                    app.json_open = false;
                    app.toggle_json_panel();
                    return Step::Wait;
                }
                let Some(t) = doc(app).json.as_ref() else {
                    return Step::Fail("no outline".into());
                };
                let keys: Vec<String> = t
                    .nodes
                    .iter()
                    .skip(1)
                    .filter_map(|n| n.child.key.clone())
                    .collect();
                if keys.len() < 2 {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("keys {keys:?}, error {:?}", t.error))
                    } else {
                        Step::Wait
                    };
                }
                check(
                    keys == vec!["name".to_string(), "items".to_string()],
                    format!("keys {keys:?}"),
                )
            }),
        );
        s(
            "JSON path: go to $.items[2].id, and the path at the caret",
            Box::new(|app, c| {
                let at = |s: &str| OUTLINE_JSON.find(s).unwrap() as u64;
                if c.first() {
                    app.json_goto("$.items[2].id");
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let sel = doc(app).selection();
                    if sel != (at("12"), at("12") + 2) {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("selection {sel:?}"))
                        } else {
                            Step::Wait
                        };
                    }
                    c.mark = 1;
                    doc(app).set_caret(at("11"), false);
                    app.json_path_at_caret();
                    return Step::Wait;
                }
                let path = doc(app)
                    .json
                    .as_ref()
                    .map(|t| t.path.clone())
                    .unwrap_or_default();
                if path != "$.items[1].id" {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("path {path:?}"))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                app.json_open = false;
                Step::Next
            }),
        );
        s(
            "JSON structure in Russian: the side panel keeps its width (a row wider than the panel made it grow every frame until the text had no room, and BigText closed)",
            Box::new(|app, c| {
                use crate::app::i18n::{set_lang, Lang};
                if c.first() {
                    set_lang(Lang::Ru);
                    app.json_open = false;
                    app.toggle_json_panel();
                    c.mark = 0;
                    return Step::Wait;
                }
                if c.frames < 5 {
                    return Step::Wait;
                }
                let Some((w, screen)) = app.ctx_clone().and_then(|ctx| {
                    egui::containers::panel::PanelState::load(&ctx, egui::Id::new("json"))
                        .map(|s| (s.size().x, ctx.content_rect().width()))
                }) else {
                    return Step::Fail("no panel state".into());
                };
                if c.mark == 0 {
                    c.mark = w.max(1.0) as u64;
                    return Step::Wait;
                }
                if c.frames < 40 {
                    return Step::Wait;
                }
                let first = c.mark as f32;
                set_lang(Lang::En);
                app.json_open = false;
                c.mark = 0;
                check(
                    w <= first + 1.0 && w <= screen * 0.6 + 1.0,
                    format!("panel {w} px, {first} px at first, window {screen} px"),
                )
            }),
        );
        s(
            "compare JSON by structure: one changed value, key order ignored",
            Box::new(|app, c| {
                if c.first() {
                    let other = c.file("outline2.json");
                    let _ = std::fs::write(&other, "{\n  \"items\": [{\"id\": 10}, {\"id\": 11}, {\"id\": 13}],\n  \"name\": \"demo\"\n}\n");
                    app.compare_json_with(other);
                    return Step::Wait;
                }
                let Some(r) = doc(app).json_diff.as_ref() else {
                    return Step::Fail("no comparison".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let got: Vec<(String, Option<String>, Option<String>)> = g
                    .changes
                    .iter()
                    .map(|c| (c.path.clone(), c.old.clone(), c.new.clone()))
                    .collect();
                let err = g.error.clone();
                drop(g);
                app.json_diff.open = false;
                check(
                    got == [(
                        "$.items[2].id".to_string(),
                        Some("12".to_string()),
                        Some("13".to_string()),
                    )],
                    format!("{got:?} {err:?}"),
                )
            }),
        );
        s("open catalog.xml", open_step("catalog.xml"));
        s(
            "XML structure: elements in the side panel, a path, the path at the caret",
            Box::new(|app, c| {
                let at = |s: &str| CATALOG_XML.find(s).unwrap() as u64;
                if c.first() {
                    app.json_open = false;
                    app.toggle_json_panel();
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let Some(t) = doc(app).json.as_ref() else {
                        return Step::Fail("no outline".into());
                    };
                    let keys: Vec<String> = t
                        .nodes
                        .iter()
                        .skip(1)
                        .filter_map(|n| n.child.key.clone())
                        .collect();
                    if keys.len() < 2 {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("keys {keys:?}, error {:?}", t.error))
                        } else {
                            Step::Wait
                        };
                    }
                    if keys != ["item id=\"1\"", "item id=\"2\""] || !t.xml {
                        return Step::Fail(format!("keys {keys:?}"));
                    }
                    c.mark = 1;
                    app.json_goto("/catalog/item[2]/price");
                    return Step::Wait;
                }
                if c.mark == 1 {
                    let sel = doc(app).selection();
                    if sel != (at("<price>12"), at("<price>12") + 17) {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("selection {sel:?}"))
                        } else {
                            Step::Wait
                        };
                    }
                    c.mark = 2;
                    doc(app).set_caret(at(">10<"), false);
                    app.json_path_at_caret();
                    return Step::Wait;
                }
                let path = doc(app)
                    .json
                    .as_ref()
                    .map(|t| t.path.clone())
                    .unwrap_or_default();
                if path != "/catalog/item/price" {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("path {path:?}"))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                app.json_open = false;
                Step::Next
            }),
        );
        s("open events.jsonl", open_step("events.jsonl"));
        s(
            "JSON Lines as a table: a column per key",
            Box::new(|app, c| {
                if c.first() {
                    app.open_jsonl_table();
                    return Step::Wait;
                }
                let d = doc(app);
                if !d.title.ends_with("(table)") || !d.is_ready() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("active tab {:?}", d.title))
                    } else {
                        Step::Wait
                    };
                }
                let (table, ro, temp) = (d.table, d.read_only, d.temporary);
                let t = text(app);
                check(
                    t == "id,msg,user\n1,start,\n2,\"a, b\",ann\n" && table && ro && temp,
                    format!("text {t:?} table {table} read-only {ro} temporary {temp}"),
                )
            }),
        );
        s(
            "close the JSON Lines table",
            Box::new(|app, c| {
                if c.first() {
                    c.copied = vec![doc(app)
                        .path
                        .clone()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()];
                    c.key(Key::W, CTRL);
                    return Step::Wait;
                }
                let temp = PathBuf::from(&c.copied[0]);
                if temp.exists() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("{temp:?} still exists"))
                    } else {
                        Step::Wait
                    };
                }
                c.copied.clear();
                Step::Next
            }),
        );
        s(
            "log fields: the caret's JSON line as key → value rows",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).set_caret(27, false);
                    c.key(Key::L, CTRL_SHIFT);
                    return Step::Wait;
                }
                if !app.fields.open {
                    return Step::Fail("Ctrl+Shift+L did not open the panel".into());
                }
                match app.caret_fields() {
                    Some(crate::app::fields_panel::Parsed::Fields(_, f)) => {
                        let got: Vec<(String, String)> =
                            f.into_iter().map(|f| (f.key, f.value)).collect();
                        let want = [("id", "2"), ("msg", "a, b"), ("user", "ann")]
                            .map(|(k, v)| (k.to_string(), v.to_string()));
                        check(got == want, format!("fields {got:?}"))
                    }
                    _ => Step::Fail("the line was not parsed".into()),
                }
            }),
        );
        s(
            "check JSON: events.jsonl is valid JSON Lines",
            Box::new(|app, c| {
                if c.first() {
                    app.check_json(None);
                    return Step::Wait;
                }
                let Some(r) = doc(app).json_check.as_ref() else {
                    return Step::Fail("no check".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let (lines, n, values, mode) = (
                    g.checked.lines,
                    g.checked.problems.len(),
                    g.checked.values,
                    r.lines,
                );
                drop(g);
                app.json_check.open = false;
                check(
                    mode && lines == 2 && n == 0 && values == 7,
                    format!("lines mode {mode}, {lines} lines, {n} problems, {values} values"),
                )
            }),
        );
        s(
            "JSON fields: every key with its counts",
            Box::new(|app, c| {
                if c.first() {
                    app.json_fields.result = None;
                    app.start_json_fields();
                    return Step::Wait;
                }
                let Some((_, f)) = app.json_fields.result.as_ref() else {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("no fields".into())
                    } else {
                        Step::Wait
                    };
                };
                let got: Vec<(String, u64)> =
                    f.stats.iter().map(|s| (s.path.clone(), s.count)).collect();
                let records = f.records;
                app.json_fields.result = None;
                check(
                    records == 2
                        && got
                            == [
                                ("id".to_string(), 2),
                                ("msg".to_string(), 2),
                                ("user".to_string(), 1),
                            ],
                    format!("{records} records, {got:?}"),
                )
            }),
        );
        s(
            "filter JSON Lines by a field query",
            Box::new(|app, c| {
                if c.first() {
                    app.search.query.pattern = ".user exists and .id > 1".into();
                    app.search.fields = true;
                    app.start_filter();
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return Step::Fail(format!("no filter ({})", app.search.status));
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let (lines, json) = (g.lines.clone(), r.json.is_some());
                drop(g);
                app.search.fields = false;
                if let Some(r) = doc(app).filter.take() {
                    r.cancel.cancel();
                }
                check(
                    lines == [26] && json,
                    format!("lines {lines:?} json {json}"),
                )
            }),
        );
        s(
            "log fields: count a field's values into a table",
            Box::new(|app, c| {
                if c.first() {
                    app.count_field_values("user".into(), bigtext::fields::Syntax::Json);
                    return Step::Wait;
                }
                if c.mark == 1 {
                    let temp = PathBuf::from(&c.copied[0]);
                    if temp.exists() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("{temp:?} still exists"))
                        } else {
                            Step::Wait
                        };
                    }
                    c.copied.clear();
                    c.mark = 0;
                    return Step::Next;
                }
                let d = doc(app);
                if !d.title.starts_with("user") || !d.is_ready() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("active tab {:?}", d.title))
                    } else {
                        Step::Wait
                    };
                }
                let t = text(app);
                if t != "user,lines,percent,first,last\nann,1,100.00,,\n" {
                    return Step::Fail(format!("text {t:?}"));
                }
                c.mark = 1;
                c.copied = vec![doc(app)
                    .path
                    .clone()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()];
                c.key(Key::W, CTRL);
                app.fields.open = false;
                Step::Wait
            }),
        );
        s("open app.logfmt", open_step("app.logfmt"));
        s(
            "logfmt lines as a table",
            Box::new(|app, c| {
                if c.first() {
                    app.open_log_table();
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let d = doc(app);
                    if !d.title.ends_with("(table)") || !d.is_ready() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("active tab {:?}", d.title))
                        } else {
                            Step::Wait
                        };
                    }
                    let t = text(app);
                    if t != "level,msg,code\ninfo,ok,\nerror,bad x,7\n" {
                        return Step::Fail(format!("text {t:?}"));
                    }
                    c.key(Key::W, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                if app.docs.iter().any(|d| d.title == "app.logfmt (table)") {
                    return Step::Wait;
                }
                c.mark = 0;
                Step::Next
            }),
        );
        s("open shop.log", open_step("shop.log"));
        s(
            "a log format of your own is tried on the log as it is typed",
            Box::new(|app, c| {
                const PATTERN: &str = r"^(?P<time>\S+ \S+) \[(?P<thread>[^\]]+)\] (?P<level>\w+)\s+(?P<logger>\S+) - (?P<msg>.*)";
                if c.first() {
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    app.run(&ctx, crate::app::commands::Cmd::LogFormats);
                    app.log_formats.name = "Shop app".into();
                    app.log_formats.pattern = PATTERN.into();
                    return Step::Wait;
                }
                if !app.log_formats.open {
                    return Step::Fail("the window is not open".into());
                }
                match app.log_formats.tried() {
                    None if c.waited() < Duration::from_secs(3) => Step::Wait,
                    Some((3, 3)) => Step::Next,
                    t => Step::Fail(format!("tried: {t:?}")),
                }
            }),
        );
        s(
            "screenshot: log formats",
            shot_step("selftest-log-formats.png"),
        );
        s(
            "the log format is saved, opens the log as a table and serves field queries",
            Box::new(|app, c| {
                match c.mark {
                    0 => {
                        app.save_log_format();
                        let known: Vec<String> = bigtext::logformat::custom_formats()
                            .iter()
                            .map(|f| f.name.clone())
                            .collect();
                        if app.settings.log_formats.len() != 1 || known != ["Shop app"] {
                            return Step::Fail(format!(
                                "saved {:?}, known {known:?}",
                                app.settings.log_formats
                            ));
                        }
                        app.open_log_table();
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let d = doc(app);
                        if d.title != "shop.log (table)" || !d.is_ready() {
                            return if c.waited() > Duration::from_secs(5) {
                                Step::Fail(format!("active tab {:?}", d.title))
                            } else {
                                Step::Wait
                            };
                        }
                        let t = text(app);
                        let want = "time,thread,level,logger,msg\n\
                                    2024-05-01 10:00:00.123,main,INFO,com.shop.App,Started\n\
                                    2024-05-01 10:00:01.456,http-1,WARN,com.shop.Pay,Slow response 1200 ms\n\
                                    2024-05-01 10:00:02.789,http-2,ERROR,com.shop.Pay,Payment failed\n";
                        if t != want {
                            return Step::Fail(format!("text {t:?}"));
                        }
                        c.key(Key::W, CTRL);
                        c.mark = 2;
                        Step::Wait
                    }
                    // Field queries use the columns too.
                    2 => {
                        if app.docs.iter().any(|d| d.title == "shop.log (table)") {
                            return Step::Wait;
                        }
                        if doc(app).title != "shop.log" {
                            return Step::Fail(format!("active tab {:?}", doc(app).title));
                        }
                        app.search.query.pattern =
                            ".level = ERROR and .logger = com.shop.Pay".into();
                        app.search.fields = true;
                        app.start_filter();
                        c.mark = 3;
                        Step::Wait
                    }
                    _ => {
                        let Some(r) = doc(app).filter.as_ref() else {
                            return Step::Fail(format!("no filter ({})", app.search.status));
                        };
                        let g = r.data.lock().unwrap();
                        if !g.done {
                            return Step::Wait;
                        }
                        let n = g.lines.len();
                        drop(g);
                        app.search.fields = false;
                        app.search.query.pattern.clear();
                        if let Some(r) = doc(app).filter.take() {
                            r.cancel.cancel();
                        }
                        // The format goes, so it reads no later step's log.
                        app.settings.log_formats.clear();
                        app.apply_log_formats();
                        app.log_formats = Default::default();
                        c.mark = 0;
                        check(
                            n == 1 && bigtext::logformat::custom_formats().is_empty(),
                            format!("{n} lines ({})", app.search.status),
                        )
                    }
                }
            }),
        );
        s(
            "a note on a line: Ctrl+Shift+F2 bookmarks it and the note is typed in Bookmarks",
            Box::new(|app, c| {
                if c.first() {
                    if doc(app).title != "shop.log" {
                        return Step::Fail(format!("active tab {:?}", doc(app).title));
                    }
                    let ls = text(app).find('\n').map_or(0, |i| i as u64 + 1);
                    let active = app.active;
                    app.docs[active].clear_bookmarks();
                    app.docs[active].set_caret(ls + 5, false);
                    c.key(Key::F2, CTRL_SHIFT);
                    return Step::Wait;
                }
                let ls = text(app).find('\n').map_or(0, |i| i as u64 + 1);
                if c.mark == 0 {
                    if !app.bookmarks.open || doc(app).bookmarks != [ls] {
                        return if c.waited() > Duration::from_secs(3) {
                            let open = app.bookmarks.open;
                            Step::Fail(format!("open {open}, bookmarks {:?}", doc(app).bookmarks))
                        } else {
                            Step::Wait
                        };
                    }
                    // The note has the keyboard: typing goes into it.
                    c.typed("Slow provider");
                    c.mark = 1;
                    return Step::Wait;
                }
                match doc(app).bookmark_notes.get(&ls).map(String::as_str) {
                    Some("Slow provider") => {
                        c.mark = 0;
                        Step::Next
                    }
                    _ if c.waited() < Duration::from_secs(3) => Step::Wait,
                    n => Step::Fail(format!("note {n:?}")),
                }
            }),
        );
        s("screenshot: bookmarks", shot_step("selftest-bookmarks.png"));
        s(
            "a bookmark note moves with its line, goes into the Markdown and the session",
            Box::new(|app, _c| {
                let ls = text(app).find('\n').map_or(0, |i| i as u64 + 1);
                let active = app.active;
                let d = &mut app.docs[active];
                d.set_caret(0, false);
                d.insert_text("# shop\n");
                let at = ls + 7;
                if d.bookmarks != [at]
                    || d.bookmark_notes.get(&at).map(String::as_str) != Some("Slow provider")
                {
                    return Step::Fail(format!("{:?} {:?}", d.bookmarks, d.bookmark_notes));
                }
                let md = app.bookmarks_markdown().map(|m| m.1).unwrap_or_default();
                let want = "## Line 3: Slow provider\n\n```text\n\
                            2024-05-01 10:00:01.456 [http-1] WARN  com.shop.Pay - Slow response 1200 ms\n```\n";
                if !md.starts_with("# Bookmarks in shop.log\n") || !md.ends_with(want) {
                    return Step::Fail(format!("markdown {md:?}"));
                }
                let st = app.test_state_round_trip();
                let notes = st
                    .tabs
                    .iter()
                    .find(|t| t.path.ends_with("shop.log"))
                    .map(|t| t.notes.clone())
                    .unwrap_or_default();
                let d = &mut app.docs[active];
                d.undo();
                let back = (d.bookmarks.clone(), d.is_modified());
                d.clear_bookmarks();
                app.bookmarks.open = false;
                check(
                    notes == [(at, "Slow provider".to_string())] && back == (vec![ls], false),
                    format!("session notes {notes:?}, after undo {back:?}"),
                )
            }),
        );
        s("open before.log", open_step("before.log"));
        s("open after.log", open_step("after.log"));
        s(
            "compare logs: the new, the gone and the changed patterns of two logs",
            Box::new(|app, c| {
                if c.first() {
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    let Some(i) = app.docs.iter().position(|d| d.title == "before.log") else {
                        return Step::Fail("before.log is not open".into());
                    };
                    app.active = i;
                    app.run(&ctx, crate::app::commands::Cmd::CompareLogs);
                    let after = app
                        .docs
                        .iter()
                        .find(|d| d.title == "after.log")
                        .map(|d| d.id);
                    if app.compare_logs.b_doc != after {
                        return Step::Fail(format!(
                            "B {:?}, not after.log",
                            app.compare_logs.b_doc
                        ));
                    }
                    app.start_compare_logs();
                    return Step::Wait;
                }
                use bigtext::log_compare::View;
                let Some(r) = app.compare_logs.result() else {
                    if let Some(e) = app.compare_logs.error() {
                        return Step::Fail(e.to_string());
                    }
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("running {}", app.compare_logs.running()))
                    } else {
                        Step::Wait
                    };
                };
                let new: Vec<(u64, u64)> = r.view(View::New).iter().map(|x| (x.a, x.b)).collect();
                let gone: Vec<(u64, u64)> = r.view(View::Gone).iter().map(|x| (x.a, x.b)).collect();
                // From 0 to 50 % is the biggest change; the requests lost 25 points.
                let changes: Vec<(String, Option<f64>)> = r
                    .view(View::Changes)
                    .iter()
                    .take(2)
                    .map(|x| (x.text.clone(), r.delta(x)))
                    .collect();
                let md = app.compare_logs_markdown().unwrap_or_default();
                check(
                    new == [(0, 2)]
                        && gone == [(1, 0)]
                        && changes
                            == [
                                ("ERROR db timeout after <n> ms".to_string(), Some(50.0)),
                                ("INFO request <n> done in <n> ms".to_string(), Some(-25.0)),
                            ]
                        && md.contains("| | A: before.log | B: after.log | Change |"),
                    format!("new {new:?}, gone {gone:?}, changes {changes:?}, markdown {md:?}"),
                )
            }),
        );
        s(
            "screenshot: compare logs",
            shot_step("selftest-compare-logs.png"),
        );
        s(
            "compare logs: a new pattern's row shows its first line in the log after",
            Box::new(|app, _c| {
                use bigtext::log_compare::View;
                let Some(row) = app
                    .compare_logs
                    .result()
                    .and_then(|r| r.view(View::New).first().map(|x| (*x).clone()))
                else {
                    return Step::Fail("no new pattern".into());
                };
                app.goto_compare_row(&row);
                let d = doc(app);
                let ok = d.title == "after.log" && d.view.caret == 49;
                let got = (d.title.clone(), d.view.caret);
                app.compare_logs.open = false;
                check(ok, format!("{got:?}"))
            }),
        );
        s("open incident.log", open_step("incident.log"));
        s(
            "investigation case: Ctrl+Alt+F2 adds the caret's line, and its note is typed",
            Box::new(|app, c| {
                if c.first() {
                    app.case = Default::default();
                    let ls = INCIDENT_LOG.find('\n').unwrap() as u64 + 1;
                    doc(app).set_caret(ls + 3, false);
                    c.key(Key::F2, CTRL_ALT);
                    return Step::Wait;
                }
                let n = app.case.case.as_ref().map_or(0, |k| k.evidence.len());
                if c.mark == 0 {
                    if !app.case.open || n != 1 {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail(format!(
                                "open {}, {n} lines, {:?}",
                                app.case.open, app.case.error
                            ))
                        } else {
                            Step::Wait
                        };
                    }
                    // The new line's note has the keyboard.
                    c.typed("first timeout");
                    c.mark = 1;
                    return Step::Wait;
                }
                let k = app.case.case.as_ref().unwrap();
                let ev = &k.evidence[0];
                if ev.note != "first timeout" && c.waited() < Duration::from_secs(3) {
                    return Step::Wait;
                }
                c.mark = 0;
                check(
                    ev.note == "first timeout"
                        && ev.line == 2
                        && ev.line_exact
                        && ev.text == "2026-12-08T09:01:02+05:00 ERROR pay timeout order=7"
                        && ev.utc.as_deref() == Some("2026-12-08T04:01:02Z")
                        && k.sources.len() == 1
                        && k.sources[0].path.ends_with("incident.log")
                        && app.case.dirty,
                    format!("{ev:?}, sources {:?}", k.sources),
                )
            }),
        );
        s(
            "investigation case: two selected lines, a title, saved beside the log",
            Box::new(|app, c| {
                let third = INCIDENT_LOG.match_indices('\n').nth(1).unwrap().0 as u64 + 1;
                doc(app).select(third + 4, third + 60);
                let Some(i) = app.add_line_to_case() else {
                    return Step::Fail(format!("{:?}", app.case.error));
                };
                if let Some(k) = app.case.case.as_mut() {
                    k.title = "Payment incident".into();
                }
                let path = c.file("incident.bigtext-case");
                if !app.save_case_to(&path) {
                    return Step::Fail(format!("{:?}", app.case.error));
                }
                let back = bigtext::case::Case::load(&path);
                let ok = back.as_ref().is_ok_and(|k| {
                    k.evidence.len() == 2
                        && k.evidence[1].text
                            == "2026-12-08T09:01:05+05:00 WARN retry order=7\n2026-12-08T09:02:00+05:00 ERROR pay failed order=7"
                        && k.evidence[1].line == 3
                        && k.sources[0].rel.as_deref() == Some("incident.log")
                        && k.title == "Payment incident"
                });
                check(
                    i == 1 && ok && !app.case.dirty,
                    format!("index {i}, {back:?}"),
                )
            }),
        );
        s(
            "screenshot: investigation case",
            shot_step("selftest-case.png"),
        );
        s(
            "investigation case: Check finds the lines moved by a line written above them",
            Box::new(|app, c| {
                if c.first() {
                    // The tab maps the file, which Windows does not let be rewritten.
                    if let Some(id) = app
                        .docs
                        .iter()
                        .find(|d| d.title == "incident.log")
                        .map(|d| d.id)
                    {
                        app.close_tab(id, true);
                    }
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let moved = format!("2026-12-08T08:59:59+05:00 INFO boot\n{INCIDENT_LOG}");
                    if std::fs::write(c.file("incident.log"), moved).is_err() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail("incident.log could not be rewritten".into())
                        } else {
                            Step::Wait
                        };
                    }
                    app.start_case_job(false);
                    c.mark = 1;
                    return Step::Wait;
                }
                use bigtext::case::{EvidenceState, SourceState};
                let Some(r) = app.case.report.clone().filter(|_| !app.case.running()) else {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail(format!(
                            "running {}, {:?}",
                            app.case.running(),
                            app.case.error
                        ))
                    } else {
                        Step::Wait
                    };
                };
                c.mark = 0;
                check(
                    r.sources == [(1, SourceState::Replaced)]
                        && r.evidence == [EvidenceState::Changed, EvidenceState::Changed],
                    format!("{r:?}"),
                )
            }),
        );
        s(
            "investigation case: Find moved lines puts both back where they are now",
            Box::new(|app, c| {
                if c.first() {
                    app.start_case_job(true);
                    return Step::Wait;
                }
                if app.case.running() || app.case.moved.is_none() {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail(format!("{:?}", app.case.error))
                    } else {
                        Step::Wait
                    };
                }
                let k = app.case.case.as_ref().unwrap();
                let lines: Vec<u64> = k.evidence.iter().map(|e| e.line).collect();
                let ok = app.case.report.as_ref().is_some_and(|r| r.all_ok());
                check(
                    app.case.moved == Some(2) && lines == [3, 4] && ok && app.case.dirty,
                    format!(
                        "moved {:?}, lines {lines:?}, {:?}",
                        app.case.moved, app.case.report
                    ),
                )
            }),
        );
        s(
            "investigation case: a line opens its file with the lines selected",
            Box::new(|app, c| {
                if c.first() {
                    app.goto_evidence(1);
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let ev = app.case.case.as_ref().unwrap().evidence[1].clone();
                let d = doc(app);
                check(
                    d.title == "incident.log" && d.selection() == (ev.start, ev.end),
                    format!(
                        "{} {:?}, want {:?}",
                        d.title,
                        d.selection(),
                        (ev.start, ev.end)
                    ),
                )
            }),
        );
        s(
            "investigation case: the report, bookmarks added, the .bigtext-case file opens in the window",
            Box::new(|app, c| {
                if c.first() {
                    let md = app.case_markdown().unwrap_or_default();
                    if !md.starts_with("# Payment incident\n\n## Sources\n")
                        || !md.contains("### 1. incident.log, Line 3 · 2026-12-08T09:01:02+05:00\n\nfirst timeout\n")
                    {
                        return Step::Fail(format!("markdown {md:?}"));
                    }
                    let active = app.active;
                    let d = &mut app.docs[active];
                    d.clear_bookmarks();
                    d.set_bookmark_note(0, "boot");
                    if app.add_bookmarks_to_case() != 1 {
                        return Step::Fail(format!("{:?}", app.case.error));
                    }
                    let path = c.file("incident.bigtext-case");
                    if !app.save_case_to(&path) {
                        return Step::Fail(format!("{:?}", app.case.error));
                    }
                    app.case = Default::default();
                    let tabs = app.docs.len();
                    app.open_path(path);
                    let k = app.case.case.as_ref();
                    let notes: Vec<String> = k
                        .map(|k| k.evidence.iter().map(|e| e.note.clone()).collect())
                        .unwrap_or_default();
                    let ok = app.case.open
                        && !app.case.dirty
                        && app.docs.len() == tabs
                        && notes == ["first timeout", "", "boot"];
                    let active = app.active;
                    app.docs[active].clear_bookmarks();
                    return if ok {
                        Step::Wait
                    } else {
                        Step::Fail(format!("open {}, tabs {} → {}, notes {notes:?}", app.case.open, tabs, app.docs.len()))
                    };
                }
                app.case = Default::default();
                Step::Next
            }),
        );
        s("open traces.jsonl", open_step("traces.jsonl"));
        s(
            "trace waterfall: the traces of an OTLP export, the caret's chosen, each span under its parent",
            Box::new(|app, c| {
                if c.first() {
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    app.traces = Default::default();
                    doc(app).set_caret(0, false);
                    app.run(&ctx, crate::app::commands::Cmd::Traces);
                    return Step::Wait;
                }
                let ready = app.traces.open && !app.traces.running() && app.traces.data.is_some();
                if !ready {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!(
                            "open {}, running {}, {:?}",
                            app.traces.open,
                            app.traces.running(),
                            app.traces.error
                        ))
                    } else {
                        Step::Wait
                    };
                }
                let t = app.traces.traces().unwrap();
                let big = t.find("5b8efff798038103d269b633813fc60c");
                let rows: Vec<String> = app
                    .traces
                    .visible
                    .iter()
                    .map(|r| format!("{}{}", "  ".repeat(r.depth as usize), t.label(&t.spans[r.span])))
                    .collect();
                check(
                    t.traces.len() == 2
                        && t.spans.len() == 5
                        && t.format == Some(bigtext::trace::Format::Otlp)
                        && big.is_some()
                        && app.traces.selected == big
                        && rows
                            == [
                                "checkout: GET /cart",
                                "  checkout: SELECT cart",
                                "  payment: grpc Charge",
                                "    payment: POST /bank",
                            ],
                    format!("{} traces, selected {:?}, rows {rows:?}", t.traces.len(), app.traces.selected),
                )
            }),
        );
        s(
            "screenshot: trace waterfall",
            shot_step("selftest-traces.png"),
        );
        s(
            "status bar: the id chips of a long line stop before the fields on the right (they ran under them)",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).set_caret(0, false);
                    return Step::Wait;
                }
                if c.frames < 6 {
                    return Step::Wait;
                }
                let s = &app.status_seen;
                check(
                    s.left_end <= s.right_start + 0.5 && s.right_fixed_w > 0.0,
                    format!(
                        "left group ends at {}, right group starts at {} (fixed {})",
                        s.left_end, s.right_start, s.right_fixed_w
                    ),
                )
            }),
        );
        s(
            "trace waterfall: ▸ folds a span's children, a click selects the span's id in its record",
            Box::new(|app, _c| {
                let t = app.traces.traces().unwrap();
                let span = |name: &str| {
                    app.traces
                        .visible
                        .iter()
                        .find(|r| t.name(t.spans[r.span].name) == name)
                        .map(|r| r.span)
                };
                let (Some(charge), Some(bank)) = (span("grpc Charge"), span("POST /bank")) else {
                    return Step::Fail("no grpc Charge or POST /bank row".into());
                };
                app.traces.toggle(charge);
                let folded = app.traces.visible.len();
                app.traces.toggle(charge);
                let unfolded = app.traces.visible.len();
                app.goto_trace_span(bank);
                let d = doc(app);
                let (a, b) = d.selection();
                let picked = d
                    .buf
                    .read(a..b)
                    .map(|x| String::from_utf8_lossy(&x).into_owned())
                    .unwrap_or_default();
                check(
                    folded == 3
                        && unfolded == 4
                        && d.title == "traces.jsonl"
                        && picked == "EEE19B7EC3C1B177",
                    format!("folded {folded}, unfolded {unfolded}, {} picked {picked:?}", d.title),
                )
            }),
        );
        s(
            "trace waterfall: the caret's trace id chooses its trace; Filter the log to this trace",
            Box::new(|app, c| {
                if c.first() {
                    let second = TRACES_JSONL.find('\n').unwrap() as u64 + 1;
                    doc(app).set_caret(second + 2, false);
                    app.open_traces();
                    let t = app.traces.traces().unwrap();
                    let mail = t.find("0af7651916cd43dd8448eb211c80319c");
                    let orphan = app.traces.visible.first().is_some_and(|r| r.orphan);
                    if app.traces.running() || app.traces.selected != mail || !orphan {
                        return Step::Fail(format!(
                            "running {}, selected {:?}, want {mail:?}, orphan {orphan}",
                            app.traces.running(),
                            app.traces.selected
                        ));
                    }
                    app.filter_to_trace();
                    return Step::Wait;
                }
                let q = app.search.query.pattern.clone();
                let on = doc(app).filter.is_some();
                if !(on && q == "0af7651916cd43dd8448eb211c80319c")
                    && c.waited() < Duration::from_secs(3)
                {
                    return Step::Wait;
                }
                doc(app).filter = None;
                app.search.open = false;
                app.search.query = Default::default();
                app.traces = Default::default();
                check(
                    on && q == "0af7651916cd43dd8448eb211c80319c",
                    format!("filter {on}, query {q:?}"),
                )
            }),
        );
        s("open access.log", open_step("access.log"));
        s(
            "filter a web server log by its columns with a field query",
            Box::new(|app, c| {
                if c.first() {
                    app.search.query.pattern = ".status = 502 and .time >= 10:01".into();
                    app.search.fields = true;
                    app.start_filter();
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return Step::Fail(format!("no filter ({})", app.search.status));
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let n = g.lines.len();
                drop(g);
                app.search.fields = false;
                if let Some(r) = doc(app).filter.take() {
                    r.cancel.cancel();
                }
                // 502 on every seventh line from the fourth; from 10:01 on, 17 of them.
                check(n == 17, format!("{n} lines ({})", app.search.status))
            }),
        );
        s(
            "web log report: top URLs, 5xx per minute, slowest requests",
            Box::new(|app, c| {
                if c.first() {
                    app.log_report.tab = crate::app::log_report::Tab::Minutes;
                    app.open_log_report();
                    return Step::Wait;
                }
                let Some(r) = doc(app).log_report.as_ref() else {
                    return Step::Fail("no report".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return if c.waited() > Duration::from_secs(10) {
                        Step::Fail("still running".into())
                    } else {
                        Step::Wait
                    };
                }
                if let Some(e) = &g.error {
                    return Step::Fail(e.clone());
                }
                let (Some(r), Some(f)) = (g.r.as_ref(), g.format.as_ref()) else {
                    return Step::Fail("no result".into());
                };
                let urls: Vec<(&str, u64)> = r
                    .urls
                    .iter()
                    .map(|u| (u.url.as_str(), u.requests))
                    .collect();
                let minutes: Vec<(String, u64, u64)> = r
                    .minutes
                    .iter()
                    .map(|m| (m.label(), m.requests, m.server_errors))
                    .collect();
                let slow = r.slow.first().map(|s| (s.line, s.secs, s.url.clone()));
                check(
                f.kind == bigtext::logformat::Kind::Access && r.requests == 180 && r.server_errors == 26 && urls == [("/", 60), ("/api/items", 60), ("/login", 60)] && minutes.len() == 3 && minutes[0] == ("2024-05-01 10:00".into(), 60, 9) && slow == Some((100, 4.25, "/".into())),
                format!("{:?} {} requests, {} 5xx, urls {urls:?}, minutes {minutes:?}, slowest {slow:?}", f.kind, r.requests, r.server_errors),
            )
            }),
        );
        s(
            "screenshot: the web log report",
            shot_step("selftest-weblog.png"),
        );
        s(
            "a URL of the report filters its requests",
            Box::new(|app, c| {
                if c.first() {
                    app.filter_by_url("/");
                    return Step::Wait;
                }
                let Some(r) = doc(app).filter.as_ref() else {
                    return Step::Fail("no filter".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let n = g.lines.len();
                drop(g);
                if let Some(r) = doc(app).filter.take() {
                    r.cancel.cancel();
                }
                check(n == 60, format!("{n} lines"))
            }),
        );
        s(
            "the slowest requests open as a table",
            Box::new(|app, c| {
                if c.first() {
                    app.report_csv(crate::app::log_report::Tab::Slow, false);
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let d = doc(app);
                    if d.title != "Slowest requests (access.log)" || !d.is_ready() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("active tab {:?}", d.title))
                        } else {
                            Step::Wait
                        };
                    }
                    let t = text(app);
                    if !t.starts_with("seconds,time,status,method,url,client,line\n4.250,2024-05-01 10:01:39,200,GET,/,10.0.0.0,100\n") {
                    return Step::Fail(format!("text {:?}", &t[..t.len().min(200)]));
                }
                    c.key(Key::W, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                if app
                    .docs
                    .iter()
                    .any(|d| d.title == "Slowest requests (access.log)")
                {
                    return Step::Wait;
                }
                c.mark = 0;
                app.log_report.open = false;
                Step::Next
            }),
        );
        s(
            "an access log as a table: a column per field",
            Box::new(|app, c| {
                if c.first() {
                    app.open_log_table();
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let d = doc(app);
                    if d.title != "access.log (table)" || !d.is_ready() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("active tab {:?}", d.title))
                        } else {
                            Step::Wait
                        };
                    }
                    let t = text(app);
                    if !t.starts_with("client,ident,user,time,method,url,protocol,status,bytes,referer,user_agent,request_time\n10.0.0.0,-,-,2024-05-01T10:00:00+05:00,GET,/,HTTP/1.1,200,100,-,curl/8.0,0.010\n") || t.lines().count() != 181 {
                    return Step::Fail(format!("text {:?}", &t[..t.len().min(300)]));
                }
                    c.key(Key::W, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                if app.docs.iter().any(|d| d.title == "access.log (table)") {
                    return Step::Wait;
                }
                c.mark = 0;
                Step::Next
            }),
        );
        s("open broken.csv", open_step("broken.csv"));
        s(
            "check table rows: a short row and text in a number column",
            Box::new(|app, c| {
                use bigtext::csv_check::Kind;
                if c.first() {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if doc(app).table_state.dialect.is_none() {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail("no dialect".into())
                        } else {
                            Step::Wait
                        };
                    }
                    app.problems.numeric = "2".into();
                    app.check_rows();
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some(r) = doc(app).problems.as_ref() else {
                    return Step::Fail("no check".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let kinds: Vec<Kind> = g.checked.problems.iter().map(|p| p.kind).collect();
                let starts: Vec<u64> = g.checked.problems.iter().map(|p| p.start).collect();
                drop(g);
                c.mark = 0;
                app.problems.open = false;
                app.problems.numeric.clear();
                check(
                    kinds == [Kind::Fields { got: 1, want: 2 }, Kind::NotNumber { col: 1 }]
                        && starts == [11, 13],
                    format!("{kinds:?} at {starts:?}"),
                )
            }),
        );
        s("open excel.csv", open_step("excel.csv"));
        s(
            "a table after Excel's sep=; line and a comment, with its header",
            Box::new(|app, c| {
                let st = &doc(app).table_state;
                let Some(d) = st.dialect else {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail("no dialect".into())
                    } else {
                        Step::Wait
                    };
                };
                check(
                    d.delim == b';' && st.skip == 2 && st.header && d.start == 17,
                    format!(
                        "delim {:?} skip {} header {} start {}",
                        d.delim as char, st.skip, st.header, d.start
                    ),
                )
            }),
        );
        s("open numbers.csv", open_step("numbers.csv"));
        s(
            "a table of numbers has no header row",
            Box::new(|app, c| {
                let st = &doc(app).table_state;
                if st.dialect.is_none() {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail("no dialect".into())
                    } else {
                        Step::Wait
                    };
                }
                check(
                    !st.header && st.skip == 0,
                    format!("header {} skip {}", st.header, st.skip),
                )
            }),
        );
        s("open sales.csv", open_step("sales.csv"));
        s(
            "table: hide a column from the view, freeze the first one",
            Box::new(|app, c| {
                use crate::view::table_view::TableAction;
                if c.first() {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if doc(app).table_state.header_cells.len() != 2 {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail(format!(
                                "header cells {:?}",
                                doc(app).table_state.header_cells
                            ))
                        } else {
                            Step::Wait
                        };
                    }
                    app.on_table_action(TableAction::Hide { cols: vec![1] });
                    app.on_table_action(TableAction::Freeze { upto: 1 });
                    c.mark = 1;
                    return Step::Wait;
                }
                let len = doc(app).buf.len();
                let st = &doc(app).table_state;
                let cells: Vec<usize> = st.header_cells.iter().map(|h| h.0).collect();
                let ok = cells == [0] && st.frozen == 1 && len == 41;
                let got = format!("cells {cells:?} frozen {} len {len}", st.frozen);
                let st = &mut doc(app).table_state;
                st.hidden.clear();
                st.frozen = 0;
                c.mark = 0;
                check(ok, got)
            }),
        );
        s(
            "CSV: group rows by a column and sum another",
            Box::new(|app, c| {
                if c.first() {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if doc(app).table_state.dialect.is_none() {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail("no dialect".into())
                        } else {
                            Step::Wait
                        };
                    }
                    app.on_table_action(crate::view::table_view::TableAction::GroupBy { col: 0 });
                    let names = app
                        .csv
                        .group
                        .as_ref()
                        .map(|g| g.names.clone())
                        .unwrap_or_default();
                    if names != vec!["city".to_string(), "qty".to_string()] {
                        return Step::Fail(format!("column names {names:?}"));
                    }
                    app.csv.group = None;
                    app.start_group_by(0, Some(1));
                    c.mark = 1;
                    return Step::Wait;
                }
                let Some((_, g)) = app.csv.groups.as_ref() else {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail("no groups".into())
                    } else {
                        Step::Wait
                    };
                };
                let got: Vec<(String, u64, f64)> = g
                    .groups
                    .iter()
                    .map(|x| (x.key.clone(), x.rows, x.sum))
                    .collect();
                c.mark = 0;
                let ok = got
                    == vec![
                        ("Tashkent".to_string(), 2, 10.0),
                        ("Bukhara".to_string(), 1, 5.0),
                    ];
                app.csv.groups = None;
                check(ok, format!("groups {got:?}"))
            }),
        );
        s(
            "pivot a table: cities as rows, quantities as columns",
            Box::new(|app, c| {
                use bigtext::csv_pivot::{Agg, Bucket, PivotSpec};
                if c.first() {
                    app.start_pivot(PivotSpec {
                        rows: 0,
                        cols: 1,
                        value: None,
                        agg: Agg::Count,
                        bucket: Bucket::AsIs,
                        header: true,
                    });
                    return Step::Wait;
                }
                let d = doc(app);
                if c.mark == 0 {
                    if !d.title.starts_with("Pivot of") || !d.is_ready() {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("active tab {:?}", d.title))
                        } else {
                            Step::Wait
                        };
                    }
                    let t = text(app);
                    if t != "city,3,5,7,total\nTashkent,1,0,1,2\nBukhara,0,1,0,1\n" {
                        return Step::Fail(format!("text {t:?}"));
                    }
                    c.key(Key::W, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                if app.docs.iter().any(|d| d.title.starts_with("Pivot of")) {
                    return Step::Wait;
                }
                if let Some(i) = app.docs.iter().position(|d| d.title == "sales.csv") {
                    app.active = i;
                }
                c.mark = 0;
                Step::Next
            }),
        );
        s(
            "chart a column: text values counted; a bar opens the conditions for it",
            Box::new(|app, c| {
                use bigtext::csv_chart::ChartKind;
                if c.first() {
                    app.start_column_chart(0);
                    return Step::Wait;
                }
                let Some(r) = doc(app).chart.as_ref() else {
                    return Step::Fail("no chart".into());
                };
                let g = r.data.lock().unwrap();
                if !g.done {
                    return Step::Wait;
                }
                let bars: Vec<(String, u64)> = g
                    .chart
                    .as_ref()
                    .map(|c| c.bars.iter().map(|b| (b.label.clone(), b.count)).collect())
                    .unwrap_or_default();
                let kind = g.chart.as_ref().map(|c| c.kind);
                drop(g);
                app.chart_bar_clicked(0);
                let conds = app
                    .csv
                    .conds
                    .take()
                    .map(|d| {
                        d.conds
                            .iter()
                            .map(|c| (c.col, c.value.clone()))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                app.chart.open = false;
                let want = vec![("Tashkent".to_string(), 2), ("Bukhara".to_string(), 1)];
                check(
                    kind == Some(ChartKind::Text)
                        && bars == want
                        && conds == [(0, "Tashkent".to_string())],
                    format!("{kind:?} {bars:?} {conds:?}"),
                )
            }),
        );
        s(
            "add a column from an expression, then undo it",
            Box::new(|app, c| {
                const SALES: &str = "city,qty\nTashkent,3\nBukhara,5\nTashkent,7\n";
                if c.first() {
                    app.ask_rewrite(bigtext::csv::Rewrite::Derive {
                        name: "double".into(),
                        expr: "{qty} * 2".into(),
                        names: vec!["city".into(), "qty".into()],
                        header: true,
                    });
                    return Step::Wait;
                }
                if doc(app).save_job.is_some() {
                    return Step::Wait;
                }
                let t = text(app);
                if c.mark == 0 {
                    if t != "city,qty,double\nTashkent,3,6\nBukhara,5,10\nTashkent,7,14\n" {
                        return if c.waited() > Duration::from_secs(5) {
                            Step::Fail(format!("text {t:?}"))
                        } else {
                            Step::Wait
                        };
                    }
                    c.key(Key::Z, CTRL);
                    c.mark = 1;
                    return Step::Wait;
                }
                c.mark = 0;
                check(t == SALES, format!("after undo {t:?}"))
            }),
        );
        s("open cities.csv", open_step("cities.csv"));
        s(
            "join two tables by a key into a new table",
            Box::new(|app, c| {
                let id_of = |app: &BigTextApp, name: &str| {
                    app.docs.iter().find(|d| d.title == name).map(|d| d.id)
                };
                if c.first() {
                    return Step::Wait;
                }
                match c.mark {
                    0 => {
                        let ready = app
                            .docs
                            .iter()
                            .filter(|d| {
                                (d.title == "sales.csv" || d.title == "cities.csv")
                                    && d.table_state.dialect.is_some()
                            })
                            .count()
                            == 2;
                        if !ready {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail("the tables are not ready".into())
                            } else {
                                Step::Wait
                            };
                        }
                        let (Some(left), Some(right)) =
                            (id_of(app, "sales.csv"), id_of(app, "cities.csv"))
                        else {
                            return Step::Fail("no tabs".into());
                        };
                        app.start_join(crate::app::join_tables::JoinDialog {
                            left,
                            right,
                            left_key: 0,
                            right_key: 0,
                            inner: false,
                        });
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let d = doc(app);
                        if !d.title.starts_with("sales.csv + cities.csv") || !d.is_ready() {
                            return if c.waited() > Duration::from_secs(5) {
                                Step::Fail(format!("active tab {:?}", d.title))
                            } else {
                                Step::Wait
                            };
                        }
                        let t = text(app);
                        if t != "city,qty,country\nTashkent,3,UZ\nBukhara,5,UZ\nTashkent,7,UZ\n" {
                            return Step::Fail(format!("text {t:?}"));
                        }
                        c.key(Key::W, CTRL);
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        if app.docs.iter().any(|d| d.title.starts_with("sales.csv + ")) {
                            return Step::Wait;
                        }
                        if let Some(i) = app.docs.iter().position(|d| d.title == "sales.csv") {
                            app.active = i;
                        }
                        c.mark = 0;
                        Step::Next
                    }
                }
            }),
        );
        s(
            "CSV: export the table as Markdown and as an Excel workbook",
            Box::new(|app, c| {
                use bigtext::table_export::Format;
                let (md, xlsx) = (c.file("sales.md"), c.file("sales.xlsx"));
                if c.first() {
                    app.export_table_to(None, Format::Markdown, md.clone());
                    app.export_table_to(None, Format::Xlsx, xlsx.clone());
                    return Step::Wait;
                }
                if !app.tasks.is_empty() || !xlsx.exists() || !md.exists() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("{} tasks running", app.tasks.len()))
                    } else {
                        Step::Wait
                    };
                }
                let text = std::fs::read_to_string(&md).unwrap_or_default();
                let sheet = std::fs::File::open(&xlsx)
                    .ok()
                    .and_then(|f| zip::ZipArchive::new(f).ok())
                    .and_then(|mut z| {
                        let mut s = String::new();
                        std::io::Read::read_to_string(
                            &mut z.by_name("xl/worksheets/sheet1.xml").ok()?,
                            &mut s,
                        )
                        .ok()?;
                        Some(s)
                    });
                let ok = text == "| city | qty |\n| --- | --- |\n| Tashkent | 3 |\n| Bukhara | 5 |\n| Tashkent | 7 |\n" && sheet.as_deref().is_some_and(|s| s.contains(r#"<c r="B4"><v>7</v></c>"#));
                check(ok, format!("markdown {text:?}, sheet {sheet:?}"))
            }),
        );
        s(
            "CSV: rows meeting several conditions open as a new table",
            Box::new(|app, c| {
                use bigtext::csv::{Cond, CondOp};
                if c.first() {
                    app.start_conditions(vec![
                        Cond {
                            col: 0,
                            op: CondOp::Equals,
                            value: "tashkent".into(),
                        },
                        Cond {
                            col: 1,
                            op: CondOp::Greater,
                            value: "4".into(),
                        },
                    ]);
                    return Step::Wait;
                }
                let d = doc(app);
                if !d.title.ends_with("(filtered)") || !d.is_ready() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("active tab {:?}", d.title))
                    } else {
                        Step::Wait
                    };
                }
                let table = d.table;
                let t = text(app);
                c.key(Key::W, CTRL);
                check(
                    t == "city,qty\nTashkent,7\n" && table,
                    format!("text {t:?} table {table}"),
                )
            }),
        );
        s(
            "Ctrl+Tab goes back to the tab used before",
            Box::new(|app, c| {
                if c.first() {
                    c.copied = vec![doc(app).id.to_string()];
                    app.open_path(c.file("levels.log"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    c.mark = 1;
                    c.key(Key::Tab, CTRL);
                    return Step::Wait;
                }
                let want: u64 = c.copied[0].parse().unwrap_or(0);
                let open = app.switcher.is_some();
                if doc(app).id != want || open {
                    let title = doc(app).title.clone();
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("active {title:?}, switcher open {open}"))
                    } else {
                        Step::Wait
                    };
                }
                c.mark = 0;
                c.copied.clear();
                Step::Next
            }),
        );
        s("open tab1.txt", open_step("tab1.txt"));
        s("open tab2.txt", open_step("tab2.txt"));
        s("open tab3.txt", open_step("tab3.txt"));
        s(
            "close tabs to the right, pin a tab, move a tab",
            Box::new(|app, _c| {
                let title_at = |app: &BigTextApp, i: usize| {
                    app.docs.get(i).map(|d| d.title.clone()).unwrap_or_default()
                };
                let Some(t1) = app
                    .docs
                    .iter()
                    .find(|d| d.title == "tab1.txt")
                    .map(|d| d.id)
                else {
                    return Step::Fail("tab1 not open".into());
                };
                app.close_to_right(t1);
                let left: Vec<String> = app
                    .docs
                    .iter()
                    .map(|d| d.title.clone())
                    .filter(|t| t.starts_with("tab") && t.ends_with(".txt"))
                    .collect();
                if left != vec!["tab1.txt".to_string()] {
                    return Step::Fail(format!("after closing to the right: {left:?}"));
                }
                app.toggle_pin(t1);
                if title_at(app, 0) != "tab1.txt" || !app.docs[0].pinned {
                    return Step::Fail(format!(
                        "pinned tab is at {:?}",
                        app.docs.iter().position(|d| d.id == t1)
                    ));
                }
                // A pinned tab cannot move among the unpinned ones; unpinned, it can.
                let last = app.docs.len() - 1;
                app.move_tab(0, last);
                if title_at(app, 0) != "tab1.txt" {
                    return Step::Fail("a pinned tab moved out of the pinned group".into());
                }
                app.toggle_pin(t1);
                app.move_tab(0, last);
                check(
                    title_at(app, last) == "tab1.txt" && !app.docs[last].pinned,
                    format!("last tab {:?}", title_at(app, last)),
                )
            }),
        );
        s("levels.log for the session", open_step("levels.log"));
        s(
            "Ctrl+Shift+C copies file:line",
            Box::new(|app, c| {
                let line = |n: usize| {
                    LEVELS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    c.copied.clear();
                    doc(app).set_caret(line(2) + 3, false);
                    c.key(Key::C, CTRL_SHIFT);
                    return Step::Wait;
                }
                let got = c.copied.last().cloned().unwrap_or_default();
                if got.is_empty() {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail("nothing copied".into())
                    } else {
                        Step::Wait
                    };
                }
                check(
                    got.ends_with("levels.log:3")
                        && std::path::Path::new(got.trim_end_matches(":3")).exists(),
                    format!("copied {got:?}"),
                )
            }),
        );
        s(
            "a session brings back a closed file at its place, pinned, with its filter",
            Box::new(|app, c| {
                use crate::app::sessions;
                use bigtext::loglevel::{Level, Levels};
                let line = |n: usize| {
                    LEVELS_LOG
                        .split_inclusive('\n')
                        .take(n)
                        .map(str::len)
                        .sum::<usize>() as u64
                };
                if c.first() {
                    app.filter_levels(Levels::only(Level::Error));
                    doc(app).set_caret(line(4), false);
                    let id = doc(app).id;
                    if !doc(app).pinned {
                        app.toggle_pin(id);
                    }
                    let text = sessions::serialize(&app.current_session());
                    c.copied = vec![text];
                    // Close it (unpinned first, as a user would), then open the session.
                    app.toggle_pin(id);
                    app.test_close(id);
                    if app.docs.iter().any(|d| d.title == "levels.log") {
                        return Step::Fail("levels.log did not close".into());
                    }
                    app.apply_session(sessions::parse(&c.copied[0]));
                    return Step::Wait;
                }
                let Some(d) = app.docs.iter().find(|d| d.title == "levels.log") else {
                    return Step::Fail("levels.log not reopened".into());
                };
                let done = d.filter.as_ref().is_some_and(|f| !f.is_running());
                if !d.is_ready() || !done {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!(
                            "ready {} filter {}",
                            d.is_ready(),
                            d.filter.is_some()
                        ))
                    } else {
                        Step::Wait
                    };
                }
                let ok = d.pinned
                    && d.view.caret == line(4)
                    && d.filter.as_ref().and_then(|f| f.levels) == Some(Levels::only(Level::Error))
                    && app.docs[0].title == "levels.log";
                let got = format!(
                    "pinned {} caret {} levels {:?} first tab {:?}",
                    d.pinned,
                    d.view.caret,
                    d.filter.as_ref().and_then(|f| f.levels),
                    app.docs[0].title
                );
                let id = d.id;
                app.toggle_pin(id);
                c.copied.clear();
                check(ok, got)
            }),
        );
        s(
            "settings export and import (highlights, saved searches, keys)",
            Box::new(|app, c| {
                use crate::app::commands::Cmd;
                let file = c.file("my.settings");
                let q = bigtext::search::Query {
                    pattern: "TIMEOUT".into(),
                    case_sensitive: true,
                    ..Default::default()
                };
                app.settings.marks.push(crate::app::marks::Mark {
                    query: q.clone(),
                    color: 3,
                    enabled: true,
                });
                app.settings
                    .saved
                    .push(crate::app::saved_searches::SavedSearch {
                        name: "Timeouts".into(),
                        query: q.clone(),
                        invert: false,
                        column: None,
                    });
                app.keymap.changed.insert(Cmd::GotoTime, None);
                if let Err(e) = app.export_settings_to(&file) {
                    return Step::Fail(e);
                }
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                if text.contains("tab=") || text.contains("recent=") {
                    return Step::Fail(format!("files leaked into the settings: {text}"));
                }
                app.settings.marks.retain(|m| m.query != q);
                app.settings.saved.clear();
                app.keymap.changed.clear();
                if let Err(e) = app.import_settings_from(&file, None) {
                    return Step::Fail(e);
                }
                let ok = app
                    .settings
                    .marks
                    .iter()
                    .any(|m| m.query == q && m.color == 3)
                    && app.settings.saved.iter().any(|s| s.name == "Timeouts")
                    && app.keymap.get(Cmd::GotoTime).is_none();
                app.settings.marks.retain(|m| m.query != q);
                app.settings.saved.clear();
                app.keymap.changed.clear();
                check(ok, format!("settings file: {text}"))
            }),
        );
        s(
            "open a .gz file: unpacked copy, read-only",
            open_step("packed.log.gz"),
        );
        s(
            "unpacked copy content; closing the tab deletes the copy",
            Box::new(|app, c| {
                if c.first() {
                    let d = doc(app);
                    let temp = d.path.clone().unwrap_or_default();
                    let ok = d.read_only
                        && d.unpacked_from
                            .as_ref()
                            .is_some_and(|p| p.ends_with("packed.log.gz"))
                        && temp.exists()
                        && d.title == "packed.log.gz";
                    let state = format!(
                        "read-only {} from {:?} temp {temp:?}",
                        d.read_only, d.unpacked_from
                    );
                    let t = text(app);
                    if !ok || t != "packed line 1\npacked line 2\n" {
                        return Step::Fail(format!("{state} text {t:?}"));
                    }
                    c.copied = vec![temp.to_string_lossy().into_owned()];
                    c.key(Key::W, CTRL);
                    return Step::Wait;
                }
                let temp = PathBuf::from(&c.copied[0]);
                if temp.exists() {
                    return if c.waited() > Duration::from_secs(5) {
                        Step::Fail(format!("{temp:?} still exists"))
                    } else {
                        Step::Wait
                    };
                }
                c.copied.clear();
                Step::Next
            }),
        );
        s("open read-only file", open_step("ro.txt"));
        s(
            "read-only file blocks edits",
            Box::new(|app, c| {
                if c.first() {
                    if !doc(app).read_only {
                        return Step::Fail("read-only attribute not detected".into());
                    }
                    c.typed("Z");
                    return Step::Wait;
                }
                check(
                    text(app) == "read only content\n" && !doc(app).is_modified(),
                    "edit went through",
                )
            }),
        );
        s(
            "right click in a read-only file: nothing that changes the text",
            parts(vec![
                Box::new(|app, c| {
                    doc(app).select(0, 4);
                    let p = pos(app, 0, 2.0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    for l in [
                        "Cut",
                        "Paste",
                        "Delete",
                        "Convert the selection",
                        "Sort lines",
                    ] {
                        ensure(!menu_enabled(app, l), format!("{l} is on"))?;
                    }
                    ensure(menu_enabled(app, "Copy"), "Copy is greyed out")?;
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
                Box::new(|app, c| {
                    let p = gutter_pos(app, 0);
                    c.right_click(p);
                    Ok(())
                }),
                Box::new(|app, c| {
                    for l in ["Cut lines", "Paste", "Delete lines", "Duplicate line"] {
                        ensure(!menu_enabled(app, l), format!("{l} is on"))?;
                    }
                    ensure(menu_enabled(app, "Copy lines"), "Copy lines is greyed out")?;
                    c.key(Key::Escape, NONE);
                    Ok(())
                }),
                Box::new(|app, _| {
                    doc(app).set_caret(0, false);
                    Ok(())
                }),
            ]),
        );
        s(
            "saving over a read-only file fails cleanly",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).read_only = false;
                    c.typed("Z");
                    c.key(Key::S, CTRL);
                    return Step::Wait;
                }
                let d = doc(app);
                if d.save_job.is_some() || !d.is_ready() {
                    return Step::Wait;
                }
                let err = app.test_error();
                let disk = std::fs::read_to_string(c.file("ro.txt")).unwrap_or_default();
                let kept = text(app).starts_with('Z') && doc(app).is_modified();
                app.test_dismiss();
                check(
                    err.is_some() && disk == "read only content\n" && kept,
                    format!("error {err:?} disk {disk:?} edits kept {kept}"),
                )
            }),
        );
        s("open growing log", open_step("grow.log"));
        s(
            "appended file shows a change banner",
            Box::new(|app, c| {
                if c.first() {
                    let mut f = std::fs::OpenOptions::new()
                        .append(true)
                        .open(c.file("grow.log"))
                        .unwrap();
                    let _ = f.write_all(b"line 3\n");
                    return Step::Wait;
                }
                match &doc(app).banner {
                    Some(Banner::ChangedOnDisk {
                        grown: true,
                        deleted: false,
                    }) => Step::Next,
                    _ => Step::Wait,
                }
            }),
        );
        s(
            "follow mode tails appended lines",
            Box::new(|app, c| {
                if c.first() {
                    let d = doc(app);
                    d.banner = None;
                    d.follow = true;
                    let mut f = std::fs::OpenOptions::new()
                        .append(true)
                        .open(c.file("grow.log"))
                        .unwrap();
                    let _ = f.write_all(b"line 4\nline 5\n");
                    return Step::Wait;
                }
                let d = doc(app);
                let want = "line 1\nline 2\nline 3\nline 4\nline 5\n".len() as u64;
                if d.is_ready() && d.buf.len() == want && d.view.caret == want {
                    return Step::Next;
                }
                Step::Wait
            }),
        );
        s("open file to be moved", open_step("move.txt"));
        s(
            "moved file shows a banner, text stays readable",
            Box::new(|app, c| {
                if c.first() {
                    if let Err(e) = std::fs::rename(c.file("move.txt"), c.file("moved.txt")) {
                        return Step::Fail(format!("rename refused: {e}"));
                    }
                    return Step::Wait;
                }
                match &doc(app).banner {
                    Some(Banner::ChangedOnDisk { deleted: true, .. }) => {
                        check(text(app) == "will be moved\n", "text lost")
                    }
                    _ => Step::Wait,
                }
            }),
        );
        s("open file to be deleted", open_step("delete.txt"));
        s(
            "deleting an open file: refused or banner, never a crash",
            Box::new(|app, c| {
                if c.first() {
                    c.mark = std::fs::remove_file(c.file("delete.txt")).is_ok() as u64;
                    return Step::Wait;
                }
                if c.mark == 0 {
                    return check(text(app) == "will be deleted\n", "text lost");
                }
                match &doc(app).banner {
                    Some(Banner::ChangedOnDisk { deleted: true, .. }) => {
                        check(text(app) == "will be deleted\n", "text lost")
                    }
                    _ => Step::Wait,
                }
            }),
        );
        s("open path longer than 260 characters", open_step("long"));
        s(
            "edit + save on the long path",
            Box::new(|app, c| {
                if c.first() {
                    c.key(Key::Home, CTRL);
                    c.typed("L");
                    c.key(Key::S, CTRL);
                    return Step::Wait;
                }
                let d = doc(app);
                if d.save_job.is_some() || !d.is_ready() || d.is_modified() {
                    if app.test_error().is_some() {
                        return Step::Fail(app.test_error().unwrap_or_default());
                    }
                    return Step::Wait;
                }
                let p = PathBuf::from(
                    std::fs::read_to_string(c.file("long-path.txt")).unwrap_or_default(),
                );
                let disk = std::fs::read_to_string(&p).unwrap_or_default();
                check(
                    disk == "Llong path file\n",
                    format!("disk {disk:?} (path len {})", p.as_os_str().len()),
                )
            }),
        );
        s("open Unicode path", open_step("unicode"));
        s(
            "Unicode path content",
            Box::new(|app, _| check(text(app) == "unicode path works\n", "wrong content")),
        );
        s(
            "chunked read path (forced, as for network drives)",
            Box::new(|app, c| {
                if c.first() {
                    std::env::set_var("BIGTEXT_FORCE_CHUNKED", "1");
                    app.open_path(c.file("chunk.txt"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                std::env::remove_var("BIGTEXT_FORCE_CHUNKED");
                let d = doc(app);
                let kind = d.buf.source.kind_name();
                let (lines, _) = d.buf.line_count();
                check(
                    kind == "chunked" && lines == 10_001,
                    format!("backing {kind}, lines {lines}"),
                )
            }),
        );
        s(
            "UNC path (\\\\localhost\\share) opens with chunked reads",
            Box::new(|app, c| {
                if c.first() {
                    let local = c.file("chunk.txt");
                    let s = local.to_string_lossy().replace('/', "\\");
                    let drive = s.chars().next().unwrap_or('C');
                    let unc = PathBuf::from(format!(r"\\localhost\{drive}$\{}", &s[3..]));
                    if std::fs::metadata(&unc).is_err() {
                        return Step::Skip("administrative share not accessible".into());
                    }
                    app.open_path(unc);
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let d = doc(app);
                check(
                    d.buf.source.kind_name() == "chunked",
                    format!("backing {}", d.buf.source.kind_name()),
                )
            }),
        );
        for (name, lines) in [
            ("empty.txt", 1u64),
            ("no-newline.txt", 2),
            ("cr-only.txt", 5),
            ("bom-middle.txt", 4),
            ("utf16.txt", 3),
            ("cp1251.txt", 3),
        ] {
            s(
                Box::leak(format!("special file {name}").into_boxed_str()),
                Box::new(move |app, c| {
                    if c.first() {
                        app.open_path(c.file(name));
                        return Step::Wait;
                    }
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    let (n, exact) = doc(app).buf.line_count();
                    let t = text(app);
                    let content_ok = match name {
                        "utf16.txt" => t.contains("Привет UTF-16"),
                        "cp1251.txt" => t.contains("французских"),
                        "cr-only.txt" => doc(app).buf.codec.nl == bigtext::encoding::NlByte::Cr,
                        _ => true,
                    };
                    check(
                        n == lines && exact && content_ok,
                        format!(
                            "lines {n} (exact {exact}), content ok {content_ok}, encoding {}",
                            doc(app).buf.codec.enc.name()
                        ),
                    )
                }),
            );
        }
        s(
            "per file: a table's delimiter, header and dragged width come back after closing",
            Box::new({
                let mut width = 0.0f32;
                move |app, c| {
                    if c.first() {
                        app.open_path(c.file("semi.txt"));
                        return Step::Wait;
                    }
                    match c.mark {
                        0 => {
                            if !wait_ready(app) {
                                return Step::Wait;
                            }
                            // A .txt file: the table is turned on by hand.
                            c.key(Key::T, CTRL);
                            c.mark = 1;
                            Step::Wait
                        }
                        1 => {
                            if doc(app).table_state.header_cells.is_empty() {
                                return if c.waited() > Duration::from_secs(3) {
                                    Step::Fail("no table".into())
                                } else {
                                    Step::Wait
                                };
                            }
                            if doc(app).table_state.dialect.map(|d| d.delim) != Some(b';') {
                                return Step::Fail("not detected as ;".into());
                            }
                            let st = &mut doc(app).table_state;
                            st.set_delim(b',');
                            st.header = false;
                            c.mark = 2;
                            Step::Wait
                        }
                        2 => {
                            let Some(&(_, r)) = doc(app).table_state.header_cells.first() else {
                                return Step::Wait;
                            };
                            if c.waited() < Duration::from_millis(500) {
                                return Step::Wait;
                            }
                            let y = r.center().y;
                            c.drag(Pos2::new(r.right(), y), Pos2::new(r.right() + 60.0, y));
                            c.mark = 3;
                            Step::Wait
                        }
                        3 => {
                            let st = &doc(app).table_state;
                            if !st.fixed.first().copied().unwrap_or(false) {
                                return if c.waited() > Duration::from_secs(3) {
                                    Step::Fail(format!("not dragged: {:?}", st.widths))
                                } else {
                                    Step::Wait
                                };
                            }
                            c.mark = 4;
                            let w = st.widths[0];
                            let id = doc(app).id;
                            width = w;
                            app.test_close(id);
                            app.open_path(c.file("semi.txt"));
                            Step::Wait
                        }
                        _ => {
                            if !wait_ready(app) || doc(app).table_state.header_cells.is_empty() {
                                return if c.waited() > Duration::from_secs(5) {
                                    Step::Fail("not reopened as a table".into())
                                } else {
                                    Step::Wait
                                };
                            }
                            let d = doc(app);
                            let st = &d.table_state;
                            let got = format!(
                                "table {} delim {:?} header {} widths {:?} (dragged to {width})",
                                d.table,
                                st.dialect.map(|x| x.delim as char),
                                st.header,
                                st.widths
                            );
                            let ok = d.table
                                && st.dialect.map(|x| x.delim) == Some(b',')
                                && !st.header
                                && st.fixed.first() == Some(&true)
                                && (st.widths[0] - width).abs() < 0.5;
                            let id = d.id;
                            app.test_close(id);
                            app.file_opts.clear();
                            c.mark = 0;
                            check(ok, got)
                        }
                    }
                }
            }),
        );
        s(
            "per file: a chosen encoding is remembered until Auto-detect (forget)",
            Box::new(|app, c| {
                use bigtext::encoding::Encoding;
                if c.first() {
                    app.open_path(c.file("cp1251.txt"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let d = doc(app);
                let (id, enc, forced) = (d.id, d.buf.codec.enc, d.forced_enc);
                match c.mark {
                    0 => {
                        app.test_reopen_with(Some(Encoding::Latin1));
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if enc != Encoding::Latin1 {
                            return Step::Fail(format!("reopened as {}", enc.name()));
                        }
                        app.test_close(id);
                        app.open_path(c.file("cp1251.txt"));
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        if (enc, forced) != (Encoding::Latin1, Some(Encoding::Latin1)) {
                            return Step::Fail(format!(
                                "opened again as {} ({forced:?})",
                                enc.name()
                            ));
                        }
                        app.test_reopen_with(None);
                        c.mark = 3;
                        Step::Wait
                    }
                    _ => {
                        app.test_close(id);
                        let kept = app.file_opts.len();
                        c.mark = 0;
                        check(
                            enc == Encoding::Windows1251 && forced.is_none() && kept == 0,
                            format!("{} ({forced:?}), {kept} remembered", enc.name()),
                        )
                    }
                }
            }),
        );
        s(
            "status bar: fields are chosen and kept in the settings; a click sets the line ending",
            Box::new(|app, c| {
                use crate::app::status_bar::{StatusAct, StatusFields};
                use bigtext::encoding::LineEnding;
                if c.first() {
                    app.open_path(c.file("ws.txt"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                // Every field on for a frame, so all of them are drawn.
                let flipped = StatusFields {
                    offset: false,
                    kind: true,
                    index_time: true,
                    path: true,
                    ..StatusFields::default()
                };
                if c.mark == 0 {
                    app.status_act(&ctx, StatusAct::Fields(flipped));
                    c.mark = 1;
                    return Step::Wait;
                }
                let back = app.test_state_round_trip().status;
                app.status_act(&ctx, StatusAct::Eol(Some(LineEnding::Lf)));
                let eol = doc(app).eol_on_save;
                app.status_act(&ctx, StatusAct::Eol(None));
                app.settings.status = StatusFields::default();
                c.mark = 0;
                check(
                    back == Some(flipped) && eol == Some(LineEnding::Lf),
                    format!("read back {back:?}, line ending on save {eol:?}"),
                )
            }),
        );
        s(
            "screen readers: the text view's rows and caret line, and an announcement",
            Box::new(|app, c| {
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                if c.first() {
                    ctx.enable_accesskit();
                    app.open_path(c.file("semi.txt"));
                    return Step::Wait;
                }
                let said = doc(app).view.a11y_last.clone().unwrap_or_default();
                if !wait_ready(app) || !said.contains("id;note") {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("exposed {said:?}"))
                    } else {
                        Step::Wait
                    };
                }
                let heard = app.announcement.clone();
                ctx.disable_accesskit();
                let id = doc(app).id;
                app.test_close(id);
                check(
                    said.contains("first: id;note")
                        && said.contains("Ln 1, Col 1")
                        && heard.as_deref() == Some("Opened semi.txt"),
                    format!("exposed {said:?}, announced {heard:?}"),
                )
            }),
        );
        s(
            "toolbars: View → Toolbar shows the bar, Semicolon on the CSV toolbar splits there, a narrow window puts the rest into », the CSV toolbar is under the tabs and goes with the table",
            Box::new({
                let mut size = egui::Vec2::ZERO;
                let mut wide = 0usize;
                let mut table = 0u64;
                let mut tabs_top = 0.0f32;
                move |app, c| {
                    use crate::app::commands::Cmd;
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    let late = |c: &Ctx, what: String| {
                        if c.mark_time.elapsed() > Duration::from_secs(3) {
                            Step::Fail(what)
                        } else {
                            Step::Wait
                        }
                    };
                    let panel = |ctx: &egui::Context, id: &str| {
                        egui::PanelState::load(ctx, egui::Id::new(id)).map(|p| p.outer_rect)
                    };
                    let next = |c: &mut Ctx, mark: u64| {
                        c.mark = mark;
                        c.mark_time = Instant::now();
                        Step::Wait
                    };
                    if c.first() {
                        c.mark_time = Instant::now();
                        app.run(&ctx, Cmd::Toolbar);
                        app.open_path(c.file("semi.txt"));
                        return Step::Wait;
                    }
                    let step = 'step: {
                        match c.mark {
                            0 => {
                                if !wait_ready(app) {
                                    break 'step Step::Wait;
                                }
                                // A .txt file: the table is turned on by hand, then split at
                                // commas.
                                c.key(Key::T, CTRL);
                                next(c, 1)
                            }
                            1 => {
                                if doc(app).table_state.dialect.is_none() {
                                    break 'step late(c, "no table".into());
                                }
                                doc(app).table_state.set_delim(b',');
                                table = doc(app).id;
                                next(c, 2)
                            }
                            2 => {
                                let main = bar_buttons(&ctx, "toolbar");
                                let csv = bar_buttons(&ctx, "csvbar");
                                // Text, then Comma, Semicolon…
                                if !app.settings.toolbar || main.is_empty() || csv.len() < 3 {
                                    let on = app.settings.toolbar;
                                    let what = format!(
                                        "toolbar {on} with {} buttons, CSV toolbar {} buttons",
                                        main.len(),
                                        csv.len()
                                    );
                                    break 'step late(c, what);
                                }
                                wide = csv.len();
                                c.click(csv[2].center(), NONE);
                                next(c, 3)
                            }
                            3 => {
                                let delim = doc(app).table_state.dialect.map(|d| d.delim);
                                if delim != Some(b';') {
                                    let got = delim.map(char::from);
                                    let what = format!("delimiter {got:?} after Semicolon");
                                    break 'step late(c, what);
                                }
                                size = ctx.content_rect().size();
                                let narrow = egui::vec2(360.0, size.y);
                                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(narrow));
                                next(c, 4)
                            }
                            4 => {
                                let csv = bar_buttons(&ctx, "csvbar");
                                let width = ctx.content_rect().width();
                                if csv.is_empty() || csv.len() >= wide {
                                    let n = csv.len();
                                    let what = format!("{n} of {wide} buttons at width {width}");
                                    break 'step late(c, what);
                                }
                                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                                next(c, 5)
                            }
                            5 => {
                                // The CSV toolbar is under the tab bar.
                                if c.mark_time.elapsed() < Duration::from_millis(300) {
                                    break 'step Step::Wait;
                                }
                                let (Some(tabs), Some(bar)) =
                                    (panel(&ctx, "tabs"), panel(&ctx, "csvbar"))
                                else {
                                    break 'step late(c, "no tab bar or CSV toolbar".into());
                                };
                                if bar.top() < tabs.bottom() - 0.5 {
                                    let (b, t) = (bar.top(), tabs.bottom());
                                    let what = format!("CSV toolbar at {b}, the tab bar ends at {t}");
                                    break 'step late(c, what);
                                }
                                tabs_top = tabs.top();
                                app.open_path(c.file("ws.txt"));
                                next(c, 6)
                            }
                            _ => {
                                // A text tab beside the table: the bar goes with the table, and
                                // the tabs stay where they were.
                                if !wait_ready(app) || doc(app).table {
                                    break 'step late(c, "ws.txt not opened as text".into());
                                }
                                if c.mark_time.elapsed() < Duration::from_millis(300) {
                                    break 'step Step::Wait;
                                }
                                let now = panel(&ctx, "tabs").map_or(0.0, |r| r.top());
                                let over = bar_buttons(&ctx, "csvbar").len();
                                if (now - tabs_top).abs() > 0.5 || (!app.settings.csv_bar && over > 0) {
                                    let what = format!(
                                        "tabs moved from {tabs_top} to {now}, {over} CSV toolbar buttons over text"
                                    );
                                    break 'step late(c, what);
                                }
                                Step::Next
                            }
                        }
                    };
                    // Also after a failure, so the next steps get the window as it was.
                    if matches!(step, Step::Next | Step::Fail(_)) {
                        if size != egui::Vec2::ZERO {
                            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                        }
                        if app.settings.toolbar {
                            app.run(&ctx, Cmd::Toolbar);
                        }
                        for id in [table, app.active_doc().map_or(0, |d| d.id)] {
                            if id != 0 && app.docs.iter().any(|d| d.id == id) {
                                app.test_close(id);
                            }
                        }
                        app.file_opts.clear();
                        c.mark = 0;
                    }
                    step
                }
            }),
        );
        s(
            "line numbers off and zen mode give the text more room; Esc leaves zen",
            Box::new({
                let mut before = egui::Rect::NOTHING;
                let mut narrow = egui::Rect::NOTHING;
                move |app, c| {
                    use crate::app::commands::Cmd;
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    if c.first() {
                        app.open_path(c.file("ws.txt"));
                        return Step::Wait;
                    }
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    let rect = doc(app).view.text_rect.unwrap_or(egui::Rect::NOTHING);
                    match c.mark {
                        0 => {
                            doc(app).view.anchor = doc(app).view.caret;
                            before = rect;
                            app.run(&ctx, Cmd::LineNumbers);
                            c.mark = 1;
                            Step::Wait
                        }
                        1 => {
                            narrow = rect;
                            app.run(&ctx, Cmd::Zen);
                            c.mark = 2;
                            Step::Wait
                        }
                        2 => {
                            if rect.height() <= narrow.height() {
                                return if c.waited() > Duration::from_secs(2) {
                                    Step::Fail(format!(
                                        "zen did not grow the text: {narrow:?} → {rect:?}"
                                    ))
                                } else {
                                    Step::Wait
                                };
                            }
                            c.key(Key::Escape, NONE);
                            c.mark = 3;
                            Step::Wait
                        }
                        _ => {
                            if app.settings.zen {
                                return if c.waited() > Duration::from_secs(2) {
                                    Step::Fail("Esc did not leave zen mode".into())
                                } else {
                                    Step::Wait
                                };
                            }
                            app.run(&ctx, Cmd::LineNumbers);
                            c.mark = 0;
                            check(
                                narrow.left() < before.left() && app.settings.show_gutter,
                                format!(
                                    "text from x {} to {} without line numbers",
                                    before.left(),
                                    narrow.left()
                                ),
                            )
                        }
                    }
                }
            }),
        );
        s(
            "wrap at 20 columns keeps rows that wide; at 400 the rows scroll sideways",
            Box::new({
                let mut bottom = 0.0f32;
                move |app, c| {
                    use crate::view::text_view::{layout_rows, wrap_cols};
                    if c.first() {
                        app.open_path(c.file("wide.txt"));
                        return Step::Wait;
                    }
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    let widths = |app: &mut BigTextApp| {
                        let d = doc(app);
                        layout_rows(&d.buf, 0, 6, wrap_cols(&d.view))
                            .map(|r| r.iter().map(|r| r.end - r.start).collect::<Vec<u64>>())
                            .unwrap_or_default()
                    };
                    let rect = doc(app).view.text_rect.unwrap_or(egui::Rect::NOTHING);
                    match c.mark {
                        0 => {
                            app.settings.wrap_column = Some(20);
                            app.settings.ruler = Some(10);
                            doc(app).view.wrap = true;
                            c.mark = 1;
                            Step::Wait
                        }
                        1 => {
                            let w = widths(app);
                            if w.len() < 6 || w.iter().any(|&n| n > 20) {
                                return Step::Fail(format!("rows at 20 columns: {w:?}"));
                            }
                            bottom = rect.bottom();
                            app.settings.wrap_column = Some(400);
                            c.mark = 2;
                            Step::Wait
                        }
                        _ => {
                            let w = widths(app);
                            let got =
                                format!("rows {w:?}, text bottom {bottom} → {}", rect.bottom());
                            app.settings.wrap_column = None;
                            app.settings.ruler = None;
                            doc(app).view.wrap = false;
                            c.mark = 0;
                            // One row per line, and the horizontal scrollbar takes room again.
                            check(w.first() == Some(&300) && rect.bottom() < bottom, got)
                        }
                    }
                }
            }),
        );
        s(
            "logs in step: go to this time in all tabs, then link by line and by time with a skew",
            Box::new(|app, c| {
                use crate::app::status_bar::StatusAct;
                use crate::app::time_link::LinkMode;
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                if c.first() {
                    app.open_path(c.file("step-b.log"));
                    app.open_path(c.file("step-a.log"));
                    return Step::Wait;
                }
                let pos =
                    |app: &BigTextApp, name: &str| app.docs.iter().position(|d| d.title == name);
                let (Some(ia), Some(ib)) = (pos(app, "step-a.log"), pos(app, "step-b.log")) else {
                    return Step::Fail("logs not open".into());
                };
                if !app.docs[ia].is_ready()
                    || !app.docs[ib].is_ready()
                    || !app.docs[ia].buf.index.is_done()
                    || !app.docs[ib].buf.index.is_done()
                {
                    return Step::Wait;
                }
                let start = |app: &BigTextApp, i: usize, line: u64| {
                    app.docs[i]
                        .buf
                        .line_start(line)
                        .map(|x| x.0)
                        .unwrap_or(u64::MAX)
                };
                let b_id = app.docs[ib].id;
                match c.mark {
                    0 => {
                        // a's line 150 is 10:02:30, which is b's line 60.
                        app.active = ia;
                        let at = start(app, ia, 150);
                        app.docs[ia].set_caret(at, false);
                        app.time_all_tabs();
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let want = start(app, ib, 60);
                        if app.docs[ib].view.caret != want {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail(format!(
                                    "b's caret {} instead of {want}",
                                    app.docs[ib].view.caret
                                ))
                            } else {
                                Step::Wait
                            };
                        }
                        if app.docs[ib].time_mark.map(|m| m.1) != Some(want) {
                            return Step::Fail("no ◆ mark".into());
                        }
                        app.link_with(b_id, LinkMode::Line);
                        let top = start(app, ia, 100);
                        app.docs[ia].view.top = top;
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        let want = start(app, ib, 100);
                        if app.docs[ib].view.top != want {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail(format!(
                                    "by line: b's top {} instead of {want}",
                                    app.docs[ib].view.top
                                ))
                            } else {
                                Step::Wait
                            };
                        }
                        // a's line 200 is 10:03:20, b's line 110; ten seconds of skew make it 120.
                        app.link_with(b_id, LinkMode::Time);
                        app.status_act(&ctx, StatusAct::Skew(10_000));
                        let top = start(app, ia, 200);
                        app.docs[ia].view.top = top;
                        c.mark = 3;
                        Step::Wait
                    }
                    _ => {
                        let want = start(app, ib, 120);
                        let got = app.docs[ib].view.top;
                        if got != want && c.waited() < Duration::from_secs(3) {
                            return Step::Wait;
                        }
                        // Commands would go to the left log: the right one's menu only copies.
                        if c.mark == 3 {
                            let Some(r) = app.docs[ib].view.text_rect else {
                                return Step::Fail("b has not been shown".into());
                            };
                            c.right_click(r.left_top() + egui::vec2(20.0, 20.0));
                            c.mark = 4;
                            return Step::Wait;
                        }
                        let menu = menu_labels(app);
                        if c.mark == 4 {
                            if menu != ["Copy", "Select all"] {
                                return Step::Fail(format!("b's right-click menu: {menu:?}"));
                            }
                            app.docs[ia].select(0, 4);
                            app.docs[ia].view.scroll_to_caret = false;
                            c.key(Key::Escape, NONE);
                            c.mark = 5;
                            return Step::Wait;
                        }
                        if !menu.is_empty() || app.docs[ia].selection() != (0, 4) {
                            return Step::Fail(format!(
                                "after Esc, the menu or a's selection: {menu:?}, {:?}",
                                app.docs[ia].selection()
                            ));
                        }
                        app.unlink();
                        let (a_id, b_id) = (app.docs[ia].id, app.docs[ib].id);
                        app.test_close(a_id);
                        app.test_close(b_id);
                        c.mark = 0;
                        check(
                            got == want,
                            format!("by time with skew: b's top {got} instead of {want}"),
                        )
                    }
                }
            }),
        );
        s(
            "right click: a filter that waits for the time range stays a text filter",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("term.json"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                match c.mark {
                    0 => {
                        app.apply_range("10:00:00".into(), "11:00:00".into());
                        // `.level`, which typed in the find bar would be a field query.
                        doc(app).select(7, 13);
                        let p = pos(app, 0, 9.0);
                        c.right_click(p);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        c.mark = 2;
                        match menu_click(app, c, "Filter by this text") {
                            Ok(()) => Step::Wait,
                            Err(e) => Step::Fail(e),
                        }
                    }
                    _ => {
                        let Some(f) = &doc(app).filter else {
                            return Step::Wait;
                        };
                        let fields = f.json.is_some();
                        let id = doc(app).id;
                        app.apply_range(String::new(), String::new());
                        app.search.open = false;
                        app.search.query = Default::default();
                        app.test_close(id);
                        check(!fields, "it became a field query")
                    }
                }
            }),
        );
        s(
            "JSON path at the caret in the status bar; a part jumps to its parent",
            Box::new(|app, c| {
                use crate::app::status_bar::StatusAct;
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                if c.first() {
                    app.open_path(c.file("outline.json"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let path = |app: &mut BigTextApp| {
                    let d = doc(app);
                    d.json_crumb
                        .as_ref()
                        .filter(|j| j.caret == d.view.caret && !j.steps.is_empty())
                        .map(|j| (j.path(), j.version, j.steps.first().map(|x| x.1)))
                };
                match c.mark {
                    0 => {
                        let at = OUTLINE_JSON.find("12").unwrap() as u64;
                        doc(app).set_caret(at, false);
                        c.mark = 1;
                        Step::Wait
                    }
                    _ => {
                        let Some((p, version, items)) = path(app) else {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail("no path".into())
                            } else {
                                Step::Wait
                            };
                        };
                        app.status_act(
                            &ctx,
                            StatusAct::JsonGoto {
                                version,
                                off: items.unwrap_or(0),
                            },
                        );
                        let caret = doc(app).view.caret;
                        c.mark = 0;
                        check(
                            p == "$.items[2].id"
                                && caret == OUTLINE_JSON.find("\"items\"").unwrap() as u64,
                            format!("path {p}, caret {caret}"),
                        )
                    }
                }
            }),
        );
        s(
            "JSON path deep in a 9 MB file, from checkpoints",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("big.json"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let d = doc(app);
                    let len = d.buf.len();
                    d.set_caret(len - 40, false);
                    c.mark = 1;
                    return Step::Wait;
                }
                let d = doc(app);
                let got = d
                    .json_crumb
                    .as_ref()
                    .filter(|j| j.caret == d.view.caret && !j.steps.is_empty())
                    .map(|j| j.path());
                match got {
                    Some(p) => {
                        let id = d.id;
                        app.test_close(id);
                        c.mark = 0;
                        check(p == "$.rows[119999].name", p)
                    }
                    None if c.waited() > Duration::from_secs(10) => Step::Fail("no path".into()),
                    None => Step::Wait,
                }
            }),
        );
        s(
            "fold the object at the caret, step over it, fold all at level 1, unfold all",
            Box::new(|app, c| {
                use crate::app::commands::Cmd;
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                if c.first() {
                    app.open_path(c.file("fold.json"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let line = |app: &mut BigTextApp, n: u64| {
                    doc(app).buf.line_start(n).map(|x| x.0).unwrap_or(u64::MAX)
                };
                let shown = |app: &mut BigTextApp| {
                    let d = doc(app);
                    crate::view::text_view::layout_rows_folded(&d.buf, 0, 8, None, &d.view.folds)
                        .map(|r| {
                            r.iter()
                                .map(|r| d.buf.line_of(r.start).0)
                                .collect::<Vec<u64>>()
                        })
                        .unwrap_or_default()
                };
                match c.mark {
                    0 => {
                        // In "x": 1, inside "a".
                        let at = line(app, 2) + 5;
                        doc(app).set_caret(at, false);
                        app.run(&ctx, Cmd::Fold);
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        if doc(app).view.folds.is_empty() {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail("not folded".into())
                            } else {
                                Step::Wait
                            };
                        }
                        let rows = shown(app);
                        let f = doc(app).view.folds[0];
                        if rows[..4] != [0, 1, 4, 5]
                            || f.lines != 2
                            || doc(app).view.caret != line(app, 1)
                        {
                            return Step::Fail(format!(
                                "rows {rows:?}, fold {f:?}, caret {}",
                                doc(app).view.caret
                            ));
                        }
                        // Down from the folded line lands on its closing line.
                        c.key(Key::ArrowDown, NONE);
                        c.mark = 2;
                        Step::Wait
                    }
                    2 => {
                        let d = doc(app);
                        let caret_line = d.buf.line_of(d.view.caret).0;
                        if caret_line != 4 {
                            return if c.waited() > Duration::from_secs(2) {
                                Step::Fail(format!("Down went to line {caret_line}"))
                            } else {
                                Step::Wait
                            };
                        }
                        let top = line(app, 0);
                        doc(app).set_caret(top, false);
                        app.run(&ctx, Cmd::FoldAll1);
                        c.mark = 3;
                        Step::Wait
                    }
                    _ => {
                        if doc(app).view.folds.len() != 2 {
                            return if c.waited() > Duration::from_secs(3) {
                                Step::Fail(format!(
                                    "{} folds at level 1",
                                    doc(app).view.folds.len()
                                ))
                            } else {
                                Step::Wait
                            };
                        }
                        let rows = shown(app);
                        app.run(&ctx, Cmd::UnfoldAll);
                        let left = doc(app).view.folds.len();
                        let id = doc(app).id;
                        app.test_close(id);
                        c.mark = 0;
                        check(
                            rows[..5] == [0, 1, 4, 5, 9] && left == 0,
                            format!("rows {rows:?}, {left} folds left"),
                        )
                    }
                }
            }),
        );
        s(
            "run command: sort replaces the selection, then opens in a new tab",
            Box::new(|app, c| {
                use crate::app::run_command::{RunInput, RunOutput};
                if c.first() {
                    app.open_path(c.file("sort-me.txt"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                let lines = |app: &mut BigTextApp| {
                    text(app)
                        .lines()
                        .map(|l| l.trim_end().to_string())
                        .collect::<Vec<String>>()
                };
                match c.mark {
                    0 => {
                        let len = doc(app).buf.len();
                        doc(app).select(0, len);
                        app.run_cmd.command = "sort".into();
                        app.run_cmd.input = RunInput::Selection;
                        app.run_cmd.output = RunOutput::Replace;
                        app.start_command();
                        c.mark = 1;
                        Step::Wait
                    }
                    1 => {
                        let got = lines(app);
                        if got != ["apple", "banana", "cherry"] {
                            return if c.waited() > Duration::from_secs(5) {
                                Step::Fail(format!("{got:?} {:?}", app.test_error()))
                            } else {
                                Step::Wait
                            };
                        }
                        app.run_cmd.output = RunOutput::NewTab;
                        app.run_cmd.input = RunInput::Document;
                        // Plain sort: Windows' and GNU's take different switches, and either may come first.
                        app.run_cmd.command = "sort".into();
                        app.start_command();
                        c.mark = 2;
                        Step::Wait
                    }
                    _ => {
                        if !doc(app).temporary || !wait_ready(app) {
                            return if c.waited() > Duration::from_secs(5) {
                                Step::Fail(format!("no new tab ({:?})", app.test_error()))
                            } else {
                                Step::Wait
                            };
                        }
                        let got = lines(app);
                        let temporary = doc(app).temporary;
                        let id = doc(app).id;
                        app.test_close(id);
                        if let Some(d) = app
                            .docs
                            .iter()
                            .find(|d| d.title == "sort-me.txt")
                            .map(|d| d.id)
                        {
                            app.test_close(d);
                        }
                        c.mark = 0;
                        check(
                            got == ["apple", "banana", "cherry"]
                                && temporary
                                && app
                                    .run_cmd
                                    .history
                                    .first()
                                    .is_some_and(|h| h.starts_with("sort")),
                            format!("{got:?}"),
                        )
                    }
                }
            }),
        );
        s(
            "a big .gz opens while it unpacks and ends up whole",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("live.log.gz"));
                    return Step::Wait;
                }
                let want = (0..400_000u64)
                    .map(|i| 36 + i.to_string().len() as u64)
                    .sum::<u64>();
                let d = doc(app);
                let whole = d.is_ready()
                    && d.growing.is_none()
                    && !d.reloading
                    && d.buf.len() == want
                    && d.buf.index.is_done();
                if !whole {
                    return if c.waited() > Duration::from_secs(20) {
                        Step::Fail(format!(
                            "{} of {want} bytes, growing {}",
                            d.buf.len(),
                            d.growing.is_some()
                        ))
                    } else {
                        Step::Wait
                    };
                }
                let (lines, exact) = d.buf.line_count();
                let last = d
                    .buf
                    .line_start(399_999)
                    .and_then(|(ls, _)| d.buf.read(ls..d.buf.len()))
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                let ok = d.read_only
                    && d.temporary
                    && lines == 400_001
                    && exact
                    && last == "2024-05-01 10:00:00 INFO live line 399999\n";
                let got = format!(
                    "{lines} lines (exact {exact}), last {last:?}, read-only {}",
                    d.read_only
                );
                let id = d.id;
                app.test_close(id);
                check(ok, got)
            }),
        );
        s(
            "typing into an empty file",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("empty.txt"));
                    c.push(vec![], NONE);
                    c.typed("abc");
                    c.key(Key::Enter, NONE);
                    return Step::Wait;
                }
                let t = text(app);
                check(t == "abc\n" || t == "abc\r\n", format!("{t:?}"))
            }),
        );
        s(
            "binary file offers hex view",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("nul.bin"));
                    return Step::Wait;
                }
                if !wait_ready(app) {
                    return Step::Wait;
                }
                check(
                    doc(app).looks_binary && doc(app).banner == Some(Banner::Binary),
                    "binary not detected",
                )
            }),
        );
        s(
            "hex view: --hex opens a file in it, Shift+arrows select, Ctrl+C copies hex, Ctrl+A all",
            Box::new(|app, c| {
                if c.first() {
                    app.apply_start(crate::app::StartOptions {
                        files: vec![(c.file("hex.bin"), None)],
                        hex: true,
                        ..Default::default()
                    });
                    return Step::Wait;
                }
                if c.mark == 0 {
                    // Not wait_ready: the hex view paints no text rows.
                    if !doc(app).is_ready() {
                        return Step::Wait;
                    }
                    if !doc(app).hex {
                        return Step::Fail("not in the hex view".into());
                    }
                    c.mark = 1;
                    c.copied.clear();
                    c.push(vec![], NONE);
                    for _ in 0..3 {
                        c.key(Key::ArrowRight, SHIFT);
                    }
                    c.event(Event::Copy, CTRL);
                    return Step::Wait;
                }
                let Some(got) = c.copied.last().cloned() else {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!("nothing copied (mark {})", c.mark))
                    } else {
                        Step::Wait
                    };
                };
                if c.mark == 1 {
                    let d = doc(app);
                    if got != "4D 5A 00 01" || (d.view.anchor, d.view.caret) != (0, 3) {
                        return Step::Fail(format!(
                            "copied {got:?}, selection {}..={}",
                            d.view.anchor, d.view.caret
                        ));
                    }
                    c.mark = 2;
                    c.copied.clear();
                    c.key(Key::A, CTRL);
                    c.event(Event::Copy, CTRL);
                    return Step::Wait;
                }
                let lines: Vec<&str> = got.lines().collect();
                check(
                    lines.len() == 17
                        && lines[0] == "4D 5A 00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D"
                        && lines[16] == "FE FF",
                    format!("{} lines, first {:?}", lines.len(), lines.first()),
                )
            }),
        );
        s(
            "hex view: a selection of a few bytes",
            Box::new(|app, c| {
                if c.first() {
                    let d = doc(app);
                    d.view.anchor = 0x12;
                    d.view.caret = 0x2B;
                    return Step::Wait;
                }
                Step::Next
            }),
        );
        s(
            "screenshot: hex selection",
            shot_step("selftest-hex-select.png"),
        );
        s(
            "large copy (6 MB) runs on a worker",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("big.txt"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    c.mark = 1;
                    c.copied.clear();
                    c.key(Key::A, CTRL);
                    c.event(Event::Copy, CTRL);
                    return Step::Wait;
                }
                let want = doc(app).buf.len() as usize;
                match c.copied.last() {
                    Some(s) if s.len() == want => Step::Next,
                    Some(s) => Step::Fail(format!("copied {} of {want} bytes", s.len())),
                    None => Step::Wait,
                }
            }),
        );
        s("themes: high contrast, colour-blind-safe colours and the interface scale are applied and kept", Box::new(|app, c| {
            use crate::app::commands::Cmd;
            use crate::app::theme::Theme;
            use crate::view::highlight::Kind;
            use egui::Color32;
            let Some(ctx) = app.test_ctx() else { return Step::Fail("no context".into()) };
            if c.mark == 0 {
                app.run(&ctx, Cmd::Theme(Theme::HighContrastDark));
                app.run(&ctx, Cmd::ColourBlind);
                app.run(&ctx, Cmd::Scale(150));
                c.mark = 1;
                return Step::Wait;
            }
            if c.waited() < Duration::from_millis(200) {
                return Step::Wait;
            }
            let v = ctx.style_of(egui::Theme::Dark).visuals.clone();
            let zoom = ctx.zoom_factor();
            let error = crate::view::highlight::color(Kind::Error, true);
            let st = app.test_state_round_trip();
            let got = format!("panel {:?} text {:?} zoom {zoom} error {error:?} saved {:?} {:?} {:?} {:?}", v.panel_fill, v.override_text_color, st.theme, st.cvd, st.scale, st.dark);
            let ok = v.panel_fill == Color32::BLACK
                && v.override_text_color == Some(Color32::WHITE)
                && (zoom - 1.5).abs() < 1e-3
                && error != Color32::from_rgb(240, 90, 90)
                && (st.theme, st.cvd, st.scale, st.dark) == (Some(Theme::HighContrastDark), Some(true), Some(150), Some(true));
            // Back to the stock look.
            app.run(&ctx, Cmd::Theme(Theme::Dark));
            app.run(&ctx, Cmd::ColourBlind);
            app.run(&ctx, Cmd::Scale(100));
            c.mark = 0;
            check(ok && crate::view::highlight::color(Kind::Error, true) == Color32::from_rgb(240, 90, 90), got)
        }));
        s("themes: \"Same as the system\" shows the system's mode and is saved; a chosen theme ends it", Box::new(|app, c| {
            use crate::app::commands::Cmd;
            use crate::app::theme::Theme;
            let Some(ctx) = app.test_ctx() else { return Step::Fail("no context".into()) };
            if c.mark == 0 {
                app.run(&ctx, Cmd::SystemTheme);
                c.mark = 1;
                return Step::Wait;
            }
            if c.waited() < Duration::from_millis(200) {
                return Step::Wait;
            }
            // Windows and macOS say; without an answer (and no Linux desktop asked here) light.
            let expect = if ctx.system_theme() == Some(egui::Theme::Dark) { Theme::Dark } else { Theme::Light };
            let shown_dark = ctx.global_style().visuals.dark_mode;
            let st = app.test_state_round_trip();
            let following = app.settings.theme_system && app.settings.theme == expect && shown_dark == expect.is_dark() && app.is_on(Cmd::SystemTheme) && !app.is_on(Cmd::Theme(expect)) && (st.theme_system, st.theme, st.dark) == (Some(true), None, Some(expect.is_dark()));
            let got = format!("system {:?} shown dark {shown_dark} settings {:?}/{} saved {:?} {:?} {:?}", ctx.system_theme(), app.settings.theme, app.settings.theme_system, st.theme_system, st.theme, st.dark);
            app.run(&ctx, Cmd::Theme(Theme::Dark));
            let st = app.test_state_round_trip();
            let ended = !app.settings.theme_system && (st.theme_system, st.theme) == (None, Some(Theme::Dark)) && ctx.options(|o| o.theme_preference) == egui::ThemePreference::Dark && app.is_on(Cmd::Theme(Theme::Dark));
            c.mark = 0;
            check(following && ended, format!("{got}; after Dark: {:?} {:?} {:?}", st.theme_system, st.theme, ctx.options(|o| o.theme_preference)))
        }));
        s(
            "many tabs: forty files open",
            Box::new(|app, c| {
                if c.first() {
                    c.copied = vec![app.active.to_string()];
                    for i in 0..40 {
                        let p = c.file(&format!("tab-{i:02}-many-tabs.log"));
                        if let Err(e) = std::fs::write(&p, "a line\n") {
                            return Step::Fail(format!("{}: {e}", p.display()));
                        }
                        app.open_path(p);
                    }
                    return Step::Wait;
                }
                let n = app
                    .docs
                    .iter()
                    .filter(|d| d.title.ends_with("-many-tabs.log") && d.is_ready())
                    .count();
                if n == 40 && c.frames > 5 {
                    Step::Next
                } else if c.waited() > Duration::from_secs(10) {
                    Step::Fail(format!("{n} of 40 tabs open"))
                } else {
                    Step::Wait
                }
            }),
        );
        s("screenshot: many tabs", shot_step("selftest-tabs.png"));
        s(
            "many tabs: the newest tab is scrolled into view, and the first one when Ctrl+1 picks it (the bar stayed where it was)",
            Box::new(|app, c| {
                let title = app
                    .docs
                    .get(app.active)
                    .map(|d| d.title.clone())
                    .unwrap_or_default();
                let seen = app.tab_bar_seen.active_in_view;
                if c.mark == 0 {
                    if title != "tab-39-many-tabs.log" || !seen {
                        return if c.waited() > Duration::from_secs(3) {
                            Step::Fail(format!("active {title:?}, in view {seen}"))
                        } else {
                            Step::Wait
                        };
                    }
                    c.mark = 1;
                    c.mark_time = Instant::now();
                    c.key(Key::Num1, CTRL);
                    return Step::Wait;
                }
                if app.active == 0 && seen {
                    c.mark = 0;
                    return Step::Next;
                }
                if c.mark_time.elapsed() > Duration::from_secs(3) {
                    c.mark = 0;
                    return Step::Fail(format!(
                        "after Ctrl+1: active {} ({title:?}), in view {seen}",
                        app.active
                    ));
                }
                Step::Wait
            }),
        );
        s(
            "many tabs: Ctrl+Shift+Tab's list stays inside the window and shows the pick, the oldest tab at the bottom (it ran past the window's edge)",
            Box::new(|app, c| {
                if c.first() {
                    // Ctrl stays down after the key, as a hand holds it.
                    c.hold = CTRL;
                    c.key(Key::Tab, CTRL | SHIFT);
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if c.frames < 6 {
                        return Step::Wait;
                    }
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    let screen = ctx.content_rect();
                    let area = ctx.memory(|m| m.area_rect(egui::Id::new("tab-switcher")));
                    let shown = app.switcher.as_ref().map(|s| s.selected_in_view);
                    let fits = area.is_some_and(|a| a.bottom() <= screen.bottom() + 0.5);
                    // The list scrolls to the pick with egui's animation (up to 0.3 s).
                    if !(fits && shown == Some(true)) && c.waited() < Duration::from_secs(2) {
                        return Step::Wait;
                    }
                    if !(fits && shown == Some(true)) {
                        c.hold = NONE;
                        return Step::Fail(format!(
                            "list {area:?}, window {screen:?}, pick in view {shown:?}, {} tabs",
                            app.docs.len()
                        ));
                    }
                    c.hold = NONE;
                    c.mark = 1;
                    return Step::Wait;
                }
                // Ctrl let go: the switcher closes on the pick.
                if app.switcher.is_none() {
                    c.mark = 0;
                    Step::Next
                } else if c.waited() > Duration::from_secs(5) {
                    c.mark = 0;
                    Step::Fail("the switcher stayed open".into())
                } else {
                    Step::Wait
                }
            }),
        );
        s(
            "many tabs: the ▾ at the end of the tab bar lists every tab, opens on the active one, and a click picks one",
            Box::new(|app, c| {
                if c.first() {
                    let Some(b) = app.tab_bar_seen.list_button else {
                        return Step::Fail("no ▾ button".into());
                    };
                    c.click(b.center(), NONE);
                    return Step::Wait;
                }
                let seen = &app.tab_bar_seen;
                if c.mark == 0 {
                    // The list scrolls to the active tab with egui's animation (up to 0.3 s); the
                    // rows move until it ends.
                    let active_shown = seen.list_rows.iter().any(|(i, _)| *i == app.active);
                    if !(seen.list_open && active_shown) || c.waited() < Duration::from_millis(600)
                    {
                        return if c.waited() > Duration::from_secs(2) {
                            Step::Fail(format!(
                                "open {}, rows {:?}, active {} of {}",
                                seen.list_open,
                                seen.list_rows.iter().map(|r| r.0).collect::<Vec<_>>(),
                                app.active,
                                app.docs.len()
                            ))
                        } else {
                            Step::Wait
                        };
                    }
                    let Some(&(i, r)) = seen.list_rows.iter().find(|(i, _)| *i != app.active)
                    else {
                        return Step::Fail("no other tab in the list".into());
                    };
                    // copied[0] is the tab that was active before the forty were opened.
                    c.copied.truncate(1);
                    c.copied.push(i.to_string());
                    c.click(r.center(), NONE);
                    c.mark = 1;
                    return Step::Wait;
                }
                let want = c.copied.get(1).and_then(|s| s.parse::<usize>().ok());
                // The next step makes the tab active before the forty active again.
                c.copied.truncate(1);
                c.mark = 0;
                check(
                    want == Some(app.active) && !app.tab_bar_seen.list_open,
                    format!(
                        "picked {want:?}, active {}, open {}",
                        app.active, app.tab_bar_seen.list_open
                    ),
                )
            }),
        );
        s(
            "many tabs: the + next to ▾ stays in view and opens a new empty tab",
            Box::new(|app, c| {
                if c.first() {
                    let seen = &app.tab_bar_seen;
                    let (Some(b), Some(list)) = (seen.new_button, seen.list_button) else {
                        return Step::Fail("no + button".into());
                    };
                    let Some(screen) = app.test_ctx().map(|x| x.content_rect()) else {
                        return Step::Fail("no context".into());
                    };
                    if !screen.contains_rect(b) || b.right() > list.left() + 0.5 {
                        return Step::Fail(format!("+ at {b:?}, ▾ at {list:?}"));
                    }
                    // copied[0] is the tab that was active before the forty were opened.
                    c.copied.truncate(1);
                    c.copied.push(app.active.to_string());
                    c.copied.push(app.docs.len().to_string());
                    c.click(b.center(), NONE);
                    return Step::Wait;
                }
                let n: usize = c.copied.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                let d = doc(app);
                let (empty, untitled, id) = (d.buf.is_empty(), d.path.is_none(), d.id);
                if app.docs.len() != n + 1 || app.active != n || !empty || !untitled {
                    return if c.waited() > Duration::from_secs(3) {
                        Step::Fail(format!(
                            "{} tabs (was {n}), active {}, empty {empty}, untitled {untitled}",
                            app.docs.len(),
                            app.active
                        ))
                    } else {
                        Step::Wait
                    };
                }
                app.test_close(id);
                if let Some(a) = c.copied.get(1).and_then(|s| s.parse::<usize>().ok()) {
                    app.active = a;
                }
                c.copied.truncate(1);
                Step::Next
            }),
        );
        s(
            "many tabs: the tab bar's scroll bar has a strip of its own under the names (it was drawn over them)",
            Box::new(|app, c| {
                let room = app.tab_bar_seen.room;
                let extra: Vec<u64> = app
                    .docs
                    .iter()
                    .filter(|d| d.title.ends_with("-many-tabs.log"))
                    .map(|d| d.id)
                    .collect();
                for id in extra {
                    app.test_close(id);
                }
                if let Some(a) = c.copied.first().and_then(|a| a.parse::<usize>().ok()) {
                    app.active = a.min(app.docs.len().saturating_sub(1));
                }
                c.copied.clear();
                // egui's solid bar: 6 px with 4 px above it; the floating one left 0.
                check(
                    room.is_some_and(|r| r >= 6.0),
                    format!("room under the names {room:?}"),
                )
            }),
        );
        // The light theme over the document views: bars painted only with egui's faint accent
        // (an additive colour) came out near black, over the dark clear colour.
        s(
            "light theme: a CSV table",
            Box::new(|app, c| {
                if c.first() {
                    c.theme = Some(crate::app::theme::Theme::Light);
                    app.open_path(c.file("cities.csv"));
                    return Step::Wait;
                }
                if wait_ready(app) && doc(app).table && c.frames > 5 {
                    Step::Next
                } else if c.waited() > Duration::from_secs(5) {
                    Step::Fail(format!("table {}", doc(app).table))
                } else {
                    Step::Wait
                }
            }),
        );
        s(
            "screenshot: light table",
            shot_step("selftest-light-table.png"),
        );
        s(
            "light theme: a binary file's banner",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("nul.bin"));
                    return Step::Wait;
                }
                if wait_ready(app) && doc(app).banner == Some(Banner::Binary) && c.frames > 5 {
                    Step::Next
                } else if c.waited() > Duration::from_secs(5) {
                    Step::Fail(format!("banner {:?}", doc(app).banner))
                } else {
                    Step::Wait
                }
            }),
        );
        s(
            "screenshot: light banner",
            shot_step("selftest-light-banner.png"),
        );
        s(
            "light theme: hex view",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).hex = true;
                    return Step::Wait;
                }
                if c.frames > 5 {
                    Step::Next
                } else {
                    Step::Wait
                }
            }),
        );
        s("screenshot: light hex", shot_step("selftest-light-hex.png"));
        s(
            "light theme: a text file with long lines",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).hex = false;
                    app.open_path(c.file("access.log"));
                    return Step::Wait;
                }
                if wait_ready(app) && c.frames > 5 {
                    Step::Next
                } else if c.waited() > Duration::from_secs(5) {
                    Step::Fail("access.log did not open".into())
                } else {
                    Step::Wait
                }
            }),
        );
        s(
            "screenshot: light text",
            shot_step("selftest-light-text.png"),
        );
        s(
            "status bar: a long notice with buttons leaves the line and selection fields alone (it was drawn over them)",
            Box::new(|app, c| {
                if c.first() {
                    let d = doc(app);
                    if let (Some(a), Some(b)) = (d.buf.line_start(0), d.buf.line_start(3)) {
                        d.select(a.0, b.0);
                    }
                    let long = "Saved the differences as a-very-long-name-for-a-comparison-of-two-logs.diff.gz. Compressed to 174 B, and some more text so that it cannot fit.";
                    app.notify(long.into(), Some(c.file("access.log")));
                    return Step::Wait;
                }
                if c.frames < 6 {
                    return Step::Wait;
                }
                let s = &app.status_seen;
                check(
                    s.left_end <= s.right_start + 0.5,
                    format!(
                        "left group ends at {}, right group starts at {} (fields {})",
                        s.left_end, s.right_start, s.fields_w
                    ),
                )
            }),
        );
        s(
            "screenshot: status bar with a long notice",
            shot_step("selftest-status-notice.png"),
        );
        s(
            "F4 through a long Find All list keeps the current match in the list's view",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("access.log"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    doc(app).set_caret(0, false);
                    app.search.query.pattern = "GET".into();
                    app.run(&ctx, crate::app::commands::Cmd::FindAll);
                    c.mark = 1;
                    return Step::Wait;
                }
                let n = doc(app)
                    .results
                    .as_ref()
                    .filter(|r| !r.is_running())
                    .map(|r| r.data.lock().unwrap().matches.len())
                    .unwrap_or(0);
                if c.mark == 1 {
                    if n < 100 || c.frames < 8 {
                        return if c.waited() > Duration::from_secs(5) {
                            c.mark = 0;
                            Step::Fail(format!("{n} matches"))
                        } else {
                            Step::Wait
                        };
                    }
                    // Down to match 40, below the list's first screen.
                    for _ in 0..40 {
                        c.key(Key::F4, NONE);
                    }
                    c.mark = 2;
                    return Step::Wait;
                }
                // Every F4 handled, then a few frames for the list to move.
                if !c.queue.is_empty() {
                    c.mark_time = Instant::now();
                    return Step::Wait;
                }
                if c.mark_time.elapsed() < Duration::from_millis(300) {
                    return Step::Wait;
                }
                c.mark = 0;
                let d = doc(app);
                let caret = d.view.caret;
                let cur = d.results.as_ref().and_then(|res| {
                    let g = res.data.lock().unwrap();
                    g.matches
                        .iter()
                        .position(|&(s, e)| caret >= s && caret <= e)
                });
                let shown = app.search.results_rows.shown();
                check(
                    cur == Some(39) && shown.contains(&39),
                    format!("current match {cur:?}, the list shows {shown:?}, {n} matches"),
                )
            }),
        );
        s(
            "compare two texts: a paste that fills side B opens A as a temporary tab with B beside it",
            Box::new(|app, c| {
                if c.first() {
                    let side = |t: &str| crate::app::compare_texts::Side {
                        text: t.into(),
                        file: None,
                    };
                    app.diff = None;
                    app.compare_texts.sides = [side("one\ntwo\nthree\n"), side("")];
                    app.compare_texts.open = true;
                    c.mark = 0;
                    return Step::Wait;
                }
                if c.mark == 0 {
                    // The window is drawn: a paste into side B's box, as Ctrl+V or its Paste
                    // button makes.
                    let (Some(ids), Some(ctx)) = (app.compare_texts.ids, app.test_ctx()) else {
                        return Step::Wait;
                    };
                    if !app.compare_texts.open {
                        return Step::Fail("the window closed by itself".into());
                    }
                    ctx.memory_mut(|m| m.request_focus(ids[1]));
                    c.event(Event::Paste("one\n2\nthree\n".into()), NONE);
                    c.mark = 1;
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(5);
                let wait = |what: String| {
                    if waited {
                        Step::Fail(what)
                    } else {
                        Step::Wait
                    }
                };
                let Some(r) = &app.diff else {
                    return wait("no comparison".into());
                };
                let done = r.data.lock().unwrap().done;
                let b_ready = r.side.as_ref().is_some_and(|s| s.doc.is_ready());
                if !done || !b_ready {
                    return wait(format!("done {done}, B ready {b_ready}"));
                }
                let hunks = r.data.lock().unwrap().hunks.len();
                let b_temp = r
                    .other
                    .path()
                    .is_some_and(|p| app.compare_texts.temps.iter().any(|t| t == p));
                let open = app.compare_texts.open;
                let a = doc(app);
                let (temporary, title, id) = (a.temporary, a.title.clone(), a.id);
                c.mark = 0;
                app.diff = None;
                app.side_by_side = false;
                app.close_tab(id, true);
                check(
                    hunks == 1 && b_temp && temporary && title == "A.txt" && !open,
                    format!("{hunks} differences, B a temporary copy {b_temp}, A temporary {temporary} titled {title:?}, window open {open}"),
                )
            }),
        );
        s(
            "compare binary files: two .gz files open as they are on disk, side by side in the hex view, and F7 goes through the differences",
            Box::new(|app, c| {
                if c.first() {
                    // Gzip's magic, so that a plain open would unpack them.
                    let mut a = vec![0x1F, 0x8B, 0x08, 0x00];
                    a.extend((0u8..=255).cycle().take(4000));
                    let mut b = a.clone();
                    b[100] ^= 0xFF;
                    b[101] ^= 0xFF;
                    b.extend_from_slice(b"tail");
                    let (pa, pb) = (c.file("bin-a.gz"), c.file("bin-b.gz"));
                    if std::fs::write(&pa, &a)
                        .and_then(|()| std::fs::write(&pb, &b))
                        .is_err()
                    {
                        return Step::Fail("could not write the files".into());
                    }
                    let side = |p: PathBuf| crate::app::compare_texts::Side {
                        text: String::new(),
                        file: Some(p),
                    };
                    app.diff = None;
                    app.compare_texts.bytes = true;
                    app.compare_texts.sides = [side(pa), side(pb)];
                    app.start_compare_bytes();
                    return Step::Wait;
                }
                let waited = c.waited() > Duration::from_secs(5);
                let wait = |what: String| {
                    if waited {
                        Step::Fail(what)
                    } else {
                        Step::Wait
                    }
                };
                let Some(r) = &app.bin_compare else {
                    return wait("no comparison".into());
                };
                let (done, ranges, other, summary) = {
                    let g = r.data.lock().unwrap();
                    (g.done, g.ranges.clone(), g.other.is_some(), g.summary.clone())
                };
                if !done || !other || !doc(app).is_ready() {
                    return wait(format!("done {done}, B open {other}"));
                }
                let d = doc(app);
                let (raw, hex, len, title) = (d.raw, d.hex, d.buf.len(), d.title.clone());
                // F7 to the first difference, again to B's tail past A's end, Shift+F7 back.
                app.step_bin(true);
                let first = doc(app).view.caret;
                app.step_bin(true);
                let (tail, top) = (doc(app).view.caret, doc(app).view.hex_top);
                app.step_bin(false);
                let back = doc(app).view.caret;
                let counts = summary.map(|s| (s.ranges, s.differing));
                check(
                    raw && hex
                        && len == 4004
                        && title == "bin-a.gz"
                        && ranges == [100..102, 4004..4008]
                        && counts == Some((2, 6))
                        && (first, tail, top, back) == (100, 4003, 246, 100),
                    format!(
                        "raw {raw}, hex {hex}, {len} bytes, {title:?}, {ranges:?}, {counts:?}, carets {first} {tail} {back}, top {top}"
                    ),
                )
            }),
        );
        s(
            "screenshot: binary files compared",
            shot_step("selftest-bin-compare.png"),
        );
        s(
            "compare binary files: closing the tab ends the comparison",
            Box::new(|app, _c| {
                let id = doc(app).id;
                app.close_tab(id, true);
                let ended = app.bin_compare.is_none();
                let gone = !app.docs.iter().any(|d| d.id == id);
                check(ended && gone, format!("ended {ended}, tab closed {gone}"))
            }),
        );
        s(
            "window place: the size the next start opens with, and a position on a screen there is",
            Box::new(|app, _c| {
                let Some(ctx) = app.test_ctx() else {
                    return Step::Fail("no context".into());
                };
                let size = ctx.content_rect().size() * ctx.pixels_per_point();
                let Some(p) = app.window_place else {
                    return Step::Fail("no place noted".into());
                };
                let same = (p.size.0 as f32 - size.x).abs() <= 1.0
                    && (p.size.1 as f32 - size.y).abs() <= 1.0;
                let on_screen = crate::app::window_place::kept_on_screen(&p);
                check(
                    same && !p.maximized && on_screen != Some(false),
                    format!(
                        "noted {}, the window is {size:?} px, kept on a screen: {on_screen:?}",
                        p.line()
                    ),
                )
            }),
        );
        s(
            "light theme off",
            Box::new(|_app, c| {
                c.theme = Some(crate::app::theme::Theme::Dark);
                Step::Next
            }),
        );
        SelfTest::build(steps, report, dir, shot_dir)
    }

    /// Screenshot tour for the README and website: `bigtext --screenshots DIR [BIG_FILE]`.
    /// Opens a huge file and a few generated demo files, sets up each feature and saves PNGs.
    pub fn tour(shot_dir: PathBuf, big: PathBuf) -> SelfTest {
        use crate::view::highlight::Lang;
        let dir = std::env::current_dir()
            .unwrap_or_default()
            .join("target")
            .join("screens-data");
        let mut steps: Vec<(&'static str, StepFn)> = Vec::new();
        let mut s = |name: &'static str, f: StepFn| steps.push((name, f));

        let src = big.clone();
        s(
            "create demo files",
            Box::new(move |_, c| match setup_tour_files(&c.dir, &src) {
                Ok(()) => Step::Next,
                Err(e) => Step::Fail(e.to_string()),
            }),
        );
        s(
            "open big file",
            Box::new(move |app, c| {
                if c.first() {
                    app.open_path(big.clone());
                    return Step::Wait;
                }
                if wait_ready(app) {
                    Step::Next
                } else {
                    Step::Wait
                }
            }),
        );
        s(
            "log view with performance overlay",
            Box::new(|app, _c| {
                app.settings.show_perf = true;
                let d = doc(app);
                d.lang = Some(Lang::Log);
                let (n, _) = d.buf.line_count();
                d.goto_line(n / 2 + 1_337);
                Step::Next
            }),
        );
        s("shot hero.png", shot_step("hero.png"));
        s(
            "regex Find All over the whole file",
            Box::new(|app, c| {
                if c.first() {
                    app.settings.show_perf = false;
                    app.search.query = bigtext::search::Query {
                        pattern: r"\[ERROR\] id=7777\d\b".into(),
                        regex: true,
                        case_sensitive: true,
                        whole_word: false,
                        dot_all: false,
                    };
                    app.search.open = true;
                    app.find_all();
                    return Step::Wait;
                }
                let d = doc(app);
                let Some(r) = &d.results else {
                    return Step::Fail("no results".into());
                };
                let done = r.data.lock().unwrap().done;
                if done {
                    Step::Next
                } else {
                    Step::Wait
                }
            }),
        );
        s("shot search.png", shot_step("search.png"));
        s(
            "hex view in the middle of the file",
            Box::new(|app, _c| {
                app.search.open = false;
                app.search.show_results = false;
                let d = doc(app);
                d.goto_offset(d.buf.len() / 2 / 16 * 16);
                d.hex = true;
                Step::Next
            }),
        );
        s("shot hex.png", shot_step("hex.png"));
        s(
            "compare two logs",
            Box::new(|app, c| {
                if c.first() {
                    doc(app).hex = false;
                    app.open_path(c.file("server-a.log"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    c.mark = 1;
                    app.start_diff(c.file("server-b.log"));
                    return Step::Wait;
                }
                let Some(r) = &app.diff else {
                    return Step::Fail("no diff results".into());
                };
                let done = r.data.lock().unwrap().done;
                if done {
                    Step::Next
                } else {
                    Step::Wait
                }
            }),
        );
        s("shot compare.png", shot_step("compare.png"));
        s(
            "compare side by side",
            Box::new(|app, c| {
                app.side_by_side = true;
                match app.diff.as_ref().and_then(|r| r.side.as_ref()) {
                    Some(s) if s.doc.is_ready() && c.mark == 0 => {
                        // The first difference, a few lines down.
                        app.step_diff(true);
                        c.mark = 1;
                        Step::Wait
                    }
                    Some(_) if c.mark == 1 => Step::Next,
                    _ => Step::Wait,
                }
            }),
        );
        s("shot compare-side.png", shot_step("compare-side.png"));
        s(
            "side by side off",
            Box::new(|app, _| {
                app.side_by_side = false;
                Step::Next
            }),
        );
        s(
            "file properties",
            Box::new(|app, c| {
                if c.first() {
                    app.open_properties();
                    return Step::Wait;
                }
                let done = app
                    .properties
                    .as_ref()
                    .is_some_and(|p| p.data.lock().unwrap().stats.is_some_and(|s| s.done));
                if done {
                    Step::Next
                } else {
                    Step::Wait
                }
            }),
        );
        s("shot properties.png", shot_step("properties.png"));
        s(
            "properties off",
            Box::new(|app, _| {
                app.properties = None;
                Step::Next
            }),
        );
        s(
            "JSON, light theme, split view, bookmarks",
            Box::new(|app, c| {
                if c.first() {
                    app.diff = None;
                    c.theme = Some(crate::app::theme::Theme::Light);
                    app.open_path(c.file("orders.json"));
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    c.mark = 1;
                    c.key(Key::Backslash, CTRL);
                    c.push(vec![], NONE);
                    c.push(vec![], NONE);
                    return Step::Wait;
                }
                let d = doc(app);
                let line = |n: u64| d.buf.line_start(n).map(|x| x.0).unwrap_or(0);
                let (top2, b1, b2, caret) = (line(1_204), line(4), line(15), line(7));
                let Some(sp) = d.split.as_mut() else {
                    return Step::Fail("split did not open".into());
                };
                sp.top = top2;
                d.bookmarks = vec![b1, b2];
                d.set_caret(caret + 4, false);
                Step::Next
            }),
        );
        s("shot json.png", shot_step("json.png"));
        s(
            "JSON folded at level 1",
            Box::new(|app, c| {
                use crate::app::commands::Cmd;
                if c.first() {
                    let Some(ctx) = app.test_ctx() else {
                        return Step::Fail("no context".into());
                    };
                    doc(app).split = None;
                    doc(app).set_caret(0, false);
                    app.run(&ctx, Cmd::FoldAll1);
                    return Step::Wait;
                }
                if doc(app).view.folds.is_empty() && c.waited() < Duration::from_secs(5) {
                    return Step::Wait;
                }
                // Open the third one again, to show both.
                if let Some(f) = doc(app).view.folds.get(2).copied() {
                    doc(app).view.folds.retain(|x| x.start != f.start);
                }
                Step::Next
            }),
        );
        s("shot folds.png", shot_step("folds.png"));
        s(
            "run command window",
            Box::new(|app, c| {
                if c.first() {
                    app.open_run_command();
                    app.run_cmd.command = "jq -c '.[] | select(.paid)'".into();
                    return Step::Wait;
                }
                if c.waited() < Duration::from_millis(400) {
                    return Step::Wait;
                }
                Step::Next
            }),
        );
        s("shot run-command.png", shot_step("run-command.png"));
        s(
            "run command window closed",
            Box::new(|app, _| {
                app.run_cmd.open = false;
                Step::Next
            }),
        );
        s(
            "two logs linked by time",
            Box::new(|app, c| {
                if c.first() {
                    app.open_path(c.file("server-b.log"));
                    app.open_path(c.file("server-a.log"));
                    return Step::Wait;
                }
                let pos =
                    |app: &BigTextApp, name: &str| app.docs.iter().position(|d| d.title == name);
                let (Some(ia), Some(ib)) = (pos(app, "server-a.log"), pos(app, "server-b.log"))
                else {
                    return Step::Wait;
                };
                if !app.docs[ia].is_ready() || !app.docs[ib].is_ready() {
                    return Step::Wait;
                }
                if c.mark == 0 {
                    app.active = ia;
                    let b = app.docs[ib].id;
                    app.link_with(b, crate::app::time_link::LinkMode::Time);
                    let d = &mut app.docs[ia];
                    d.lang = Some(Lang::Log);
                    app.docs[ib].lang = Some(Lang::Log);
                    c.mark = 1;
                    return Step::Wait;
                }
                if c.waited() < Duration::from_millis(600) {
                    return Step::Wait;
                }
                Step::Next
            }),
        );
        s("shot linked.png", shot_step("linked.png"));
        s(
            "unlink",
            Box::new(|app, _| {
                app.unlink();
                Step::Next
            }),
        );
        s(
            "the log in high contrast with colour-blind-safe colours",
            Box::new(|app, c| {
                if c.first() {
                    app.settings.cvd = true;
                    c.theme = Some(crate::app::theme::Theme::HighContrastDark);
                    app.settings.show_perf = false;
                    app.active = 0;
                    return Step::Wait;
                }
                Step::Next
            }),
        );
        s("shot high-contrast.png", shot_step("high-contrast.png"));
        let report = shot_dir.join("screenshots-report.txt");
        SelfTest::build(steps, report, dir, Some(shot_dir))
    }

    /// Demo recording for the README and the website: `bigtext --demo DIR [BIG_FILE]`. Opens a
    /// huge file, jumps through it, searches it and follows a growing log, with captions, and
    /// writes the frames to DIR/frames for `scripts/make-demo.py` (the GIF and the video).
    pub fn demo(out: PathBuf, big: PathBuf) -> SelfTest {
        use crate::view::highlight::Lang;
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;
        const PATTERN: &str = r"\[ERROR\] id=7777\d\b";
        let dir = std::env::current_dir()
            .unwrap_or_default()
            .join("target")
            .join("demo-data");
        let mut steps: Vec<(&'static str, StepFn)> = Vec::new();
        let mut s = |name: &'static str, f: StepFn| steps.push((name, f));

        s(
            "demo files and window size",
            Box::new(|app, c| {
                if c.first() {
                    if let Err(e) = setup_demo_files(&c.dir) {
                        return Step::Fail(e.to_string());
                    }
                    if let Some(ctx) = app.test_ctx() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            1280.0, 720.0,
                        )));
                    }
                    return Step::Wait;
                }
                if c.waited() < Duration::from_millis(800) {
                    Step::Wait
                } else {
                    Step::Next
                }
            }),
        );
        s(
            "intro",
            Box::new(|_app, c| {
                if c.first() {
                    c.recording = true;
                    c.caption = Some("BigText: a free editor for huge text and log files".into());
                    c.mark_time = Instant::now();
                }
                if held(c, 1800) {
                    Step::Wait
                } else {
                    Step::Next
                }
            }),
        );
        s(
            "open the big file",
            Box::new(move |app, c| {
                if c.first() {
                    let size = std::fs::metadata(&big).map(|m| m.len()).unwrap_or(0);
                    c.caption = Some(format!(
                        "Opening a {} log file…",
                        bigtext::jobs::human_bytes(size)
                    ));
                    app.open_path(big.clone());
                    return Step::Wait;
                }
                if c.mark == 0 {
                    let d = doc(app);
                    if d.view.first_paint.is_none() {
                        return Step::Wait;
                    }
                    d.lang = Some(Lang::Log);
                    // No number: the time the app takes to paint is not when the screen shows it
                    // (the first document frame of a window takes 90-200 ms to present).
                    c.caption = Some("Open at once: only what is on screen is read, the file never goes into memory".into());
                    c.mark = 1;
                    c.mark_time = Instant::now();
                }
                if held(c, 3200) {
                    Step::Wait
                } else {
                    Step::Next
                }
            }),
        );
        s(
            "jump to the end",
            Box::new(|app, c| {
                if c.first() {
                    c.caption = Some("Ctrl+End: the last line, at once".into());
                    let d = doc(app);
                    let end = d.buf.len();
                    d.goto_offset(end);
                    c.mark_time = Instant::now();
                }
                if held(c, 2200) {
                    Step::Wait
                } else {
                    Step::Next
                }
            }),
        );
        s(
            "the middle, then scroll",
            Box::new(|app, c| {
                if c.first() {
                    c.caption = Some("Jump anywhere: no loading bar, no waiting".into());
                    let d = doc(app);
                    let mid = line_start_before(d, d.buf.len() / 2);
                    d.goto_offset(mid);
                    c.mark_time = Instant::now();
                    return Step::Wait;
                }
                let t = c.mark_time.elapsed();
                if t > Duration::from_millis(900) && t < Duration::from_millis(2700) {
                    if c.mark == 0 {
                        let p = pos(app, 12, 40.0);
                        c.event(Event::PointerMoved(p), NONE);
                        c.mark = 1;
                    }
                    c.event(
                        Event::MouseWheel {
                            unit: MouseWheelUnit::Line,
                            delta: egui::vec2(0.0, -2.0),
                            phase: TouchPhase::Move,
                            modifiers: NONE,
                        },
                        NONE,
                    );
                }
                if held(c, 3100) {
                    Step::Wait
                } else {
                    Step::Next
                }
            }),
        );
        s(
            "regex Find All",
            Box::new(|app, c| {
                if c.first() {
                    c.caption = Some("Regex search through the whole file".into());
                    app.search.query = bigtext::search::Query {
                        pattern: String::new(),
                        regex: true,
                        case_sensitive: true,
                        whole_word: false,
                        dot_all: false,
                    };
                    app.search.open = true;
                    c.mark_time = Instant::now();
                    return Step::Wait;
                }
                if c.mark == 0 {
                    // Typed at about 14 characters a second.
                    let n = PATTERN.chars().count();
                    let t = c.mark_time.elapsed().as_millis() as usize;
                    let typed = (t.saturating_sub(500) / 70).min(n);
                    app.search.query.pattern = PATTERN.chars().take(typed).collect();
                    if typed == n && t > 500 + 70 * n + 400 {
                        app.find_all();
                        c.caption = Some(
                            "Find All: matches come in while it reads the rest of the file".into(),
                        );
                        c.mark = 1;
                        c.mark_time = Instant::now();
                    }
                    return Step::Wait;
                }
                if held(c, 6500) {
                    Step::Wait
                } else {
                    Step::Next
                }
            }),
        );
        s(
            "follow a growing log",
            Box::new(|app, c| {
                if c.first() {
                    app.search.open = false;
                    app.search.show_results = false;
                    let stop = Arc::new(AtomicBool::new(false));
                    live_log(c.file("live.log"), stop.clone());
                    c.live_stop = Some(stop);
                    app.open_path(c.file("live.log"));
                    c.caption = Some(
                        "Follow mode: a growing log, like tail -f, with its levels in colour"
                            .into(),
                    );
                    return Step::Wait;
                }
                if c.mark == 0 {
                    if !wait_ready(app) {
                        return Step::Wait;
                    }
                    let d = doc(app);
                    d.lang = Some(Lang::Log);
                    d.follow = true;
                    let end = d.buf.len();
                    d.goto_offset(end);
                    c.mark = 1;
                    c.mark_time = Instant::now();
                }
                if held(c, 5500) {
                    Step::Wait
                } else {
                    Step::Next
                }
            }),
        );
        s(
            "title card",
            Box::new(|_app, c| {
                if c.first() {
                    c.caption = None;
                    c.card = Some((
                        "BigText".into(),
                        "Free and open source · Windows, Linux, macOS\nerkinbek.github.io/bigtext"
                            .into(),
                    ));
                    c.mark_time = Instant::now();
                }
                if held(c, 2800) {
                    return Step::Wait;
                }
                c.recording = false;
                Step::Next
            }),
        );
        let mut t = SelfTest::build(steps, out.join("demo-report.txt"), dir, None);
        t.recorder = Some(Recorder::new(out.join("frames")));
        t
    }

    fn build(
        steps: Vec<(&'static str, StepFn)>,
        report: PathBuf,
        dir: PathBuf,
        shot_dir: Option<PathBuf>,
    ) -> SelfTest {
        SelfTest {
            steps,
            idx: 0,
            settle: 0,
            ctx: Ctx {
                queue: VecDeque::new(),
                copied: Vec::new(),
                dir,
                frames: 0,
                t0: Instant::now(),
                mark: 0,
                mark_pos: None,
                mark_time: Instant::now(),
                log: Vec::new(),
                shot: shot_dir,
                pending_shot: None,
                hold: NONE,
                theme: None,
                recording: false,
                caption: None,
                card: None,
                live_stop: None,
            },
            report,
            results: Vec::new(),
            finished: false,
            started: Instant::now(),
            max_frame_ms: 0.0,
            shot_path: None,
            mods: NONE,
            skip_frame: false,
            shot_log: Vec::new(),
            recorder: None,
        }
    }

    /// Replaces real pointer/keyboard input with the queued synthetic events.
    pub fn inject(&mut self, raw: &mut egui::RawInput) {
        raw.events.retain(|e| {
            !matches!(
                e,
                Event::PointerMoved(_)
                    | Event::PointerButton { .. }
                    | Event::MouseWheel { .. }
                    | Event::Key { .. }
                    | Event::Text(_)
                    | Event::Copy
                    | Event::Cut
                    | Event::Paste(_)
                    | Event::PointerGone
            )
        });
        raw.focused = true;
        let next = self.ctx.queue.pop_front();
        // Modifiers last for the whole frame, so they are set per injected frame and released
        // on the first frame without queued input.
        let mods = next.as_ref().map(|n| n.1).unwrap_or(self.ctx.hold);
        if mods != self.mods {
            raw.events.insert(0, Event::ModifiersChanged(mods));
            self.mods = mods;
        }
        if let Some((events, _)) = next {
            raw.events.extend(events);
            if self.ctx.queue.is_empty() {
                self.settle = 2;
            }
        }
    }

    pub fn before_frame(&mut self, app: &mut BigTextApp, ctx: &egui::Context) {
        ctx.request_repaint();
        if self.finished {
            return;
        }
        if let Some(t) = self.ctx.theme.take() {
            app.settings.theme = t;
            app.settings.theme_system = false;
            app.apply_look(ctx);
        }
        if let Some(path) = self.ctx.pending_shot.take() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.shot_log.push(format!("requested {}", path.display()));
            self.shot_path = Some(path);
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            if let Some(path) = self.shot_path.take() {
                self.shot_log
                    .push(format!("screenshot event {}x{}", img.size[0], img.size[1]));
                let rgba: Vec<u8> = img
                    .pixels
                    .iter()
                    .flat_map(|c| c.to_srgba_unmultiplied())
                    .collect();
                let r = crate::bench_ui::write_png(
                    &path,
                    img.size[0] as u32,
                    img.size[1] as u32,
                    &rgba,
                );
                self.skip_frame = true; // PNG encoding is test-harness work
                self.shot_log
                    .push(format!("saved {} -> {:?}", path.display(), r.err()));
            } else if let Some(r) = &mut self.recorder {
                r.received(img);
            }
        }
        if let Some(r) = &mut self.recorder {
            if self.ctx.recording && self.shot_path.is_none() && r.due() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                r.asked();
            }
        }
        if !self.ctx.queue.is_empty() {
            return;
        }
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        if self.idx >= self.steps.len() {
            // Test documents are left modified on purpose; exit without the unsaved prompt.
            app.test_force_exit();
            self.finish(ctx);
            return;
        }
        self.ctx.frames += 1;
        let (name, f) = &mut self.steps[self.idx];
        let name = *name;
        let r = f(app, &mut self.ctx);
        let res = match r {
            Step::Next => Some(("PASS", String::new())),
            Step::Fail(m) => Some(("FAIL", m)),
            Step::Skip(m) => Some(("SKIP", m)),
            Step::Wait if self.ctx.t0.elapsed() > Duration::from_secs(20) => {
                Some(("FAIL", "timed out".to_string()))
            }
            Step::Wait => None,
        };
        if let Some((status, msg)) = res {
            if self.idx == 0 {
                // Test-file setup runs on this thread; do not count it as UI work.
                self.max_frame_ms = 0.0;
                self.skip_frame = true;
            }
            self.results.push((name, status, msg));
            self.idx += 1;
            self.ctx.frames = 0;
            self.ctx.mark = 0;
            self.ctx.t0 = Instant::now();
            self.ctx.queue.clear();
        }
    }

    pub fn after_frame(&mut self, ctx: &egui::Context, frame_ms: f32) {
        self.draw_caption(ctx);
        if !std::mem::take(&mut self.skip_frame) {
            self.max_frame_ms = self.max_frame_ms.max(frame_ms);
        }
        let copied: Vec<String> = ctx.output(|o| {
            o.commands
                .iter()
                .filter_map(|c| match c {
                    egui::OutputCommand::CopyText(s) => Some(s.clone()),
                    _ => None,
                })
                .collect()
        });
        self.ctx.copied.extend(copied);
    }

    /// The demo's caption over the bottom of the window, or its title card over all of it.
    fn draw_caption(&self, ctx: &egui::Context) {
        use egui::{vec2, Color32, FontId, Rect, Stroke};
        if self.ctx.caption.is_none() && self.ctx.card.is_none() {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("demo-caption"),
        ));
        let screen = ctx.content_rect();
        let accent = Color32::from_rgb(45, 212, 191);
        if let Some((title, sub)) = &self.ctx.card {
            painter.rect_filled(
                screen,
                0.0,
                Color32::from_rgba_unmultiplied(12, 14, 20, 240),
            );
            let title =
                painter.layout_no_wrap(title.clone(), FontId::proportional(64.0), Color32::WHITE);
            let subs: Vec<_> = sub
                .lines()
                .map(|l| {
                    painter.layout_no_wrap(
                        l.to_owned(),
                        FontId::proportional(26.0),
                        Color32::from_gray(215),
                    )
                })
                .collect();
            let gap = 12.0;
            let rule = 28.0;
            let height = title.size().y + rule + subs.iter().map(|g| g.size().y + gap).sum::<f32>();
            let mut y = screen.center().y - height / 2.0;
            let x = |w: f32| screen.center().x - w / 2.0;
            painter.galley(
                Pos2::new(x(title.size().x), y),
                title.clone(),
                Color32::WHITE,
            );
            y += title.size().y + rule / 2.0;
            painter.hline(x(120.0)..=x(-120.0), y, Stroke::new(2.0, accent));
            y += rule / 2.0;
            for g in subs {
                let h = g.size().y;
                painter.galley(Pos2::new(x(g.size().x), y), g, Color32::WHITE);
                y += h + gap;
            }
        } else if let Some(text) = &self.ctx.caption {
            let g = painter.layout(
                text.clone(),
                FontId::proportional(22.0),
                Color32::WHITE,
                screen.width() - 160.0,
            );
            let size = g.size() + vec2(40.0, 22.0);
            let rect = Rect::from_center_size(
                Pos2::new(screen.center().x, screen.bottom() - 64.0 - size.y / 2.0),
                size,
            );
            painter.rect_filled(rect, 10.0, Color32::from_rgba_unmultiplied(16, 20, 28, 242));
            painter.rect_stroke(
                rect,
                10.0,
                Stroke::new(1.5, accent),
                egui::StrokeKind::Inside,
            );
            painter.galley(rect.min + vec2(20.0, 11.0), g, Color32::WHITE);
        }
    }

    fn finish(&mut self, ctx: &egui::Context) {
        self.finished = true;
        if let Some(stop) = self.ctx.live_stop.take() {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(r) = &mut self.recorder {
            let n = r.finish();
            self.shot_log.push(format!("demo: {n} frames"));
        }
        let pass = self.results.iter().filter(|r| r.1 == "PASS").count();
        let fail = self.results.iter().filter(|r| r.1 == "FAIL").count();
        let skip = self.results.iter().filter(|r| r.1 == "SKIP").count();
        let mut out = format!(
            "BigText GUI self-test: {pass} passed, {fail} failed, {skip} skipped in {:.1}s (max frame {:.2} ms)\n\n",
            self.started.elapsed().as_secs_f64(),
            self.max_frame_ms
        );
        for (name, status, msg) in &self.results {
            out.push_str(&format!(
                "[{status}] {name}{}\n",
                if msg.is_empty() {
                    String::new()
                } else {
                    format!(" — {msg}")
                }
            ));
        }
        for l in self.ctx.log.iter().chain(&self.shot_log) {
            out.push_str(&format!(
                "note: {l}
"
            ));
        }
        let _ = std::fs::write(&self.report, out);
        // Restore the read-only test file so the directory can be cleaned up.
        if let Ok(meta) = std::fs::metadata(self.ctx.file("ro.txt")) {
            let mut p = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(false);
            let _ = std::fs::set_permissions(self.ctx.file("ro.txt"), p);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// The file dialog this process has open, for the step that checks its owner.
#[cfg(windows)]
mod win_dialog {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
        PostMessageW, GW_OWNER, WM_CLOSE,
    };

    fn ours(h: HWND) -> bool {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, &mut pid) };
        pid == std::process::id()
    }

    /// A visible dialog window (class `#32770`) of this process, as a number (HWND is a pointer,
    /// which cannot cross threads).
    pub fn find() -> Option<isize> {
        unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
            let mut class = [0u16; 16];
            let n = unsafe { GetClassNameW(h, class.as_mut_ptr(), class.len() as i32) };
            let is_dialog = String::from_utf16_lossy(&class[..n.max(0) as usize]) == "#32770";
            if is_dialog && ours(h) && unsafe { IsWindowVisible(h) } != 0 {
                unsafe { *(out as *mut isize) = h as isize };
                return 0;
            }
            1
        }
        let mut found: isize = 0;
        unsafe { EnumWindows(Some(each), &mut found as *mut isize as LPARAM) };
        (found != 0).then_some(found)
    }

    /// Whether the dialog's owner is a window of this process.
    pub fn owner(d: isize) -> bool {
        let o = unsafe { GetWindow(d as HWND, GW_OWNER) };
        !o.is_null() && ours(o)
    }

    pub fn close(d: isize) {
        unsafe { PostMessageW(d as HWND, WM_CLOSE, 0, 0) };
    }
}
