//! Log comparison: two logs, or two time ranges of one (before and after a deploy), side by
//! side. Each message pattern ([`crate::patterns::template`]) gets its lines and share of the
//! lines on both sides, and the patterns that are new and those that are gone stand out; web
//! server logs also get their 4xx and 5xx rates and request time percentiles. What a side has
//! no data for is N/A, never 0.

use std::collections::{HashMap, VecDeque};
use std::io;

use crate::jobs::{CancelToken, Progress};
use crate::lines::LineReader;
use crate::logformat::{self, Split, Splitter};
use crate::loglevel::Level;
use crate::patterns;
use crate::text::TextBuf;

/// Most patterns kept per side; the lines of others are counted together.
const TEMPLATES_MAX: usize = patterns::TEMPLATES_MAX;
/// Bytes of a line looked at.
const LINE_MAX: usize = 4096;
/// Lines at either end of a side looked at for its first and last time.
const TIME_LINES: usize = 64;

/// Request time buckets: 100 per factor of e (about 1 % apart), from 1 µs to about 7 hours.
const BUCKETS_PER_E: f64 = 100.0;
const BUCKETS: usize = 2400;

/// Request times, as a histogram of about 1 % buckets (the same memory for any number).
#[derive(Clone, Debug)]
pub struct Latency {
    buckets: Vec<u64>,
    pub n: u64,
}

impl Default for Latency {
    fn default() -> Self {
        Latency {
            buckets: vec![0; BUCKETS],
            n: 0,
        }
    }
}

impl Latency {
    pub fn add(&mut self, secs: f64) {
        let us = (secs * 1e6).max(1.0);
        let i = ((us.ln() * BUCKETS_PER_E) as usize).min(BUCKETS - 1);
        self.buckets[i] += 1;
        self.n += 1;
    }

    /// The `q` quantile (0 to 1) in seconds, to about 1 %; `None` without request times.
    pub fn quantile(&self, q: f64) -> Option<f64> {
        if self.n == 0 {
            return None;
        }
        let rank = ((q * self.n as f64).ceil() as u64).clamp(1, self.n);
        let mut seen = 0;
        for (i, &c) in self.buckets.iter().enumerate() {
            seen += c;
            if seen >= rank {
                return Some(((i as f64 + 0.5) / BUCKETS_PER_E).exp() / 1e6);
            }
        }
        None
    }
}

/// One side of a comparison: a document and the bytes of it to read (line starts).
pub struct Side<'a> {
    pub buf: &'a TextBuf,
    pub range: (u64, u64),
}

/// A web server log's requests on one side.
#[derive(Clone, Debug, Default)]
pub struct Web {
    pub requests: u64,
    pub client_errors: u64,
    pub server_errors: u64,
    /// `None` when the format has no request times.
    pub latency: Option<Latency>,
}

impl Web {
    /// 4xx responses, per cent of the requests.
    pub fn client_rate(&self) -> Option<f64> {
        share(self.client_errors, self.requests)
    }

    /// 5xx responses, per cent of the requests.
    pub fn server_rate(&self) -> Option<f64> {
        share(self.server_errors, self.requests)
    }

    pub fn quantile(&self, q: f64) -> Option<f64> {
        self.latency.as_ref()?.quantile(q)
    }
}

#[derive(Clone, Debug)]
struct Tpl {
    count: u64,
    level: Option<Level>,
    first: u64,
}

/// What one side holds.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub lines: u64,
    /// Lines of patterns beyond the most kept.
    pub other: u64,
    pub range: (u64, u64),
    /// The first and last timestamps, as the lines write them.
    pub first_time: Option<String>,
    pub last_time: Option<String>,
    /// For a web server log.
    pub web: Option<Web>,
    templates: HashMap<String, Tpl>,
}

impl Stats {
    /// Different message patterns.
    pub fn patterns(&self) -> usize {
        self.templates.len()
    }
}

/// A message pattern on both sides.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub text: String,
    pub level: Option<Level>,
    pub a: u64,
    pub b: u64,
    /// Its first line on each side (to go to an example).
    pub a_first: Option<u64>,
    pub b_first: Option<u64>,
}

/// Which rows to show, and in what order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum View {
    /// The biggest changes in share first.
    #[default]
    Changes,
    /// Only on side B, most lines first.
    New,
    /// Only on side A, most lines first.
    Gone,
    /// All, most lines first.
    All,
}

#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub a: Stats,
    pub b: Stats,
    /// Most lines (both sides together) first.
    pub rows: Vec<Row>,
}

/// `n` per cent of `of` (`None` when `of` is 0).
pub fn share(n: u64, of: u64) -> Option<f64> {
    if of == 0 {
        return None;
    }
    Some(n as f64 * 100.0 / of as f64)
}

impl Comparison {
    pub fn share_a(&self, r: &Row) -> Option<f64> {
        share(r.a, self.a.lines)
    }

    pub fn share_b(&self, r: &Row) -> Option<f64> {
        share(r.b, self.b.lines)
    }

    /// The change of a pattern's share, in percentage points.
    pub fn delta(&self, r: &Row) -> Option<f64> {
        Some(self.share_b(r)? - self.share_a(r)?)
    }

    /// The rows of `view`, in its order.
    pub fn view(&self, view: View) -> Vec<&Row> {
        let mut v: Vec<&Row> = match view {
            View::New => self.rows.iter().filter(|r| r.a == 0).collect(),
            View::Gone => self.rows.iter().filter(|r| r.b == 0).collect(),
            View::Changes | View::All => self.rows.iter().collect(),
        };
        match view {
            View::Changes => v.sort_by(|x, y| {
                let d = |r: &Row| self.delta(r).map_or(0.0, f64::abs);
                d(y).total_cmp(&d(x)).then((y.a + y.b).cmp(&(x.a + x.b)))
            }),
            View::New => v.sort_by_key(|r| std::cmp::Reverse(r.b)),
            View::Gone => v.sort_by_key(|r| std::cmp::Reverse(r.a)),
            View::All => {}
        }
        v
    }
}

/// The lines from the time `from` up to the time `to`, `to` not included, so two ranges that
/// meet at a time share no line (either may be open). A `to` without a date is on `from`'s day
/// (the next day when it is earlier).
pub fn time_span(
    buf: &TextBuf,
    from: Option<crate::timestamp::Stamp>,
    to: Option<crate::timestamp::Stamp>,
    cancel: &CancelToken,
) -> Result<(u64, u64), crate::timestamp::TimeError> {
    let to = match (from, to) {
        // Two times of day: one earlier than the other is past midnight.
        (Some(f), Some(t)) if !f.has_date && !t.has_date && t.ms < f.ms => {
            Some(crate::timestamp::Stamp {
                ms: t.ms + 86_400_000,
                ..t
            })
        }
        (Some(f), Some(t)) => Some(crate::timestamp::rebase(t, f)),
        (_, t) => t,
    };
    let start = match from {
        Some(t) => crate::timestamp::find_time(buf, t, cancel)?,
        None => 0,
    };
    let end = match to {
        Some(t) => crate::timestamp::find_time(buf, t, cancel)?,
        None => buf.len(),
    };
    Ok((start, end.max(start)))
}

/// Reads one side.
fn side(
    s: &Side,
    cancel: &CancelToken,
    progress: Option<&Progress>,
    done_before: u64,
) -> io::Result<Option<Stats>> {
    let buf = s.buf;
    if buf.codec.unit() != 1 {
        return Err(io::Error::other("Comparing logs needs UTF-8 files"));
    }
    let (start, end) = (s.range.0.min(buf.len()), s.range.1.min(buf.len()));
    let format = logformat::detect(buf)?.filter(|f| f.has_requests());
    let mut sp = format.as_ref().map(Splitter::new);
    let mut st = Stats {
        range: (start, end),
        web: format.as_ref().map(|f| Web {
            latency: f.has_durations().then(Latency::default),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut last_starts = VecDeque::with_capacity(TIME_LINES);
    let mut r = LineReader::at(buf, start);
    while let Some((off, line)) = r.next()? {
        if off >= end {
            break;
        }
        st.lines += 1;
        if st.first_time.is_none() && st.lines as usize <= TIME_LINES {
            st.first_time = crate::timestamp::stamp_text_at(buf, off);
        }
        if last_starts.len() == TIME_LINES {
            last_starts.pop_front();
        }
        last_starts.push_back(off);
        let cut = &line[..line.len().min(LINE_MAX)];
        let (text, level) = patterns::template(cut);
        if let Some(t) = st.templates.get_mut(&text) {
            t.count += 1;
        } else if st.templates.len() < TEMPLATES_MAX {
            st.templates.insert(
                text,
                Tpl {
                    count: 1,
                    level,
                    first: off,
                },
            );
        } else {
            st.other += 1;
        }
        if let (Some(sp), Some(w)) = (sp.as_mut(), st.web.as_mut()) {
            if sp.split(line) == Split::Row {
                let (status, secs) = sp.request(line);
                w.requests += 1;
                w.client_errors += (400..500).contains(&status) as u64;
                w.server_errors += (500..600).contains(&status) as u64;
                if let (Some(l), Some(s)) = (w.latency.as_mut(), secs) {
                    l.add(s);
                }
            }
        }
        if st.lines.is_multiple_of(4096) {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            if let Some(p) = progress {
                p.set_done(done_before + off - start);
            }
        }
    }
    st.last_time = last_starts
        .iter()
        .rev()
        .find_map(|&ls| crate::timestamp::stamp_text_at(buf, ls));
    Ok(Some(st))
}

/// Compares side `a` (before) with side `b` (after). `None` when cancelled.
pub fn compare(
    a: &Side,
    b: &Side,
    cancel: &CancelToken,
    progress: Option<&Progress>,
) -> io::Result<Option<Comparison>> {
    let len = |s: &Side| s.range.1.min(s.buf.len()).saturating_sub(s.range.0);
    if let Some(p) = progress {
        p.set_total(len(a) + len(b));
    }
    let Some(sa) = side(a, cancel, progress, 0)? else {
        return Ok(None);
    };
    let Some(sb) = side(b, cancel, progress, len(a))? else {
        return Ok(None);
    };
    let mut rows: HashMap<&str, Row> = HashMap::new();
    for (text, t) in &sa.templates {
        rows.insert(
            text,
            Row {
                text: text.clone(),
                level: t.level,
                a: t.count,
                b: 0,
                a_first: Some(t.first),
                b_first: None,
            },
        );
    }
    for (text, t) in &sb.templates {
        let r = rows.entry(text).or_insert_with(|| Row {
            text: text.clone(),
            level: t.level,
            a: 0,
            b: 0,
            a_first: None,
            b_first: None,
        });
        r.b = t.count;
        r.b_first = Some(t.first);
    }
    let mut rows: Vec<Row> = rows.into_values().collect();
    rows.sort_by(|x, y| (y.a + y.b).cmp(&(x.a + x.b)).then(x.text.cmp(&y.text)));
    Ok(Some(Comparison { a: sa, b: sb, rows }))
}

/// `n` with thousands separated by commas.
fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A request time: "12.3 ms", "250 ms", "1.25 s".
pub fn secs_text(s: f64) -> String {
    if s >= 1.0 {
        format!("{s:.2} s")
    } else if s >= 0.01 {
        format!("{:.0} ms", s * 1000.0)
    } else {
        format!("{:.1} ms", s * 1000.0)
    }
}

pub fn pct_text(p: f64) -> String {
    format!("{p:.2} %")
}

/// A change in percentage points, with its sign.
pub fn pp_text(d: f64) -> String {
    format!("{}{:.2} pp", if d >= 0.0 { "+" } else { "−" }, d.abs())
}

/// A relative change ("+20.0 %"), N/A from nothing.
fn rel_text(a: f64, b: f64, na: &str) -> String {
    if a <= 0.0 {
        return na.to_string();
    }
    let d = (b - a) * 100.0 / a;
    format!("{}{:.1} %", if d >= 0.0 { "+" } else { "−" }, d.abs())
}

/// Text as Markdown code in a table cell.
fn code(s: &str) -> String {
    let s = s.replace('|', "\\|");
    if s.contains('`') {
        format!("`` {s} ``")
    } else {
        format!("`{s}`")
    }
}

fn level_text(l: Option<Level>) -> &'static str {
    l.map(Level::name).unwrap_or_default()
}

impl Comparison {
    /// The comparison as a Markdown report: a summary table, then the new and gone patterns
    /// and the biggest changes, `top` rows each. `tr` translates the words (as the app's
    /// interface does; the command line keeps them English).
    pub fn markdown(
        &self,
        a_name: &str,
        b_name: &str,
        top: usize,
        tr: &dyn Fn(&'static str) -> String,
    ) -> String {
        let na = tr("N/A");
        let opt = |v: Option<String>| v.unwrap_or_else(|| na.clone());
        let mut s = format!("# {}\n\n", tr("Log comparison"));
        s.push_str(&format!(
            "| | A: {} | B: {} | {} |\n| --- | ---: | ---: | ---: |\n",
            a_name.replace('|', "\\|"),
            b_name.replace('|', "\\|"),
            tr("Change")
        ));
        let (a, b) = (&self.a, &self.b);
        s.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            tr("Lines"),
            count(a.lines),
            count(b.lines),
            rel_text(a.lines as f64, b.lines as f64, &na)
        ));
        let span = |st: &Stats| match (&st.first_time, &st.last_time) {
            (Some(f), Some(l)) => format!("{f} – {l}"),
            _ => na.clone(),
        };
        s.push_str(&format!(
            "| {} | {} | {} | |\n",
            tr("Time"),
            span(a),
            span(b)
        ));
        let (pa, pb) = (a.patterns() as i64, b.patterns() as i64);
        s.push_str(&format!(
            "| {} | {} | {} | {}{} |\n",
            tr("Message patterns"),
            count(pa as u64),
            count(pb as u64),
            if pb >= pa { "+" } else { "−" },
            (pb - pa).abs()
        ));
        if a.web.is_some() || b.web.is_some() {
            let req = |st: &Stats| st.web.as_ref().map(|w| w.requests);
            s.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                tr("Requests"),
                opt(req(a).map(count)),
                opt(req(b).map(count)),
                match (req(a), req(b)) {
                    (Some(x), Some(y)) => rel_text(x as f64, y as f64, &na),
                    _ => na.clone(),
                }
            ));
            type Rate = fn(&Web) -> Option<f64>;
            for (label, f) in [("4xx", Web::client_rate as Rate), ("5xx", Web::server_rate)] {
                let (x, y) = (a.web.as_ref().and_then(f), b.web.as_ref().and_then(f));
                s.push_str(&format!(
                    "| {label} | {} | {} | {} |\n",
                    opt(x.map(pct_text)),
                    opt(y.map(pct_text)),
                    opt(x.zip(y).map(|(x, y)| pp_text(y - x)))
                ));
            }
            for (label, q) in [("p50", 0.5), ("p95", 0.95), ("p99", 0.99)] {
                let (x, y) = (
                    a.web.as_ref().and_then(|w| w.quantile(q)),
                    b.web.as_ref().and_then(|w| w.quantile(q)),
                );
                s.push_str(&format!(
                    "| {label} | {} | {} | {} |\n",
                    opt(x.map(secs_text)),
                    opt(y.map(secs_text)),
                    match (x, y) {
                        (Some(x), Some(y)) => rel_text(x, y, &na),
                        _ => na.clone(),
                    }
                ));
            }
        }
        let more = |s: &mut String, n: usize| {
            if n > top {
                s.push_str(&format!(
                    "\n{}\n",
                    tr("And {n} more.").replace("{n}", &count((n - top) as u64))
                ));
            }
        };
        for (view, title) in [
            (View::New, tr("New patterns (only in B)")),
            (View::Gone, tr("Gone patterns (only in A)")),
        ] {
            let rows = self.view(view);
            s.push_str(&format!("\n## {title}\n\n"));
            if rows.is_empty() {
                s.push_str(&tr("None."));
                s.push('\n');
                continue;
            }
            s.push_str(&format!(
                "| {} | {} | {} | {} |\n| ---: | ---: | --- | --- |\n",
                tr("Lines"),
                tr("Share"),
                tr("Level"),
                tr("Message pattern")
            ));
            for r in rows.iter().take(top) {
                let (n, sh) = if view == View::New {
                    (r.b, self.share_b(r))
                } else {
                    (r.a, self.share_a(r))
                };
                s.push_str(&format!(
                    "| {} | {} | {} | {} |\n",
                    count(n),
                    opt(sh.map(pct_text)),
                    level_text(r.level),
                    code(&r.text)
                ));
            }
            more(&mut s, rows.len());
        }
        let rows: Vec<&Row> = self
            .view(View::Changes)
            .into_iter()
            .filter(|r| r.a > 0 && r.b > 0)
            .collect();
        s.push_str(&format!("\n## {}\n\n", tr("Biggest changes in share")));
        if rows.is_empty() {
            s.push_str(&tr("None."));
            s.push('\n');
        } else {
            s.push_str(&format!(
                "| A | B | {} A | {} B | {} | {} | {} |\n| ---: | ---: | ---: | ---: | ---: | --- | --- |\n",
                tr("Share"),
                tr("Share"),
                tr("Change"),
                tr("Level"),
                tr("Message pattern")
            ));
            for r in rows.iter().take(top) {
                s.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} | {} |\n",
                    count(r.a),
                    count(r.b),
                    opt(self.share_a(r).map(pct_text)),
                    opt(self.share_b(r).map(pct_text)),
                    opt(self.delta(r).map(pp_text)),
                    level_text(r.level),
                    code(&r.text)
                ));
            }
            more(&mut s, rows.len());
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(text: &str) -> (tempfile::TempDir, TextBuf) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.log");
        std::fs::write(&p, text).unwrap();
        let src = std::sync::Arc::new(
            crate::file::Source::open(&p, crate::file::OpenMode::Auto).unwrap(),
        );
        let idx = crate::index::build_blocking(&src, crate::encoding::Codec::utf8());
        let mut b = TextBuf::new(src, idx, crate::encoding::Codec::utf8());
        b.blocking = true;
        (dir, b)
    }

    fn whole(b: &TextBuf) -> Side<'_> {
        Side {
            buf: b,
            range: (0, b.len()),
        }
    }

    /// Before: 85 requests done, 10 slow queries, 5 cache warm-ups. After: 80 done, 10 slow
    /// queries, 10 timeouts.
    fn app_logs() -> (String, String) {
        let mut a = String::new();
        let mut b = String::new();
        for i in 0..100 {
            let t = format!("2024-05-01 10:{:02}:{:02}", i / 60, i % 60);
            a.push_str(&match i {
                0..85 => format!("{t} INFO request {i} done in {} ms\n", i * 3),
                85..95 => format!("{t} WARN slow query {i} ms\n"),
                _ => format!("{t} INFO cache warmed\n"),
            });
            let t = format!("2024-05-01 11:{:02}:{:02}", i / 60, i % 60);
            b.push_str(&match i {
                0..80 => format!("{t} INFO request {i} done in {} ms\n", i * 3),
                80..90 => format!("{t} WARN slow query {i} ms\n"),
                _ => format!("{t} ERROR db timeout after {} ms\n", 5000 + i),
            });
        }
        (a, b)
    }

    #[test]
    fn patterns_counted_shared_new_and_gone() {
        let (a, b) = app_logs();
        let (_d1, ba) = buf(&a);
        let (_d2, bb) = buf(&b);
        let c = compare(&whole(&ba), &whole(&bb), &CancelToken::new(), None)
            .unwrap()
            .unwrap();
        assert_eq!((c.a.lines, c.b.lines), (100, 100));
        assert_eq!((c.a.patterns(), c.b.patterns()), (3, 3));
        assert!(c.a.web.is_none(), "not a web server log");
        let new = c.view(View::New);
        assert_eq!(new.len(), 1);
        assert_eq!(
            (new[0].a, new[0].b, new[0].level),
            (0, 10, Some(Level::Error))
        );
        assert!(new[0].text.contains("db timeout"), "{}", new[0].text);
        assert_eq!(c.share_a(new[0]), Some(0.0));
        let gone = c.view(View::Gone);
        assert_eq!((gone.len(), gone[0].a), (1, 5));
        // The requests lost 5 points of share; the slow queries kept theirs.
        let changes = c.view(View::Changes);
        let done = changes.iter().find(|r| r.a == 85).unwrap();
        assert_eq!((done.b, c.delta(done)), (80, Some(-5.0)));
        let slow = changes.iter().find(|r| r.a == 10).unwrap();
        assert_eq!(c.delta(slow), Some(0.0));
        assert_eq!(changes.last().map(|r| r.a), Some(10));
        assert_eq!(c.a.first_time.as_deref(), Some("2024-05-01 10:00:00"));
        assert_eq!(c.b.last_time.as_deref(), Some("2024-05-01 11:01:39"));
        // The example line of a pattern is its first on that side.
        let off = new[0].b_first.unwrap() as usize;
        assert!(b[off..].starts_with("2024-05-01 11:01:30 ERROR"));

        let md = c.markdown("before.log", "after.log", 10, &|s| s.to_string());
        assert!(md.starts_with("# Log comparison\n\n| | A: before.log | B: after.log | Change |\n"));
        assert!(md.contains("| Lines | 100 | 100 | +0.0 % |\n"), "{md}");
        assert!(
            md.contains("| Time | 2024-05-01 10:00:00 – 2024-05-01 10:01:39 |"),
            "{md}"
        );
        assert!(
            md.contains("| 10 | 10.00 % | ERROR | `ERROR db timeout after <n> ms` |"),
            "{md}"
        );
        assert!(
            md.contains("| 85 | 80 | 85.00 % | 80.00 % | −5.00 pp | INFO |"),
            "{md}"
        );
        assert!(!md.contains("Requests"), "no web rows for an app log");
    }

    #[test]
    fn two_time_ranges_of_one_log() {
        let (a, b) = app_logs();
        let (_d, buf) = buf(&format!("{a}{b}"));
        let mid = a.len() as u64;
        let c = compare(
            &Side {
                buf: &buf,
                range: (0, mid),
            },
            &Side {
                buf: &buf,
                range: (mid, buf.len()),
            },
            &CancelToken::new(),
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!((c.a.lines, c.b.lines), (100, 100));
        assert_eq!(
            c.view(View::New)[0].b_first,
            Some(mid + b.find("ERROR").unwrap() as u64 - 20)
        );
        // An empty side has no shares: N/A, not 0.
        let c = compare(
            &Side {
                buf: &buf,
                range: (0, mid),
            },
            &Side {
                buf: &buf,
                range: (mid, mid),
            },
            &CancelToken::new(),
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(c.b.lines, 0);
        assert_eq!(c.delta(&c.rows[0]), None);
        let md = c.markdown("a", "b", 5, &|s| s.to_string());
        assert!(
            md.contains("| Time | 2024-05-01 10:00:00 – 2024-05-01 10:01:39 | N/A | |"),
            "{md}"
        );
        assert!(md.contains("| 85 | 85.00 % | INFO |"), "{md}");
        let c = compare(
            &Side {
                buf: &buf,
                range: (mid, mid),
            },
            &Side {
                buf: &buf,
                range: (mid, buf.len()),
            },
            &CancelToken::new(),
            None,
        )
        .unwrap()
        .unwrap();
        let md = c.markdown("a", "b", 5, &|s| s.to_string());
        assert!(md.contains("| Lines | 0 | 100 | N/A |"), "{md}");
    }

    /// Access logs with request times: before, 1 to 100 ms with two 500s and five 404s; after,
    /// 2 to 200 ms with ten 500s.
    #[test]
    fn web_logs_get_error_rates_and_percentiles() {
        let line = |i: u32, status: u16, ms: u32| {
            format!(
                "10.0.0.{} - - [01/May/2024:10:{:02}:{:02} +0000] \"GET /api/{i} HTTP/1.1\" {status} 512 \"-\" \"curl/8\" {}.{:03}\n",
                i % 250,
                i / 60,
                i % 60,
                ms / 1000,
                ms % 1000
            )
        };
        let (mut a, mut b) = (String::new(), String::new());
        for i in 1..=100u32 {
            let sa = match i {
                1 | 2 => 500,
                3..=7 => 404,
                _ => 200,
            };
            a.push_str(&line(i, sa, i));
            b.push_str(&line(i, if i <= 10 { 500 } else { 200 }, i * 2));
        }
        let (_d1, ba) = buf(&a);
        let (_d2, bb) = buf(&b);
        let c = compare(&whole(&ba), &whole(&bb), &CancelToken::new(), None)
            .unwrap()
            .unwrap();
        let (wa, wb) = (c.a.web.as_ref().unwrap(), c.b.web.as_ref().unwrap());
        assert_eq!(
            (wa.requests, wa.client_errors, wa.server_errors),
            (100, 5, 2)
        );
        assert_eq!(
            (wa.server_rate(), wb.server_rate()),
            (Some(2.0), Some(10.0))
        );
        assert_eq!(wb.client_rate(), Some(0.0));
        let near = |x: Option<f64>, want: f64| {
            let x = x.unwrap();
            assert!((x - want).abs() <= want * 0.012, "{x} vs {want}");
        };
        near(wa.quantile(0.5), 0.050);
        near(wa.quantile(0.95), 0.095);
        near(wa.quantile(0.99), 0.099);
        near(wb.quantile(0.5), 0.100);
        near(wb.quantile(0.99), 0.198);
        let md = c.markdown("a", "b", 5, &|s| s.to_string());
        assert!(md.contains("| 5xx | 2.00 % | 10.00 % | +8.00 pp |"), "{md}");
        assert!(md.contains("| 4xx | 5.00 % | 0.00 % | −5.00 pp |"), "{md}");
        assert!(md.contains("| p50 | 50 ms | 100 ms | +"), "{md}");
    }

    /// Ranges that meet at a time share no line: 10:00 to 11:00 ends where 11:00 on starts.
    #[test]
    fn time_spans_take_from_but_not_to() {
        let (a, b) = app_logs();
        let (_d, buf) = buf(&format!("{a}{b}"));
        let mid = a.len() as u64;
        let t = |s: &str| crate::timestamp::parse_input(s);
        let cancel = CancelToken::new();
        assert_eq!(
            time_span(&buf, t("10:00"), t("11:00"), &cancel),
            Ok((0, mid))
        );
        assert_eq!(
            time_span(&buf, t("11:00"), None, &cancel),
            Ok((mid, buf.len()))
        );
        assert_eq!(time_span(&buf, None, None, &cancel), Ok((0, buf.len())));
        // A `to` before `from` is on the next day: past the end of this log.
        assert_eq!(
            time_span(&buf, t("11:00"), t("10:00"), &cancel),
            Ok((mid, buf.len()))
        );
    }

    #[test]
    fn percentages_distinguish_no_requests_from_no_errors() {
        assert_eq!(share(0, 0), None);
        assert_eq!(share(0, 8), Some(0.0));
        assert_eq!(share(1, 8), Some(12.5));
    }

    #[test]
    fn latency_without_times_is_none() {
        let l = Latency::default();
        assert_eq!(l.quantile(0.5), None);
        let w = Web::default();
        assert_eq!((w.server_rate(), w.quantile(0.5)), (None, None));
        assert_eq!(secs_text(0.0123), "12 ms");
        assert_eq!(secs_text(0.0042), "4.2 ms");
        assert_eq!(secs_text(1.5), "1.50 s");
        assert_eq!(code("a|b"), "`a\\|b`");
        assert_eq!(code("a`b"), "`` a`b ``");
    }
}
