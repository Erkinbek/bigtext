//! Alerts on new lines (View → Alerts on new lines…): patterns per tab. The complete lines added
//! to a followed log (a growing file, a pipe, a remote `tail -F`, a container's log) that match
//! one are listed, counted on the tab and in the status bar, and announced with a system
//! notification and a sound — at most one every ten seconds, the rest counted into the next —
//! and, when BigText is in the background, its taskbar button flashes. Lines already in the file
//! when the first pattern is set do not alert. Smart alerts add what no pattern says: a surge of
//! error lines, a message pattern the log has not had, a slow request. Alerts can be muted for a
//! while; the lines are still listed.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bigtext::jobs::{self, CancelToken};
use bigtext::search::{Matcher, Query};
use bigtext::smart_alerts::{Kind, Rules, Signal, Watcher};
use bigtext::watch::{self, Hit, Scan};

use super::filter_panel::fmt_count;
use super::i18n::{tr, trf};
use super::{notify, BigTextApp, Msg};
use crate::menus;

/// Lines kept in a tab's list.
pub const HITS_KEPT: usize = 500;
/// At most one notification in this time; the lines in between come in the next.
const NOTICE_GAP: Duration = Duration::from_secs(10);
/// Recent patterns kept for the menu.
const RECENT_MAX: usize = 12;
/// Characters of a line in a notification.
const NOTICE_CHARS: usize = 180;

/// Where a look's result comes (the outer `None` until it is done): the lines that matched a
/// pattern and the smart alerts' signals.
type ScanSlot = Arc<Mutex<Option<Option<(Scan, Vec<Signal>)>>>>;

/// A signal's line in the list: what it is, then the line.
pub fn signal_text(s: &Signal) -> String {
    let what = match &s.kind {
        Kind::Surge { errors, minutes } => trf(
            "{n} error lines in {m} minutes",
            &[("n", &fmt_count(*errors)), ("m", &minutes.to_string())],
        ),
        Kind::NewPattern { .. } => tr("New message pattern").to_string(),
        Kind::Slow { secs } => trf("Request took {s} s", &[("s", &format!("{secs:.2}"))]),
    };
    format!("{what}: {}", s.text)
}

/// A tab's alerts.
pub struct Alerts {
    pub patterns: Vec<Query>,
    matchers: Arc<Vec<Matcher>>,
    /// The next look starts here (a line start).
    pub scanned: u64,
    job: Option<(ScanSlot, CancelToken)>,
    /// The latest lines that matched, oldest first.
    pub hits: VecDeque<Hit>,
    pub total: u64,
    /// Lines that matched while the tab was not in view.
    pub unseen: u64,
    /// The smart alerts that are on, and what they remember.
    pub rules: Rules,
    pub watcher: Option<Arc<Mutex<Watcher>>>,
}

impl Alerts {
    fn new(scanned: u64) -> Alerts {
        Alerts {
            patterns: Vec::new(),
            matchers: Arc::new(Vec::new()),
            scanned,
            job: None,
            hits: VecDeque::new(),
            total: 0,
            unseen: 0,
            rules: Rules::default(),
            watcher: None,
        }
    }

    /// Nothing to look for.
    fn is_empty(&self) -> bool {
        self.patterns.is_empty() && !self.rules.any()
    }
}

impl Drop for Alerts {
    fn drop(&mut self) {
        if let Some((_, c)) = &self.job {
            c.cancel();
        }
    }
}

/// Lines waiting for the next notification.
struct Pending {
    doc: u64,
    title: String,
    lines: u64,
    first: String,
    offset: u64,
}

pub struct AlertsUi {
    pub open: bool,
    /// The pattern being typed, with its options.
    pub draft: Query,
    pub notify: bool,
    pub sound: bool,
    /// Notifications and sounds only while BigText is not the active window.
    pub background_only: bool,
    pub recent: Vec<Query>,
    pub error: Option<String>,
    /// The smart alerts' numbers: more than `.0` error lines in `.1` minutes, a request slower
    /// than `slow` seconds, new patterns only on warning and error lines.
    pub surge: (u32, u32),
    pub slow: f64,
    pub serious: bool,
    /// Notifications and sounds off: until a time, or (`Some(None)`) until resumed.
    pub muted: Option<Option<Instant>>,
    last_notice: Option<Instant>,
    pending: Vec<Pending>,
    /// The tab and line a click on the last notification opens.
    target: Arc<Mutex<Option<(u64, u64)>>>,
    click_set: bool,
}

impl Default for AlertsUi {
    fn default() -> Self {
        AlertsUi {
            open: false,
            draft: Query {
                case_sensitive: true,
                ..Default::default()
            },
            notify: true,
            sound: true,
            background_only: false,
            recent: Vec::new(),
            error: None,
            surge: (20, 5),
            slow: 2.0,
            serious: true,
            muted: None,
            last_notice: None,
            pending: Vec::new(),
            target: Arc::default(),
            click_set: false,
        }
    }
}

/// A pattern as one line: flags (`r` regex, `c` case-sensitive, `w` whole words), `|`, text.
pub fn query_line(q: &Query) -> String {
    let flags: String = [(q.regex, 'r'), (q.case_sensitive, 'c'), (q.whole_word, 'w')]
        .iter()
        .filter(|x| x.0)
        .map(|x| x.1)
        .collect();
    format!("{flags}|{}", q.pattern)
}

pub fn parse_query_line(s: &str) -> Option<Query> {
    let (flags, pattern) = s.split_once('|')?;
    (!pattern.is_empty() && !pattern.contains(['\n', '\r'])).then(|| Query {
        pattern: pattern.to_string(),
        regex: flags.contains('r'),
        case_sensitive: flags.contains('c'),
        whole_word: flags.contains('w'),
        dot_all: false,
    })
}

impl AlertsUi {
    /// The options as one line: notify, sound, background only.
    pub fn options_line(&self) -> String {
        let b = |x: bool| if x { '1' } else { '0' };
        format!(
            "{}{}{}",
            b(self.notify),
            b(self.sound),
            b(self.background_only)
        )
    }

    pub fn set_options_line(&mut self, s: &str) {
        let f: Vec<char> = s.chars().collect();
        if f.len() == 3 {
            (self.notify, self.sound, self.background_only) =
                (f[0] == '1', f[1] == '1', f[2] == '1');
        }
    }

    /// The smart alerts' numbers as one line (`surge=20/5;new=1;slow=2`).
    pub fn rules_line(&self) -> String {
        Rules {
            surge: Some(self.surge),
            new_patterns: Some(self.serious),
            slow: Some(self.slow),
        }
        .line()
    }

    pub fn set_rules_line(&mut self, s: &str) {
        let r = Rules::parse(s);
        if let Some(x) = r.surge {
            self.surge = x;
        }
        if let Some(x) = r.new_patterns {
            self.serious = x;
        }
        if let Some(x) = r.slow {
            self.slow = x;
        }
    }

    /// Notifications are muted now (a mute whose time is over ends).
    fn is_muted(&mut self) -> bool {
        if let Some(Some(t)) = self.muted {
            if Instant::now() >= t {
                self.muted = None;
            }
        }
        self.muted.is_some()
    }

    fn remember(&mut self, q: &Query) {
        self.recent.retain(|r| r != q);
        self.recent.insert(0, q.clone());
        self.recent.truncate(RECENT_MAX);
    }
}

/// Lays out `text` with a widget from `field` in place of each `{key}`, in the order the
/// language puts them; whether one of them changed.
fn with_fields(
    ui: &mut egui::Ui,
    text: &str,
    mut field: impl FnMut(&mut egui::Ui, &str) -> egui::Response,
) -> bool {
    let mut changed = false;
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}').map(|j| i + j) else {
            break;
        };
        let before = rest[..i].trim();
        if !before.is_empty() {
            ui.label(before);
        }
        changed |= field(ui, &rest[i + 1..j]).changed();
        rest = &rest[j + 1..];
    }
    let rest = rest.trim();
    if !rest.is_empty() {
        ui.label(rest);
    }
    changed
}

/// A pattern as the list shows it: `/regex/`, `"text"`, with `Aa` when case matters.
fn shown(q: &Query) -> String {
    let mut s = if q.regex {
        format!("/{}/", q.pattern)
    } else {
        format!("“{}”", q.pattern)
    };
    if q.case_sensitive {
        s.push_str("  Aa");
    }
    if q.whole_word {
        s.push_str("  ab|");
    }
    s
}

impl BigTextApp {
    /// View → Alerts on new lines…
    pub(crate) fn open_alerts(&mut self) {
        self.alerts.open = true;
        self.alerts.error = None;
        if let Some(a) = self
            .docs
            .get_mut(self.active)
            .and_then(|d| d.alerts.as_mut())
        {
            a.unseen = 0;
        }
    }

    /// Alerts on `q` in the active tab, from the lines added from now on.
    pub(crate) fn add_alert(&mut self, q: Query) -> Result<(), String> {
        let q = Query {
            pattern: q.pattern.trim_end_matches(['\n', '\r']).to_string(),
            ..q
        };
        if q.pattern.is_empty() {
            return Err(tr("Type a pattern first.").into());
        }
        let Some(d) = self.docs.get_mut(self.active).filter(|d| d.is_ready()) else {
            return Err(tr("Open a log first.").into());
        };
        Matcher::new(&q, d.buf.codec)?;
        let codec = d.buf.codec;
        let a = d.alerts.get_or_insert_with(|| Alerts::new(d.buf.len()));
        if !a.patterns.contains(&q) {
            a.patterns.push(q.clone());
            a.matchers = Arc::new(
                a.patterns
                    .iter()
                    .filter_map(|q| Matcher::new(q, codec).ok())
                    .collect(),
            );
        }
        self.alerts.remember(&q);
        self.alert_clicks();
        self.persist_state();
        Ok(())
    }

    /// A click on a notification opens its line.
    fn alert_clicks(&mut self) {
        if !self.alerts.click_set {
            self.alerts.click_set = true;
            let (tx, waker) = (self.tx.clone(), self.waker.clone());
            notify::on_click(Box::new(move || {
                let _ = tx.send(Msg::AlertClicked);
                waker();
            }));
        }
    }

    /// The smart alerts of the active tab, from the lines added from now on.
    pub(crate) fn set_alert_rules(&mut self, rules: Rules) -> Result<(), String> {
        let Some(d) = self.docs.get_mut(self.active).filter(|d| d.is_ready()) else {
            return Err(tr("Open a log first.").into());
        };
        let len = d.buf.len();
        let a = d.alerts.get_or_insert_with(|| Alerts::new(len));
        if a.rules == rules {
            return Ok(());
        }
        a.rules = rules;
        a.watcher = rules
            .any()
            .then(|| Arc::new(Mutex::new(Watcher::new(rules, a.scanned))));
        if a.is_empty() {
            d.alerts = None;
        } else if rules.any() {
            self.alert_clicks();
        }
        self.persist_state();
        Ok(())
    }

    /// Takes the active tab's pattern `i` away (and the alerts, after the last).
    pub(crate) fn remove_alert(&mut self, i: usize) {
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        let Some(a) = d.alerts.as_mut() else { return };
        if i < a.patterns.len() {
            a.patterns.remove(i);
            let codec = d.buf.codec;
            a.matchers = Arc::new(
                a.patterns
                    .iter()
                    .filter_map(|q| Matcher::new(q, codec).ok())
                    .collect(),
            );
        }
        if a.is_empty() {
            d.alerts = None;
        }
    }

    /// Looks at the lines added to tabs with alerts, and announces those that matched.
    pub(super) fn alerts_tick(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let active = self.docs.get(self.active).map(|d| d.id);
        let mut found: Vec<Pending> = Vec::new();
        let mut any = false;
        for d in &mut self.docs {
            let (ready, modified) = (d.is_ready(), d.is_modified());
            let Some(a) = d.alerts.as_mut() else { continue };
            any = true;
            if let Some((slot, _)) = &a.job {
                let done = slot.lock().unwrap().take();
                match done {
                    Some(Some((mut scan, signals))) => {
                        a.job = None;
                        a.scanned = scan.next;
                        if !signals.is_empty() {
                            scan.count += signals.len() as u64;
                            scan.hits.extend(signals.iter().map(|s| Hit {
                                offset: s.offset,
                                text: signal_text(s),
                                pattern: usize::MAX,
                            }));
                            scan.hits.sort_by_key(|h| h.offset);
                        }
                        if scan.count > 0 {
                            a.total += scan.count;
                            if !(focused && active == Some(d.id)) {
                                a.unseen += scan.count;
                            }
                            // A signal before a line that only matched.
                            let first = scan
                                .hits
                                .iter()
                                .find(|h| h.pattern == usize::MAX)
                                .or(scan.hits.first())
                                .cloned();
                            for h in scan.hits {
                                a.hits.push_back(h);
                            }
                            while a.hits.len() > HITS_KEPT {
                                a.hits.pop_front();
                            }
                            if let Some(h) = first {
                                found.push(Pending {
                                    doc: d.id,
                                    title: d.title.clone(),
                                    lines: scan.count,
                                    first: h.text,
                                    offset: h.offset,
                                });
                            }
                        }
                    }
                    Some(None) => a.job = None,
                    None => continue,
                }
            }
            if focused && active == Some(d.id) {
                a.unseen = 0;
            }
            if a.job.is_some()
                || !ready
                || modified
                || (a.matchers.is_empty() && a.watcher.is_none())
            {
                continue;
            }
            let len = d.buf.len();
            // Rotated or cut: the new file's lines are new.
            if len < a.scanned {
                a.scanned = 0;
            }
            if len == a.scanned {
                continue;
            }
            let slot = Arc::new(Mutex::new(None));
            let cancel = CancelToken::new();
            let (snap, matchers, from) = (d.buf.snapshot(), a.matchers.clone(), a.scanned);
            let watcher = a.watcher.clone();
            let (s2, c2, waker) = (slot.clone(), cancel.clone(), self.waker.clone());
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_millis() as i64);
            jobs::spawn("alerts", move || {
                let scan = if matchers.is_empty() {
                    Some(Scan {
                        next: from,
                        ..Default::default()
                    })
                } else {
                    watch::scan(&snap, &matchers, from, HITS_KEPT, &c2)
                };
                let r = match (scan, watcher) {
                    (Some(s), None) => Some((s, Vec::new())),
                    (Some(mut s), Some(w)) => {
                        w.lock()
                            .unwrap()
                            .scan(&snap, from, now, &c2)
                            .map(|(next, signals)| {
                                s.next = s.next.max(next);
                                (s, signals)
                            })
                    }
                    (None, _) => None,
                };
                *s2.lock().unwrap() = Some(r);
                waker();
            });
            a.job = Some((slot, cancel));
        }
        if !any {
            notify::hide();
        }
        let muted = self.alerts.is_muted();
        if let Some(Some(t)) = self.alerts.muted {
            ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
        }
        if muted {
            // Listed and counted, not announced.
            self.alerts.pending.clear();
            return;
        }
        if !found.is_empty() && !focused {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        let ui = &mut self.alerts;
        for f in found {
            match ui.pending.iter_mut().find(|p| p.doc == f.doc) {
                Some(p) => p.lines += f.lines,
                None => ui.pending.push(f),
            }
        }
        if ui.pending.is_empty() {
            return;
        }
        let wait = ui
            .last_notice
            .map_or(Duration::ZERO, |t| NOTICE_GAP.saturating_sub(t.elapsed()));
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        let pending = std::mem::take(&mut ui.pending);
        if ui.background_only && focused {
            return;
        }
        let p = &pending[0];
        let mut body: String = p.first.chars().take(NOTICE_CHARS).collect();
        let more = pending.iter().map(|p| p.lines).sum::<u64>() - 1;
        if more > 0 {
            body.push('\n');
            body.push_str(&trf("(+{n} more lines)", &[("n", &fmt_count(more))]));
        }
        let title = if pending.len() == 1 {
            format!("BigText: {}", p.title)
        } else {
            trf("BigText: {n} tabs", &[("n", &pending.len().to_string())])
        };
        *ui.target.lock().unwrap() = Some((p.doc, p.offset));
        if ui.notify {
            let shown = notify::show(&title, &body, ui.sound);
            if !shown && ui.sound {
                notify::beep();
            }
        } else if ui.sound {
            notify::beep();
        }
        ui.last_notice = Some(Instant::now());
    }

    /// A click on a notification: its tab and line, and BigText to the front.
    pub(super) fn on_alert_clicked(&mut self) {
        let Some((doc, off)) = *self.alerts.target.lock().unwrap() else {
            return;
        };
        if let Some(i) = self.docs.iter().position(|d| d.id == doc) {
            self.active = i;
            let d = &mut self.docs[i];
            if off < d.buf.len() {
                d.goto_offset(off);
            }
            if let Some(a) = d.alerts.as_mut() {
                a.unseen = 0;
            }
        }
        if let Some(ctx) = self.ctx_clone() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    pub(super) fn alerts_window(&mut self, ctx: &egui::Context) {
        if !self.alerts.open {
            return;
        }
        let mut open = true;
        let (mut add, mut remove, mut goto, mut clear, mut follow) =
            (None, None, None, false, false);
        let (mut set_rules, mut mute) = (None, None);
        let ui_state = &mut self.alerts;
        let d = self.docs.get(self.active);
        egui::Window::new(tr("Alerts on new lines")).open(&mut open).default_size([640.0, 440.0]).resizable(true).collapsible(false).show(ctx, |ui| {
            let Some(d) = d else {
                ui.weak(tr("Open a log first."));
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(&d.title);
                if d.follow {
                    ui.colored_label(super::theme::ok_text(ui), tr("FOLLOW"));
                }
            });
            if !d.follow && d.growing.is_none() {
                ui.horizontal(|ui| {
                    ui.colored_label(super::theme::warn_text(ui), tr("Alerts look at the lines added while the file is followed."));
                    if ui.small_button(tr("Follow it")).clicked() {
                        follow = true;
                    }
                });
            }
            ui.weak(tr("A line added from now on that matches one of the patterns is shown below, counted on the tab, and announced."));
            ui.add_space(4.0);
            let a = d.alerts.as_ref();
            for (i, q) in a.map(|a| a.patterns.as_slice()).unwrap_or_default().iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(shown(q)).monospace());
                    if ui.small_button("×").on_hover_text(tr("Remove this pattern")).clicked() {
                        remove = Some(i);
                    }
                });
            }
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut ui_state.draft.pattern).hint_text("ERROR|FATAL").desired_width(240.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.toggle_value(&mut ui_state.draft.regex, ".*").on_hover_text(tr("Regular expression"));
                ui.toggle_value(&mut ui_state.draft.case_sensitive, "Aa").on_hover_text(tr("Match case"));
                ui.toggle_value(&mut ui_state.draft.whole_word, "ab|").on_hover_text(tr("Whole words"));
                if ui.button(tr("Add")).clicked() || enter {
                    add = Some(ui_state.draft.clone());
                }
                if !ui_state.recent.is_empty() {
                    menus::button(ui, tr("Recent"), |ui| {
                        for q in &ui_state.recent {
                            if ui.button(shown(q)).clicked() {
                                add = Some(q.clone());
                                ui.close();
                            }
                        }
                    });
                }
            });
            if let Some(e) = &ui_state.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut ui_state.notify, tr("System notification"));
                ui.checkbox(&mut ui_state.sound, tr("Sound"));
                ui.checkbox(&mut ui_state.background_only, tr("Only when BigText is in the background"));
            });
            ui.add_space(4.0);
            ui.strong(tr("Smart alerts"));
            let rules = a.map(|a| a.rules).unwrap_or_default();
            // The numbers of the rules that are on.
            if let Some(x) = rules.surge {
                ui_state.surge = x;
            }
            if let Some(x) = rules.new_patterns {
                ui_state.serious = x;
            }
            if let Some(x) = rules.slow {
                ui_state.slow = x;
            }
            let mut r = rules;
            ui.horizontal(|ui| {
                let mut on = r.surge.is_some();
                ui.checkbox(&mut on, "").on_hover_text(tr("ERROR, FATAL and CRITICAL lines, and the 5xx responses of a web server log, by the times of the lines. Once more only after they fell to half."));
                let (n, m) = (&mut ui_state.surge.0, &mut ui_state.surge.1);
                let changed = with_fields(ui, tr("More than {n} error lines in {m} minutes"), |ui, key| match key {
                    "n" => ui.add(egui::DragValue::new(&mut *n).range(1..=1_000_000)),
                    _ => ui.add(egui::DragValue::new(&mut *m).range(1..=1440)),
                });
                if on && changed || on != r.surge.is_some() {
                    r.surge = on.then_some(ui_state.surge);
                }
            });
            ui.horizontal(|ui| {
                let mut on = r.new_patterns.is_some();
                ui.checkbox(&mut on, tr("A message pattern the log has not had before")).on_hover_text(tr("Compared with the message patterns of the last 32 MB before the alerts started; numbers, IDs and times do not make a pattern new."));
                let s = ui.checkbox(&mut ui_state.serious, tr("only on warning and error lines"));
                if on && s.changed() || on != r.new_patterns.is_some() {
                    r.new_patterns = on.then_some(ui_state.serious);
                }
            });
            ui.horizontal(|ui| {
                let mut on = r.slow.is_some();
                ui.checkbox(&mut on, "");
                let slow = &mut ui_state.slow;
                let changed = with_fields(ui, tr("A request that takes longer than {s} seconds"), |ui, _| ui.add(egui::DragValue::new(&mut *slow).range(0.001..=3600.0).speed(0.1)));
                if on && changed || on != r.slow.is_some() {
                    r.slow = on.then_some(ui_state.slow);
                }
                let durations = a.and_then(|a| a.watcher.as_ref()).and_then(|w| w.try_lock().ok().and_then(|w| w.has_durations()));
                if r.slow.is_some() && durations == Some(false) {
                    ui.colored_label(super::theme::warn_text(ui), tr("This log has no request times."));
                }
            });
            if r != rules {
                set_rules = Some(r);
            }
            ui.horizontal(|ui| {
                match ui_state.muted {
                    None => {
                        ui.label(tr("Mute:"));
                        let now = Instant::now();
                        if ui.small_button(tr("15 minutes")).clicked() {
                            mute = Some(Some(Some(now + Duration::from_secs(15 * 60))));
                        }
                        if ui.small_button(tr("1 hour")).clicked() {
                            mute = Some(Some(Some(now + Duration::from_secs(3600))));
                        }
                        if ui.small_button(tr("Until I resume")).clicked() {
                            mute = Some(Some(None));
                        }
                    }
                    Some(until) => {
                        let text = match until {
                            Some(t) => {
                                let mins = t.saturating_duration_since(Instant::now()).as_secs().div_ceil(60);
                                trf("Muted for {n} more minutes: the lines are listed, not announced.", &[("n", &mins.to_string())])
                            }
                            None => tr("Muted: the lines are listed, not announced.").to_string(),
                        };
                        ui.colored_label(super::theme::warn_text(ui), text);
                        if ui.small_button(tr("Resume")).clicked() {
                            mute = Some(None);
                        }
                    }
                }
            });
            ui.separator();
            let Some(a) = a else { return };
            ui.horizontal(|ui| {
                ui.strong(trf("{n} lines matched", &[("n", &fmt_count(a.total))]));
                if a.total as usize > a.hits.len() {
                    ui.weak(trf("(the last {n} are listed)", &[("n", &fmt_count(a.hits.len() as u64))]));
                }
                if a.total > 0 && ui.small_button(tr("Clear")).clicked() {
                    clear = true;
                }
            });
            let font = egui::FontId::monospace(13.0);
            let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font)) + 4.0;
            let n = a.hits.len();
            egui::ScrollArea::both().id_salt("alert-hits").auto_shrink([false, false]).stick_to_bottom(true).show_rows(ui, row_h, n, |ui, range| {
                for h in a.hits.range(range) {
                    let resp = ui.add(egui::Button::selectable(false, egui::RichText::new(&h.text).font(font.clone())).wrap_mode(egui::TextWrapMode::Extend));
                    if resp.on_hover_text(tr("Click: go to the line")).clicked() {
                        goto = Some(h.offset);
                    }
                }
            });
        });
        let s = &mut self.alerts;
        s.open = open;
        if let Some(q) = add {
            match self.add_alert(q) {
                Ok(()) => {
                    self.alerts.error = None;
                    self.alerts.draft.pattern.clear();
                }
                Err(e) => self.alerts.error = Some(e),
            }
        }
        if let Some(i) = remove {
            self.remove_alert(i);
        }
        if let Some(m) = mute {
            self.alerts.muted = m;
        }
        if let Some(r) = set_rules {
            if let Err(e) = self.set_alert_rules(r) {
                self.alerts.error = Some(e);
            }
        }
        let Some(d) = self.docs.get_mut(self.active) else {
            return;
        };
        if follow {
            d.follow = true;
        }
        if let Some(a) = d.alerts.as_mut() {
            if clear {
                a.hits.clear();
                a.total = 0;
            }
            a.unseen = 0;
        }
        if let Some(off) = goto.filter(|&o| o < d.buf.len()) {
            d.goto_offset(off);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_and_options_are_kept_as_lines() {
        let q = Query {
            pattern: "ERROR|FATAL".into(),
            regex: true,
            case_sensitive: true,
            whole_word: false,
            dot_all: false,
        };
        assert_eq!(query_line(&q), "rc|ERROR|FATAL");
        assert_eq!(parse_query_line("rc|ERROR|FATAL"), Some(q));
        assert_eq!(
            parse_query_line("w|timeout").map(|q| (q.regex, q.case_sensitive, q.whole_word)),
            Some((false, false, true))
        );
        assert_eq!(parse_query_line("r|"), None);
        let mut ui = AlertsUi::default();
        assert_eq!(ui.options_line(), "110");
        ui.set_options_line("011");
        assert_eq!(
            (ui.notify, ui.sound, ui.background_only),
            (false, true, true)
        );
        for i in 0..20 {
            ui.remember(&Query {
                pattern: format!("p{i}"),
                ..Default::default()
            });
        }
        ui.remember(&Query {
            pattern: "p5".into(),
            ..Default::default()
        });
        assert_eq!(ui.recent.len(), RECENT_MAX);
        assert_eq!(ui.recent[0].pattern, "p5");
    }
}
