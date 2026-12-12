//! Two files compared byte by byte, at the same offsets, as `cmp` does (File → Compare binary
//! files…, `bigtext-cli diff-bytes`). Streamed a megabyte at a time, so the files can be of any
//! size; equal stretches are skipped with a block compare.
//!
//! The differences come as ranges of offsets. Differing bytes with fewer than [`GAP`] equal
//! bytes between them are one range, so a changed record is one difference and not one per
//! byte. Where one file is longer, its tail is a range too: bytes only in that file.

use std::ops::Range;

use crate::diff::LineSource;
use crate::jobs::{CancelToken, Progress};

/// Equal bytes shorter than this between two differing ones join them into one range.
pub const GAP: u64 = 8;
const CHUNK: usize = 1 << 20;

/// What a comparison found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub len_a: u64,
    pub len_b: u64,
    /// Ranges found, also those past the callback's stop.
    pub ranges: u64,
    /// Bytes that differ at the same offset, and the longer file's tail.
    pub differing: u64,
    /// The first differing offset.
    pub first: Option<u64>,
}

impl Summary {
    pub fn same(&self) -> bool {
        self.differing == 0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    /// One of the files could not be read.
    ReadFailed,
}

/// Compares `a` with `b` and gives each range of differences to `each`, in order, until it
/// returns false; the counts in the summary go on to the end.
pub fn compare(
    a: &dyn LineSource,
    b: &dyn LineSource,
    cancel: &CancelToken,
    progress: Option<&Progress>,
    mut each: impl FnMut(Range<u64>) -> bool,
) -> Result<Summary, Stop> {
    let (len_a, len_b) = (a.len(), b.len());
    let common = len_a.min(len_b);
    let mut s = Summary {
        len_a,
        len_b,
        ..Summary::default()
    };
    if let Some(p) = progress {
        p.set_total(common.max(1));
    }
    let mut out = Ranges {
        open: None,
        each: &mut each,
        wanted: true,
    };
    let n0 = CHUNK.min(common as usize);
    let (mut ba, mut bb) = (vec![0u8; n0], vec![0u8; n0]);
    let mut off = 0u64;
    while off < common {
        if cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        let n = (common - off).min(CHUNK as u64) as usize;
        let (xa, xb) = (&mut ba[..n], &mut bb[..n]);
        a.read_into(off, xa).ok_or(Stop::ReadFailed)?;
        b.read_into(off, xb).ok_or(Stop::ReadFailed)?;
        if xa != xb {
            let mut i = 0;
            while i < n {
                i += first_diff(&xa[i..], &xb[i..]);
                if i >= n {
                    break;
                }
                let j = i + xa[i..]
                    .iter()
                    .zip(&xb[i..])
                    .position(|(x, y)| x == y)
                    .unwrap_or(n - i);
                s.differing += (j - i) as u64;
                out.add(off + i as u64..off + j as u64, &mut s);
                i = j;
            }
        }
        off += n as u64;
        if let Some(p) = progress {
            p.set_done(off);
        }
    }
    if len_a != len_b {
        let end = len_a.max(len_b);
        s.differing += end - common;
        out.add(common..end, &mut s);
    }
    if let Some(o) = out.open.take() {
        out.emit(o, &mut s);
    }
    Ok(s)
}

/// The range being built, and where the finished ones go.
struct Ranges<'a, F> {
    open: Option<Range<u64>>,
    each: &'a mut F,
    /// False once `each` asked for no more.
    wanted: bool,
}

impl<F: FnMut(Range<u64>) -> bool> Ranges<'_, F> {
    /// Joins `r` to the open range when it is close, else ends that one.
    fn add(&mut self, r: Range<u64>, s: &mut Summary) {
        s.first.get_or_insert(r.start);
        match &mut self.open {
            Some(o) if r.start - o.end < GAP => o.end = r.end,
            _ => {
                if let Some(o) = self.open.replace(r) {
                    self.emit(o, s);
                }
            }
        }
    }

    fn emit(&mut self, r: Range<u64>, s: &mut Summary) {
        s.ranges += 1;
        if self.wanted {
            self.wanted = (self.each)(r);
        }
    }
}

/// How many bytes at the start of `a` and `b` are equal: 64 at a time while whole blocks are.
fn first_diff(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + 64 <= n && a[i..i + 64] == b[i..i + 64] {
        i += 64;
    }
    while i < n && a[i] == b[i] {
        i += 1;
    }
    i
}

/// Up to `max` bytes as hex pairs, with "…" when there are more.
pub fn hex_preview(bytes: &[u8], max: usize) -> String {
    let mut s = bytes
        .iter()
        .take(max)
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ");
    if bytes.len() > max {
        s.push_str(" …");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::Source;

    struct Mem(Vec<u8>);

    impl LineSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_into(&self, off: u64, out: &mut [u8]) -> Option<()> {
            let s = off as usize;
            out.copy_from_slice(self.0.get(s..s + out.len())?);
            Some(())
        }
    }

    fn run(a: &[u8], b: &[u8]) -> (Vec<Range<u64>>, Summary) {
        let mut v = Vec::new();
        let s = compare(
            &Mem(a.to_vec()),
            &Mem(b.to_vec()),
            &CancelToken::new(),
            None,
            |r| {
                v.push(r);
                true
            },
        )
        .unwrap();
        (v, s)
    }

    #[test]
    fn the_same_bytes_have_no_differences() {
        let (v, s) = run(b"MZ\x90\0abc", b"MZ\x90\0abc");
        assert!(v.is_empty() && s.same());
        assert_eq!((s.len_a, s.ranges, s.first), (7, 0, None));
        let (v, s) = run(b"", b"");
        assert!(v.is_empty() && s.same());
    }

    #[test]
    fn differing_bytes_close_together_are_one_range() {
        let a = vec![0u8; 100];
        let mut b = a.clone();
        b[10] = 1;
        b[12] = 1; // one equal byte between: the same range
        b[40] = 2;
        b[41] = 2;
        let (v, s) = run(&a, &b);
        assert_eq!(v, vec![10..13, 40..42]);
        assert_eq!((s.differing, s.ranges, s.first), (4, 2, Some(10)));
        // GAP equal bytes between them keep two ranges apart.
        let mut b = a.clone();
        b[10] = 1;
        b[10 + GAP as usize + 1] = 1;
        assert_eq!(run(&a, &b).0.len(), 2);
    }

    #[test]
    fn a_longer_file_has_its_tail_as_a_difference() {
        let (v, s) = run(b"abcdef", b"abcdefXYZ");
        assert_eq!((v.len(), v[0].clone()), (1, 6..9));
        assert_eq!((s.differing, s.len_a, s.len_b), (3, 6, 9));
        // A difference just before the end joins the tail.
        let (v, _) = run(b"abcdeQ", b"abcdefXYZ");
        assert_eq!((v.len(), v[0].clone()), (1, 5..9));
        let (v, s) = run(b"", b"xy");
        assert_eq!((v.len(), v[0].clone()), (1, 0..2));
        assert_eq!(s.differing, 2);
    }

    #[test]
    fn ranges_across_chunks_and_blocks_are_found_whole() {
        let a: Vec<u8> = (0..3 * CHUNK + 77).map(|i| (i % 251) as u8).collect();
        let mut b = a.clone();
        // Across the first chunk boundary, inside a 64-byte block, and at the very end.
        for x in &mut b[CHUNK - 3..CHUNK + 2] {
            *x ^= 0xFF;
        }
        b[2 * CHUNK + 65] ^= 1;
        let last = b.len() - 1;
        b[last] ^= 1;
        let (v, s) = run(&a, &b);
        assert_eq!(
            v,
            vec![
                (CHUNK - 3) as u64..(CHUNK + 2) as u64,
                (2 * CHUNK + 65) as u64..(2 * CHUNK + 66) as u64,
                last as u64..last as u64 + 1,
            ]
        );
        assert_eq!(s.differing, 7);
    }

    #[test]
    fn a_stop_from_the_callback_still_counts_everything() {
        let a = vec![0u8; 1000];
        let mut b = a.clone();
        for i in (0..1000).step_by(100) {
            b[i] = 1;
        }
        let mut got = 0;
        let s = compare(&Mem(a), &Mem(b), &CancelToken::new(), None, |_| {
            got += 1;
            got < 3
        })
        .unwrap();
        assert_eq!((got, s.ranges, s.differing), (3, 10, 10));
    }

    #[test]
    fn a_cancelled_comparison_says_so() {
        let c = CancelToken::new();
        c.cancel();
        let r = compare(&Mem(vec![1; 10]), &Mem(vec![2; 10]), &c, None, |_| true);
        assert_eq!(r, Err(Stop::Cancelled));
    }

    #[test]
    fn files_on_disk_compare_through_their_sources() {
        let dir = std::env::temp_dir().join(format!("bigtext-bindiff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (pa, pb) = (dir.join("a.bin"), dir.join("b.bin"));
        std::fs::write(&pa, b"\x7FELF\x02\x01\x01\0").unwrap();
        std::fs::write(&pb, b"\x7FELF\x01\x01\x01\0\0").unwrap();
        let open = |p| Source::open(p, crate::file::OpenMode::Auto).unwrap();
        let (a, b) = (open(&pa), open(&pb));
        let mut v = Vec::new();
        let s = compare(&a, &b, &CancelToken::new(), None, |r| {
            v.push(r);
            true
        })
        .unwrap();
        drop((a, b));
        std::fs::remove_dir_all(&dir).ok();
        // A changed byte and B's extra byte, three equal ones apart: one range.
        assert_eq!((v.len(), v[0].clone()), (1, 4..9));
        assert_eq!(s.differing, 2);
    }

    #[test]
    fn a_preview_shows_the_first_bytes_as_hex() {
        assert_eq!(hex_preview(b"\x01\xAB", 8), "01 AB");
        assert_eq!(hex_preview(&[0; 10], 3), "00 00 00 …");
        assert_eq!(hex_preview(b"", 3), "");
    }
}
