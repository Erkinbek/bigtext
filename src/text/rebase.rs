//! Undo history carried over a save.
//!
//! A [`Swap`] holds pieces of the file the document was opened from, and a save replaces that
//! file (Windows needs it closed first). [`TextBuf::rebase_history`] rewrites the swaps, on the
//! worker that saves, for the file as saved: what they hold and the saved text has too becomes
//! ranges of the new file, and only the rest (what was deleted) is copied into a new add buffer.

use std::collections::{BTreeMap, VecDeque};

use super::addbuf::AddBuf;
use super::buffer::{Buf, Piece, Swap, SwapKind, TextBuf};
use crate::jobs::CancelToken;

/// Most pieces the rewritten history may hold (40 bytes each).
const PIECES_MAX: usize = 2_000_000;

/// The swaps of undo and redo steps, each list ending with the step that is applied next.
#[derive(Default)]
pub struct History {
    pub undo: Vec<Vec<Swap>>,
    pub redo: Vec<Vec<Swap>>,
}

/// A [`History`] rewritten for the saved file. It holds nothing of the old one.
pub struct Rebased {
    /// The newest steps of each list; fewer than there were when `limited`.
    pub history: History,
    /// Steps were left out: they would take too much memory (or could not be read).
    pub limited: bool,
    /// Length of the saved text the steps are for.
    pub len: u64,
    pub(super) add: AddBuf,
}

/// The history cannot be taken further.
struct Stop;

/// A range of one of the old buffers, with its newline count when it is known.
#[derive(Clone, Copy)]
struct Span {
    buf: Buf,
    start: u64,
    len: u64,
    nl: Option<(u64, bool)>,
}

impl From<Piece> for Span {
    fn from(p: Piece) -> Span {
        Span {
            buf: p.buf,
            start: p.start,
            len: p.len,
            nl: Some((p.nl, p.exact)),
        }
    }
}

/// Where a range of an old buffer is now.
#[derive(Clone, Copy)]
struct Place {
    len: u64,
    buf: Buf,
    start: u64,
}

/// Ranges of one old buffer by their start; they do not overlap.
type Places = BTreeMap<u64, Place>;

/// The place holding `pos` with the start of its range, or where the next range starts.
fn find(places: &Places, pos: u64) -> Result<(u64, Place), Option<u64>> {
    if let Some((&s, &p)) = places.range(..=pos).next_back() {
        if pos < s + p.len {
            return Ok((s, p));
        }
    }
    Err(places.range(pos..).next().map(|(&s, _)| s))
}

struct Rebase<'a> {
    old: &'a TextBuf,
    orig: Places,
    typed: Places,
    add: AddBuf,
    max_bytes: u64,
    pieces: usize,
}

impl Rebase<'_> {
    fn places(&mut self, buf: Buf) -> &mut Places {
        match buf {
            Buf::Orig => &mut self.orig,
            Buf::Add => &mut self.typed,
        }
    }

    /// The saved text is the new file: its pieces are ranges of that.
    fn seed(&mut self) {
        let mut at = 0;
        for p in self.old.pieces() {
            let places = self.places(p.buf);
            let (mut pos, end) = (p.start, p.start + p.len);
            while pos < end {
                match find(places, pos) {
                    // Text that is in the document twice: one place is enough.
                    Ok((s, known)) => pos = s + known.len,
                    Err(next) => {
                        let to = next.unwrap_or(end).min(end);
                        places.insert(
                            pos,
                            Place {
                                len: to - pos,
                                buf: Buf::Orig,
                                start: at + (pos - p.start),
                            },
                        );
                        pos = to;
                    }
                }
            }
            at += p.len;
        }
    }

    /// Copies a range that is not in the saved text.
    fn copy(&mut self, buf: Buf, start: u64, len: u64) -> Result<(), Stop> {
        if self.add.len() + len > self.max_bytes {
            return Err(Stop);
        }
        let mut bytes = vec![0; len as usize];
        self.old.read_buf(buf, start, &mut bytes).ok_or(Stop)?;
        let to = self.add.push_owned(bytes);
        self.places(buf).insert(
            start,
            Place {
                len,
                buf: Buf::Add,
                start: to,
            },
        );
        Ok(())
    }

    /// The pieces that hold the text of `spans` now.
    fn resolve(&mut self, spans: VecDeque<Span>) -> Result<Vec<Piece>, Stop> {
        let mut out: Vec<Piece> = Vec::with_capacity(spans.len());
        for s in spans {
            let (mut pos, end) = (s.start, s.start + s.len);
            while pos < end {
                let (from, place) = match find(self.places(s.buf), pos) {
                    Ok(found) => found,
                    Err(next) => {
                        self.copy(s.buf, pos, next.unwrap_or(end).min(end) - pos)?;
                        continue;
                    }
                };
                let len = end.min(from + place.len) - pos;
                let start = place.start + (pos - from);
                // UTF-16 line breaks are counted by units: a text moved by an odd number of
                // bytes (a file with a stray byte) would be cut inside them.
                if self.old.codec.unit() == 2 && (start ^ pos) & 1 == 1 {
                    return Err(Stop);
                }
                let whole = s.nl.filter(|_| len == s.len);
                let (nl, exact) = match (place.buf, whole) {
                    (_, Some((nl, true))) => (nl, true),
                    (Buf::Add, _) => {
                        let bytes = self.add.slice(start, start + len);
                        (self.old.codec.count_nl(bytes, start), true)
                    }
                    (Buf::Orig, Some(estimate)) => estimate,
                    (Buf::Orig, None) => {
                        let p = self.old.make_piece(s.buf, pos, len);
                        (p.nl, p.exact)
                    }
                };
                pos += len;
                match out.last_mut() {
                    Some(last)
                        if last.buf == place.buf
                            && last.start + last.len == start
                            && (place.buf == Buf::Orig
                                || self.add.contiguous(last.start, start + len)) =>
                    {
                        last.len += len;
                        last.nl += nl;
                        last.exact &= exact;
                    }
                    _ => out.push(Piece {
                        buf: place.buf,
                        start,
                        len,
                        nl,
                        exact,
                    }),
                }
            }
        }
        self.pieces += out.len();
        if self.pieces > PIECES_MAX {
            return Err(Stop);
        }
        Ok(out)
    }

    /// Rewrites `swap`, which takes `doc` a step back or (`forward`) on, and applies it there.
    fn swap(&mut self, doc: &mut TextBuf, swap: &Swap, forward: bool) -> Result<Swap, Stop> {
        let mut swap = swap.clone();
        // Exact again after this, if an earlier save rewrote it.
        doc.step(&mut swap, forward);
        let (at, removed, inserted) = match swap.0 {
            SwapKind::Splice {
                at,
                removed,
                inserted,
            } => (doc.offset_of_piece(at), removed, inserted),
            SwapKind::Whole { before, after } => (
                0,
                before.iter().map(|(_, p)| p).collect(),
                after.iter().map(|(_, p)| p).collect(),
            ),
            SwapKind::Range { .. } => unreachable!("a step makes it exact"),
        };
        let mut removed: VecDeque<Span> = removed.into_iter().map(Span::from).collect();
        let mut inserted: VecDeque<Span> = inserted.into_iter().map(Span::from).collect();
        let at = at + trim(&mut removed, &mut inserted);
        Ok(Swap(SwapKind::Range {
            at,
            removed: self.resolve(removed)?,
            inserted: self.resolve(inserted)?,
        }))
    }

    /// Rewrites the steps from the next one on, as far as the limits allow.
    fn steps(
        &mut self,
        steps: &[Vec<Swap>],
        forward: bool,
        cancel: &CancelToken,
    ) -> (Vec<Vec<Swap>>, bool) {
        let mut doc = self.old.clone();
        let mut out = Vec::with_capacity(steps.len());
        for step in steps.iter().rev() {
            if cancel.is_cancelled() {
                break;
            }
            let swaps: Result<Vec<Swap>, Stop> = if forward {
                step.iter().map(|s| self.swap(&mut doc, s, true)).collect()
            } else {
                step.iter()
                    .rev()
                    .map(|s| self.swap(&mut doc, s, false))
                    .collect()
            };
            let Ok(mut swaps) = swaps else { break };
            if !forward {
                swaps.reverse();
            }
            out.push(swaps);
        }
        out.reverse();
        let limited = out.len() < steps.len();
        (out, limited)
    }
}

/// Takes the text both sides start and end with off them; returns the length at the start.
fn trim(a: &mut VecDeque<Span>, b: &mut VecDeque<Span>) -> u64 {
    let mut skipped = 0;
    while let (Some(x), Some(y)) = (a.front(), b.front()) {
        if x.buf != y.buf || x.start != y.start {
            break;
        }
        let n = x.len.min(y.len);
        skipped += n;
        for side in [&mut *a, &mut *b] {
            let s = &mut side[0];
            if s.len == n {
                side.pop_front();
            } else {
                s.start += n;
                s.len -= n;
                s.nl = None;
            }
        }
    }
    while let (Some(x), Some(y)) = (a.back(), b.back()) {
        if x.buf != y.buf || x.start + x.len != y.start + y.len {
            break;
        }
        let n = x.len.min(y.len);
        for side in [&mut *a, &mut *b] {
            let s = side.back_mut().expect("both have a last span");
            if s.len == n {
                side.pop_back();
            } else {
                s.len -= n;
                s.nl = None;
            }
        }
    }
    skipped
}

impl TextBuf {
    /// Rewrites `history` for a file holding exactly this text (a snapshot: reads block). At
    /// most `max_bytes` of deleted text are copied; the oldest steps past that are left out.
    pub fn rebase_history(
        &self,
        history: &History,
        max_bytes: u64,
        cancel: &CancelToken,
    ) -> Rebased {
        let mut r = Rebase {
            old: self,
            orig: Places::new(),
            typed: Places::new(),
            add: AddBuf::default(),
            max_bytes,
            pieces: 0,
        };
        r.seed();
        let (undo, undo_limited) = r.steps(&history.undo, false, cancel);
        let (redo, redo_limited) = r.steps(&history.redo, true, cancel);
        Rebased {
            // Nothing points into it then: a step that was given up may have copied text.
            add: if undo.is_empty() && redo.is_empty() {
                AddBuf::default()
            } else {
                r.add
            },
            history: History { undo, redo },
            limited: undo_limited || redo_limited,
            len: self.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::{Codec, Encoding, NlByte};
    use crate::file::{OpenMode, Source};
    use crate::index;
    use std::io::Write;
    use std::sync::Arc;

    const MAX: u64 = 1 << 30;

    fn open(data: &[u8], codec: Codec) -> (tempfile::NamedTempFile, TextBuf) {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(data).unwrap();
        f.flush().unwrap();
        let src = Arc::new(Source::open(f.path(), OpenMode::Auto).unwrap());
        let idx = index::build_blocking(&src, codec);
        let mut t = TextBuf::new(src, idx, codec);
        t.blocking = true;
        (f, t)
    }

    fn bytes(t: &TextBuf) -> Vec<u8> {
        t.read(0..t.len()).unwrap().into_owned()
    }

    /// A document with its history, "saved" by writing its text to a new file.
    struct Doc {
        _file: tempfile::NamedTempFile,
        buf: TextBuf,
        history: History,
    }

    impl Doc {
        fn new(data: &[u8]) -> Doc {
            Doc::with(data, Codec::utf8())
        }

        fn with(data: &[u8], codec: Codec) -> Doc {
            let (_file, buf) = open(data, codec);
            Doc {
                _file,
                buf,
                history: History::default(),
            }
        }

        fn edit(&mut self, range: std::ops::Range<u64>, text: &[u8]) {
            let s = self.buf.replace(range, text);
            self.push(vec![s]);
        }

        fn push(&mut self, swaps: Vec<Swap>) {
            self.history.redo.clear();
            self.history.undo.push(swaps);
        }

        fn undo(&mut self) -> bool {
            let Some(mut g) = self.history.undo.pop() else {
                return false;
            };
            for s in g.iter_mut().rev() {
                self.buf.step(s, false);
            }
            self.history.redo.push(g);
            true
        }

        fn redo(&mut self) -> bool {
            let Some(mut g) = self.history.redo.pop() else {
                return false;
            };
            for s in &mut g {
                self.buf.step(s, true);
            }
            self.history.undo.push(g);
            true
        }

        fn save(&mut self, max: u64) -> bool {
            let r = self
                .buf
                .rebase_history(&self.history, max, &CancelToken::new());
            assert!(r.add.len() <= max);
            let (file, buf) = open(&bytes(&self.buf), self.buf.codec);
            self._file = file;
            self.buf = buf;
            let limited = r.limited;
            self.history = self.buf.adopt(r);
            limited
        }

        fn check(&self, model: &[u8]) {
            assert_eq!(bytes(&self.buf), model);
            let nl = self.buf.codec.count_nl(model, 0);
            assert_eq!(self.buf.line_count(), (nl + 1, true));
        }
    }

    #[test]
    fn cutting_everything_is_undone_after_a_save() {
        let text = b"one\ntwo\nthree\n";
        let mut d = Doc::new(text);
        d.edit(0..14, b"");
        assert!(!d.save(MAX));
        d.check(b"");
        assert!(d.undo());
        d.check(text);
        assert!(!d.undo());
        assert!(d.redo());
        d.check(b"");
        // Saved again with the text back: the redo is carried over too.
        assert!(d.undo());
        assert!(!d.save(MAX));
        d.check(text);
        assert!(d.redo());
        d.check(b"");
    }

    /// Only the deleted text is copied, not the rest of the file around it.
    #[test]
    fn a_save_copies_only_what_is_gone() {
        let text = "0123456789\n".repeat(1000);
        let mut d = Doc::new(text.as_bytes());
        d.edit(5000..5007, b"typed\n");
        let r = d.buf.rebase_history(&d.history, MAX, &CancelToken::new());
        assert_eq!(r.add.len(), 7);
    }

    /// The newest steps are kept up to the limit, and what is kept still applies.
    #[test]
    fn steps_over_the_limit_are_left_out() {
        let mut d = Doc::new(b"aaaaaaaaaa\nbbb\nccc\n");
        d.edit(0..11, b"");
        d.edit(0..4, b"");
        assert!(d.save(5));
        assert!(d.undo());
        d.check(b"bbb\nccc\n");
        assert!(!d.undo());
        d.edit(0..8, b"");
        assert!(d.save(5));
        assert!(!d.undo());
        assert_eq!(d.buf.add_len(), 0);
    }

    #[test]
    fn utf16_history_keeps_its_line_counts() {
        let codec = Codec::new(Encoding::Utf16Le, NlByte::Lf, 0);
        let text: Vec<u8> = "раз\nдва\nтри\n"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let mut d = Doc::with(&text, codec);
        d.edit(8..16, b"");
        d.save(MAX);
        assert!(d.undo());
        d.check(&text);
    }

    /// Random edits of every kind with undo, redo and saves between them, against a list of the
    /// texts: each step back and on gives the text that was there.
    #[test]
    fn random_edits_and_saves_match_a_model() {
        for seed in 1..=60u64 {
            let mut rng = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let mut next = |n: u64| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng % n
            };
            let base: String = (0..80).map(|i| format!("line {i}\n")).collect();
            let mut d = Doc::new(base.as_bytes());
            let mut texts = vec![base.into_bytes()];
            let mut now = 0usize;
            for _ in 0..150 {
                let len = d.buf.len();
                let a = next(len + 1);
                let b = (a + next(60)).min(len);
                match next(10) {
                    0 | 1 => {
                        assert_eq!(d.undo(), now > 0);
                        now = now.saturating_sub(1);
                    }
                    2 | 3 => {
                        let more = now + 1 < texts.len();
                        assert_eq!(d.redo(), more);
                        now += usize::from(more);
                    }
                    4 => assert!(!d.save(MAX)),
                    kind => {
                        match kind {
                            // A batch, as Replace All and several cursors make.
                            5 => {
                                let mid = a + (b - a) / 2;
                                let batch = d.buf.build_batch(&[
                                    (a..mid, b"<\n".to_vec()),
                                    (mid..b, Vec::new()),
                                ]);
                                let s = d.buf.apply_batch(batch);
                                d.push(vec![s]);
                            }
                            // Text that is in the document twice.
                            6 => {
                                let pieces = d.buf.copy_pieces(a..b);
                                let s = d.buf.insert_pieces(a, pieces);
                                d.push(vec![s]);
                            }
                            // Two swaps in one step, as typing makes.
                            7 => {
                                let s = d.buf.replace(a..a, b"x");
                                let t = d.buf.replace(a + 1..a + 1, b"y\n");
                                d.push(vec![s, t]);
                            }
                            8 => d.edit(0..len, b""),
                            _ => d.edit(a..b, b"new\ntext"),
                        }
                        now += 1;
                        texts.truncate(now);
                        texts.push(bytes(&d.buf));
                    }
                }
                d.check(&texts[now]);
            }
            while d.undo() {
                now -= 1;
                d.check(&texts[now]);
            }
            assert_eq!(now, 0);
            while d.redo() {
                now += 1;
                d.check(&texts[now]);
            }
            assert_eq!(now + 1, texts.len());
        }
    }
}
