//! Encodings, line-break handling and detection.
//!
//! Text is always kept as raw bytes in the file's encoding. A [`Codec`] knows how to find line
//! breaks in those bytes, decode/encode characters and snap offsets to character boundaries.
//! Decoding never fails: invalid sequences become U+FFFD with a well-defined byte length.

use std::collections::HashMap;
use std::sync::OnceLock;

pub const REPLACEMENT: char = '\u{FFFD}';

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    /// Simplified Chinese: GBK, which also covers GB2312 (both decode with the GB18030
    /// decoder; the encoder writes GBK's two-byte forms).
    Gbk,
    /// Simplified Chinese superset of GBK: characters outside GBK are written as four bytes.
    Gb18030,
    /// Traditional Chinese.
    Big5,
    Windows1252,
    Windows1251,
    Latin1,
}

impl Encoding {
    pub const ALL: [Encoding; 9] = [
        Encoding::Utf8,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Gbk,
        Encoding::Gb18030,
        Encoding::Big5,
        Encoding::Windows1252,
        Encoding::Windows1251,
        Encoding::Latin1,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Gbk => "GBK",
            Encoding::Gb18030 => "GB18030",
            Encoding::Big5 => "Big5",
            Encoding::Windows1252 => "Windows-1252",
            Encoding::Windows1251 => "Windows-1251",
            Encoding::Latin1 => "ISO-8859-1",
        }
    }

    pub fn unit(self) -> usize {
        match self {
            Encoding::Utf16Le | Encoding::Utf16Be => 2,
            _ => 1,
        }
    }

    pub fn is_utf16(self) -> bool {
        self.unit() == 2
    }

    pub fn is_single_byte(self) -> bool {
        matches!(
            self,
            Encoding::Windows1252 | Encoding::Windows1251 | Encoding::Latin1
        )
    }

    /// A legacy East Asian encoding of one, two or four bytes per character (GBK, GB18030,
    /// Big5), as opposed to the Unicode encodings and the single-byte code pages.
    pub fn is_multibyte(self) -> bool {
        matches!(self, Encoding::Gbk | Encoding::Gb18030 | Encoding::Big5)
    }

    /// UTF-8 or UTF-16: every character, U+FFFD included, can be written.
    pub fn is_unicode(self) -> bool {
        matches!(self, Encoding::Utf8 | Encoding::Utf16Le | Encoding::Utf16Be)
    }

    /// The encoding_rs table for a legacy multibyte encoding.
    fn multibyte_rs(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Encoding::Gbk => Some(encoding_rs::GBK),
            Encoding::Gb18030 => Some(encoding_rs::GB18030),
            Encoding::Big5 => Some(encoding_rs::BIG5),
            _ => None,
        }
    }

    /// A byte that can never be the second, third or fourth byte of a character in this
    /// encoding: the byte after it is always a character boundary. Used to find a place from
    /// which a stream can be decoded forward again.
    pub(crate) fn is_anchor_byte(self, b: u8) -> bool {
        match self {
            Encoding::Gbk | Encoding::Gb18030 => {
                // GB18030's four-byte forms use digits as their second and fourth byte.
                b <= 0x2F || (0x3A..=0x3F).contains(&b) || b == 0x7F || b == 0xFF
            }
            Encoding::Big5 => b <= 0x3F || b == 0x7F || b == 0x80 || b == 0xFF,
            _ => false,
        }
    }

    pub fn bom(self) -> &'static [u8] {
        match self {
            Encoding::Utf8 => &[0xEF, 0xBB, 0xBF],
            Encoding::Utf16Le => &[0xFF, 0xFE],
            Encoding::Utf16Be => &[0xFE, 0xFF],
            _ => &[],
        }
    }
}

/// Which character splits lines. CRLF files use `Lf` (the CR is hidden in the view).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NlByte {
    Lf,
    Cr,
}

/// Detected line-ending style (for display and conversion).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineEnding {
    Lf,
    CrLf,
    Cr,
    Mixed,
    Unknown,
}

impl LineEnding {
    pub fn name(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
            LineEnding::Cr => "CR",
            LineEnding::Mixed => "Mixed",
            LineEnding::Unknown => "—",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Codec {
    pub enc: Encoding,
    pub nl: NlByte,
    pub bom_len: usize,
}

fn single_byte_table(enc: Encoding) -> &'static [char; 256] {
    static T1252: OnceLock<[char; 256]> = OnceLock::new();
    static T1251: OnceLock<[char; 256]> = OnceLock::new();
    static TLATIN1: OnceLock<[char; 256]> = OnceLock::new();
    let build = |e: &'static encoding_rs::Encoding| {
        let mut t = [REPLACEMENT; 256];
        for (b, slot) in t.iter_mut().enumerate() {
            if b < 0x80 {
                *slot = b as u8 as char;
            } else {
                let byte = [b as u8];
                let (s, _) = e.decode_without_bom_handling(&byte);
                *slot = s.chars().next().unwrap_or(REPLACEMENT);
            }
        }
        t
    };
    match enc {
        Encoding::Windows1252 => T1252.get_or_init(|| build(encoding_rs::WINDOWS_1252)),
        Encoding::Windows1251 => T1251.get_or_init(|| build(encoding_rs::WINDOWS_1251)),
        _ => TLATIN1.get_or_init(|| {
            let mut t = [REPLACEMENT; 256];
            for (b, slot) in t.iter_mut().enumerate() {
                *slot = char::from(b as u8);
            }
            t
        }),
    }
}

fn single_byte_reverse(enc: Encoding) -> &'static HashMap<char, u8> {
    static R1252: OnceLock<HashMap<char, u8>> = OnceLock::new();
    static R1251: OnceLock<HashMap<char, u8>> = OnceLock::new();
    static RLATIN1: OnceLock<HashMap<char, u8>> = OnceLock::new();
    let build = || {
        let t = single_byte_table(enc);
        let mut m = HashMap::new();
        for (b, &c) in t.iter().enumerate() {
            if c != REPLACEMENT {
                m.entry(c).or_insert(b as u8);
            }
        }
        m
    };
    match enc {
        Encoding::Windows1252 => R1252.get_or_init(build),
        Encoding::Windows1251 => R1251.get_or_init(build),
        _ => RLATIN1.get_or_init(build),
    }
}

/// Source bytes of the first character of `b` in GBK / GB18030 (the same decoder).
///
/// The length follows encoding_rs's GB18030 decoder exactly, malformed sequences included:
/// a lead byte followed by a non-trail byte becomes U+FFFD of one byte (the other byte is
/// decoded on its own), while an invalid pair whose second byte is 0xFF, or a four-byte form
/// that cannot be completed, is one U+FFFD covering the bytes the decoder consumes.
fn gb_char_len(b: &[u8]) -> usize {
    let b0 = b[0];
    if b0 <= 0x80 || b0 == 0xFF {
        return 1;
    }
    // 0x81..=0xFE is a lead byte.
    if b.len() < 2 {
        return 1;
    }
    let b1 = b[1];
    if (0x30..=0x39).contains(&b1) {
        // Four-byte form: lead, digit, lead, digit.
        if b.len() < 3 {
            return 2;
        }
        if !(0x81..=0xFE).contains(&b[2]) {
            return 1;
        }
        if b.len() < 4 {
            return 3;
        }
        if !(0x30..=0x39).contains(&b[3]) {
            return 1;
        }
        return 4;
    }
    if b1 == 0xFF {
        return 2;
    }
    if b1 == 0x7F || b1 < 0x40 {
        return 1;
    }
    2
}

/// Source bytes of the first character of `b` in Big5. A valid pair that stands for two
/// Unicode characters (a Latin letter with a tone mark) is one sequence of two bytes.
fn big5_char_len(b: &[u8]) -> usize {
    let b0 = b[0];
    if b0 < 0x80 || !(0x81..=0xFE).contains(&b0) {
        return 1;
    }
    if b.len() < 2 {
        return 1;
    }
    let b1 = b[1];
    let trail = match b1 {
        0x40..=0x7E => Some(b1 - 0x40),
        0xA1..=0xFE => Some(b1 - 0x62),
        _ => None,
    };
    match trail {
        Some(trail) => {
            let pointer = (b0 - 0x81) as usize * 157 + trail as usize;
            if big5_pair_valid(pointer) {
                return 2;
            }
            // An unmapped pair with an ASCII trail byte only takes the lead byte; with a
            // high trail byte both are one replacement character.
            if b1 < 0x80 {
                1
            } else {
                2
            }
        }
        None => {
            if b1 < 0x80 {
                1
            } else {
                2
            }
        }
    }
}

/// Whether the Big5 pointer (lead and trail offsets) maps to a character, from a table built
/// once with encoding_rs's decoder. Checking the table is much cheaper than decoding the pair.
fn big5_pair_valid(pointer: usize) -> bool {
    static VALID: OnceLock<Vec<bool>> = OnceLock::new();
    let table = VALID.get_or_init(|| {
        let mut v = vec![false; 126 * 157];
        for lead in 0..126usize {
            for trail in 0..157usize {
                let b1 = if trail < 0x3F {
                    trail as u8 + 0x40
                } else {
                    trail as u8 + 0x62
                };
                let pair = [lead as u8 + 0x81, b1];
                let (_, bad) = encoding_rs::BIG5.decode_without_bom_handling(&pair);
                v[lead * 157 + trail] = !bad;
            }
        }
        v
    });
    table.get(pointer).copied().unwrap_or(false)
}

/// True when the two-byte Big5 pair `b` is one of the four that decode to a letter plus a
/// combining tone mark (two Unicode characters from one sequence).
fn big5_emits_two(b: &[u8]) -> bool {
    if b.len() < 2 {
        return false;
    }
    let (b0, b1) = (b[0], b[1]);
    if !(0x81..=0xFE).contains(&b0) {
        return false;
    }
    let trail = match b1 {
        0x40..=0x7E => b1 - 0x40,
        0xA1..=0xFE => b1 - 0x62,
        _ => return false,
    };
    let pointer = (b0 - 0x81) as usize * 157 + trail as usize;
    matches!(pointer, 1133 | 1135 | 1164 | 1166)
}

/// Length of the character that ends at the end of `before` in GBK / GB18030, for text
/// ending on a character boundary.
fn gb_prev_len(before: &[u8]) -> usize {
    let n = before.len();
    if n == 0 {
        return 0;
    }
    let last = before[n - 1];
    if last < 0x80 {
        // The fourth byte of a four-byte form is an ASCII digit.
        if (0x30..=0x39).contains(&last) && n >= 4 {
            let (b1, b2, b3) = (before[n - 4], before[n - 3], before[n - 2]);
            if (0x81..=0xFE).contains(&b1)
                && (0x30..=0x39).contains(&b2)
                && (0x81..=0xFE).contains(&b3)
            {
                return 4;
            }
        }
        // A trail byte may be printable ASCII (0x40..=0x7E), e.g. 0x81 0x41.
        if n >= 2 && (0x40..=0x7E).contains(&last) && (0x81..=0xFE).contains(&before[n - 2]) {
            return 2;
        }
        return 1;
    }
    if n >= 2 && (0x81..=0xFE).contains(&before[n - 2]) {
        2
    } else {
        1
    }
}

/// Length of the character that ends at the end of `before` in Big5.
fn big5_prev_len(before: &[u8]) -> usize {
    let n = before.len();
    if n == 0 {
        return 0;
    }
    let last = before[n - 1];
    if n < 2 {
        return 1;
    }
    let prev = before[n - 2];
    if !(0x81..=0xFE).contains(&prev) {
        return 1;
    }
    match last {
        // A high trail byte, valid or not, is one character with the lead: an unmapped or
        // out-of-range high byte is consumed with it as one replacement character.
        0x80..=0xFF => 2,
        0x40..=0x7E => {
            let pointer = (prev - 0x81) as usize * 157 + (last - 0x40) as usize;
            if big5_pair_valid(pointer) {
                2
            } else {
                1
            }
        }
        _ => 1,
    }
}

/// Encodes `s` into one of the legacy multibyte encodings, writing '?' for characters the
/// encoding cannot hold (the same placeholder the single-byte code pages use).
fn encode_multibyte(enc: &'static encoding_rs::Encoding, s: &str) -> Vec<u8> {
    if s.is_ascii() {
        return s.as_bytes().to_vec();
    }
    let mut encoder = enc.new_encoder();
    let mut out = Vec::with_capacity(s.len());
    let mut buf = [0u8; 4096];
    let mut rest = s;
    loop {
        let (result, read, written) =
            encoder.encode_from_utf8_without_replacement(rest, &mut buf, true);
        out.extend_from_slice(&buf[..written]);
        rest = &rest[read..];
        match result {
            encoding_rs::EncoderResult::InputEmpty => break,
            encoding_rs::EncoderResult::OutputFull => {}
            encoding_rs::EncoderResult::Unmappable(_) => {
                out.push(b'?');
                if read == 0 {
                    // Defensive: always make progress on a character the encoder rejects.
                    match rest.chars().next() {
                        Some(c) => rest = &rest[c.len_utf8()..],
                        None => break,
                    }
                }
            }
        }
    }
    out
}

/// Counts occurrences of `needle` in `hay`.
///
/// The hot loop of indexing and of every whole-file line count. LLVM does not vectorise the
/// portable form well (about 2.3 GB/s), so x86_64 (SSE2, always present) and aarch64 (NEON)
/// use explicit SIMD: compare 16 bytes, subtract the 0xFF mask from byte counters, and sum the
/// counters every 255 rounds before they can overflow (about 12 GB/s).
pub fn count_byte(hay: &[u8], needle: u8) -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        simd::count_byte_sse2(hay, needle)
    }
    #[cfg(target_arch = "aarch64")]
    {
        simd::count_byte_neon(hay, needle)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        count_byte_portable(hay, needle)
    }
}

/// Counts the 2-byte units equal to `unit` (as laid out in memory) in `hay`, taken in pairs
/// from its start; a trailing odd byte is ignored. Used for UTF-16 newlines.
pub fn count_u16(hay: &[u8], unit: [u8; 2]) -> u64 {
    #[cfg(target_arch = "x86_64")]
    {
        simd::count_u16_sse2(hay, unit)
    }
    #[cfg(target_arch = "aarch64")]
    {
        simd::count_u16_neon(hay, unit)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        count_u16_portable(hay, unit)
    }
}

#[cfg_attr(any(target_arch = "x86_64", target_arch = "aarch64"), allow(dead_code))]
fn count_byte_portable(hay: &[u8], needle: u8) -> u64 {
    const LANES: usize = 32;
    let mut total = 0u64;
    let mut blocks = hay.chunks_exact(LANES * 255);
    for block in &mut blocks {
        let mut acc = [0u8; LANES];
        for c in block.chunks_exact(LANES) {
            for i in 0..LANES {
                acc[i] += (c[i] == needle) as u8;
            }
        }
        total += acc.iter().map(|&x| x as u64).sum::<u64>();
    }
    total + blocks.remainder().iter().filter(|&&b| b == needle).count() as u64
}

#[cfg_attr(any(target_arch = "x86_64", target_arch = "aarch64"), allow(dead_code))]
fn count_u16_portable(hay: &[u8], unit: [u8; 2]) -> u64 {
    hay.chunks_exact(2)
        .filter(|p| p[0] == unit[0] && p[1] == unit[1])
        .count() as u64
}

#[cfg(target_arch = "x86_64")]
mod simd {
    use std::arch::x86_64::*;

    pub fn count_byte_sse2(hay: &[u8], needle: u8) -> u64 {
        const BLOCK: usize = 16 * 255;
        let mut blocks = hay.chunks_exact(BLOCK);
        let mut total = 0u64;
        // SAFETY: SSE2 is part of the x86_64 baseline; every load reads 16 bytes inside `block`.
        unsafe {
            let nv = _mm_set1_epi8(needle as i8);
            let zero = _mm_setzero_si128();
            let mut sums = _mm_setzero_si128();
            for block in &mut blocks {
                let p = block.as_ptr();
                let mut acc = _mm_setzero_si128();
                for i in 0..255 {
                    let x = _mm_loadu_si128(p.add(i * 16) as *const __m128i);
                    acc = _mm_sub_epi8(acc, _mm_cmpeq_epi8(x, nv));
                }
                sums = _mm_add_epi64(sums, _mm_sad_epu8(acc, zero));
            }
            let mut tail = blocks.remainder();
            let mut acc = _mm_setzero_si128();
            while tail.len() >= 16 {
                let x = _mm_loadu_si128(tail.as_ptr() as *const __m128i);
                acc = _mm_sub_epi8(acc, _mm_cmpeq_epi8(x, nv));
                tail = &tail[16..];
            }
            sums = _mm_add_epi64(sums, _mm_sad_epu8(acc, zero));
            let mut out = [0u64; 2];
            _mm_storeu_si128(out.as_mut_ptr() as *mut __m128i, sums);
            total += out[0] + out[1];
            total + tail.iter().filter(|&&b| b == needle).count() as u64
        }
    }

    pub fn count_u16_sse2(hay: &[u8], unit: [u8; 2]) -> u64 {
        // 16-bit counters, summed every 4096 rounds (well below i16::MAX for `madd`).
        const ROUNDS: usize = 4096;
        let mut blocks = hay.chunks_exact(16 * ROUNDS);
        let mut total = 0u64;
        // SAFETY: SSE2 is part of the x86_64 baseline; every load reads 16 bytes inside the slice.
        unsafe {
            let nv = _mm_set1_epi16(i16::from_le_bytes(unit));
            let ones = _mm_set1_epi16(1);
            let hsum = |acc: __m128i| -> u64 {
                let s = _mm_madd_epi16(acc, ones);
                let mut out = [0i32; 4];
                _mm_storeu_si128(out.as_mut_ptr() as *mut __m128i, s);
                out.iter().map(|&x| x as u64).sum()
            };
            for block in &mut blocks {
                let p = block.as_ptr();
                let mut acc = _mm_setzero_si128();
                for i in 0..ROUNDS {
                    let x = _mm_loadu_si128(p.add(i * 16) as *const __m128i);
                    acc = _mm_sub_epi16(acc, _mm_cmpeq_epi16(x, nv));
                }
                total += hsum(acc);
            }
            let mut tail = blocks.remainder();
            let mut acc = _mm_setzero_si128();
            while tail.len() >= 16 {
                let x = _mm_loadu_si128(tail.as_ptr() as *const __m128i);
                acc = _mm_sub_epi16(acc, _mm_cmpeq_epi16(x, nv));
                tail = &tail[16..];
            }
            total += hsum(acc);
            total + super::count_u16_portable(tail, unit)
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod simd {
    use std::arch::aarch64::*;

    pub fn count_byte_neon(hay: &[u8], needle: u8) -> u64 {
        const BLOCK: usize = 16 * 255;
        let mut blocks = hay.chunks_exact(BLOCK);
        let mut total = 0u64;
        // SAFETY: NEON is part of the aarch64 baseline; every load reads 16 bytes inside the slice.
        unsafe {
            let nv = vdupq_n_u8(needle);
            for block in &mut blocks {
                let p = block.as_ptr();
                let mut acc = vdupq_n_u8(0);
                for i in 0..255 {
                    acc = vsubq_u8(acc, vceqq_u8(vld1q_u8(p.add(i * 16)), nv));
                }
                total += vaddlvq_u8(acc) as u64;
            }
            let mut tail = blocks.remainder();
            let mut acc = vdupq_n_u8(0);
            while tail.len() >= 16 {
                acc = vsubq_u8(acc, vceqq_u8(vld1q_u8(tail.as_ptr()), nv));
                tail = &tail[16..];
            }
            total += vaddlvq_u8(acc) as u64;
            total + tail.iter().filter(|&&b| b == needle).count() as u64
        }
    }

    pub fn count_u16_neon(hay: &[u8], unit: [u8; 2]) -> u64 {
        const ROUNDS: usize = 4096;
        let mut blocks = hay.chunks_exact(16 * ROUNDS);
        let mut total = 0u64;
        // SAFETY: NEON is part of the aarch64 baseline; every load reads 16 bytes inside the slice.
        unsafe {
            let nv = vdupq_n_u16(u16::from_le_bytes(unit));
            for block in &mut blocks {
                let p = block.as_ptr();
                let mut acc = vdupq_n_u16(0);
                for i in 0..ROUNDS {
                    let x = vreinterpretq_u16_u8(vld1q_u8(p.add(i * 16)));
                    acc = vsubq_u16(acc, vceqq_u16(x, nv));
                }
                total += vaddlvq_u16(acc) as u64;
            }
            let mut tail = blocks.remainder();
            let mut acc = vdupq_n_u16(0);
            while tail.len() >= 16 {
                let x = vreinterpretq_u16_u8(vld1q_u8(tail.as_ptr()));
                acc = vsubq_u16(acc, vceqq_u16(x, nv));
                tail = &tail[16..];
            }
            total += vaddlvq_u16(acc) as u64;
            total + super::count_u16_portable(tail, unit)
        }
    }
}

/// Decodes one UTF-8 character; invalid bytes decode as U+FFFD of length 1.
#[inline]
pub fn utf8_char(b: &[u8]) -> (char, usize) {
    let b0 = b[0];
    if b0 < 0x80 {
        return (b0 as char, 1);
    }
    let need = match b0 {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (REPLACEMENT, 1),
    };
    if b.len() < need {
        return (REPLACEMENT, 1);
    }
    match std::str::from_utf8(&b[..need]) {
        Ok(s) => (s.chars().next().unwrap_or(REPLACEMENT), need),
        Err(_) => (REPLACEMENT, 1),
    }
}

impl Codec {
    pub fn new(enc: Encoding, nl: NlByte, bom_len: usize) -> Codec {
        Codec { enc, nl, bom_len }
    }

    pub fn utf8() -> Codec {
        Codec {
            enc: Encoding::Utf8,
            nl: NlByte::Lf,
            bom_len: 0,
        }
    }

    #[inline]
    pub fn unit(&self) -> usize {
        self.enc.unit()
    }

    /// Bytes of one newline unit.
    pub fn nl_unit(&self) -> &'static [u8] {
        match (self.enc, self.nl) {
            (Encoding::Utf16Le, NlByte::Lf) => b"\n\0",
            (Encoding::Utf16Le, NlByte::Cr) => b"\r\0",
            (Encoding::Utf16Be, NlByte::Lf) => b"\0\n",
            (Encoding::Utf16Be, NlByte::Cr) => b"\0\r",
            (_, NlByte::Lf) => b"\n",
            (_, NlByte::Cr) => b"\r",
        }
    }

    /// The bytes of a CR unit (used to hide the CR of CRLF in LF mode).
    pub fn cr_unit(&self) -> &'static [u8] {
        match self.enc {
            Encoding::Utf16Le => b"\r\0",
            Encoding::Utf16Be => b"\0\r",
            _ => b"\r",
        }
    }

    #[inline]
    fn nl_char_byte(&self) -> u8 {
        match self.nl {
            NlByte::Lf => b'\n',
            NlByte::Cr => b'\r',
        }
    }

    /// Index of the first newline unit in `hay`, whose first byte is at absolute offset `base`.
    pub fn find_nl(&self, hay: &[u8], base: u64) -> Option<usize> {
        let c = self.nl_char_byte();
        match self.enc {
            Encoding::Utf16Le => {
                let mut from = 0;
                while let Some(i) = memchr::memchr(c, &hay[from..]) {
                    let p = from + i;
                    if (base + p as u64).is_multiple_of(2) && p + 1 < hay.len() && hay[p + 1] == 0 {
                        return Some(p);
                    }
                    from = p + 1;
                }
                None
            }
            Encoding::Utf16Be => {
                let mut from = 0;
                while let Some(i) = memchr::memchr(c, &hay[from..]) {
                    let p = from + i;
                    if p >= 1 && (base + p as u64) % 2 == 1 && hay[p - 1] == 0 {
                        return Some(p - 1);
                    }
                    from = p + 1;
                }
                None
            }
            _ => memchr::memchr(c, hay),
        }
    }

    /// Index of the last newline unit fully contained in `hay`.
    pub fn rfind_nl(&self, hay: &[u8], base: u64) -> Option<usize> {
        let c = self.nl_char_byte();
        match self.enc {
            Encoding::Utf16Le => {
                let mut to = hay.len();
                while let Some(p) = memchr::memrchr(c, &hay[..to]) {
                    if (base + p as u64).is_multiple_of(2) && p + 1 < hay.len() && hay[p + 1] == 0 {
                        return Some(p);
                    }
                    to = p;
                }
                None
            }
            Encoding::Utf16Be => {
                let mut to = hay.len();
                while let Some(p) = memchr::memrchr(c, &hay[..to]) {
                    if p >= 1 && (base + p as u64) % 2 == 1 && hay[p - 1] == 0 {
                        return Some(p - 1);
                    }
                    to = p;
                }
                None
            }
            _ => memchr::memrchr(c, hay),
        }
    }

    /// Number of newline units in `hay`.
    pub fn count_nl(&self, hay: &[u8], base: u64) -> u64 {
        if self.enc.is_utf16() {
            let start = (base % 2) as usize;
            if start >= hay.len() {
                return 0;
            }
            let u = self.nl_unit();
            count_u16(&hay[start..], [u[0], u[1]])
        } else {
            count_byte(hay, self.nl_char_byte())
        }
    }

    /// Position (index into `hay`) of the `n`-th (1-based) newline unit.
    pub fn nth_nl(&self, hay: &[u8], base: u64, n: u64) -> Option<usize> {
        let mut seen = 0;
        let mut from = 0;
        while from < hay.len() {
            let i = self.find_nl(&hay[from..], base + from as u64)?;
            seen += 1;
            if seen == n {
                return Some(from + i);
            }
            from += i + self.unit();
        }
        None
    }

    /// True if `b` starts with a newline unit.
    #[inline]
    pub fn is_nl_at(&self, b: &[u8]) -> bool {
        b.starts_with(self.nl_unit())
    }

    /// Decodes one character at the start of `b` (non-empty). Returns (char, byte length).
    #[inline]
    pub fn decode_char(&self, b: &[u8]) -> (char, usize) {
        match self.enc {
            Encoding::Utf8 => utf8_char(b),
            Encoding::Utf16Le | Encoding::Utf16Be => {
                if b.len() < 2 {
                    return (REPLACEMENT, b.len().max(1));
                }
                let rd = |i: usize| -> u16 {
                    if self.enc == Encoding::Utf16Le {
                        u16::from_le_bytes([b[i], b[i + 1]])
                    } else {
                        u16::from_be_bytes([b[i], b[i + 1]])
                    }
                };
                let u = rd(0);
                match u {
                    0xD800..=0xDBFF => {
                        if b.len() >= 4 {
                            let l = rd(2);
                            if (0xDC00..=0xDFFF).contains(&l) {
                                let c =
                                    0x10000 + (((u as u32) - 0xD800) << 10) + ((l as u32) - 0xDC00);
                                return (char::from_u32(c).unwrap_or(REPLACEMENT), 4);
                            }
                        }
                        (REPLACEMENT, 2)
                    }
                    0xDC00..=0xDFFF => (REPLACEMENT, 2),
                    _ => (char::from_u32(u as u32).unwrap_or(REPLACEMENT), 2),
                }
            }
            Encoding::Gbk | Encoding::Gb18030 | Encoding::Big5 => {
                let n = self.char_len(b).min(b.len()).max(1);
                let enc = self.enc.multibyte_rs().expect("multibyte encoding");
                let (s, _) = enc.decode_without_bom_handling(&b[..n]);
                (s.chars().next().unwrap_or(REPLACEMENT), n)
            }
            _ => (single_byte_table(self.enc)[b[0] as usize], 1),
        }
    }

    /// Source bytes taken by the first character of `b` (non-empty), valid or not. For a
    /// multibyte character this is its whole byte sequence, as [`Codec::decode_char`] reads it.
    #[inline]
    pub fn char_len(&self, b: &[u8]) -> usize {
        if b.is_empty() {
            return 0;
        }
        match self.enc {
            Encoding::Gbk | Encoding::Gb18030 => gb_char_len(b),
            Encoding::Big5 => big5_char_len(b),
            _ => self.decode_char(b).1,
        }
    }

    /// True when the character `b` (starting at a boundary, as `char_len` reads it) decodes to
    /// more than one Unicode character, so width maps need an entry for each of them.
    pub fn emits_two_chars(&self, b: &[u8]) -> bool {
        self.enc == Encoding::Big5 && big5_emits_two(b)
    }

    /// Length of the character that ends exactly at the end of `before` (≥1 if non-empty).
    pub fn prev_char_len(&self, before: &[u8]) -> usize {
        let n = before.len();
        if n == 0 {
            return 0;
        }
        match self.enc {
            Encoding::Utf8 => {
                for k in 1..=n.min(4) {
                    let s = n - k;
                    if before[s] & 0xC0 != 0x80 {
                        let (_, l) = utf8_char(&before[s..]);
                        return if l == k { k } else { 1 };
                    }
                }
                1
            }
            Encoding::Utf16Le | Encoding::Utf16Be => {
                if n < 2 {
                    return n;
                }
                let rd = |i: usize| -> u16 {
                    if self.enc == Encoding::Utf16Le {
                        u16::from_le_bytes([before[i], before[i + 1]])
                    } else {
                        u16::from_be_bytes([before[i], before[i + 1]])
                    }
                };
                let last = rd(n - 2);
                if (0xDC00..=0xDFFF).contains(&last)
                    && n >= 4
                    && (0xD800..=0xDBFF).contains(&rd(n - 4))
                {
                    4
                } else {
                    2
                }
            }
            Encoding::Gbk | Encoding::Gb18030 => gb_prev_len(before),
            Encoding::Big5 => big5_prev_len(before),
            _ => 1,
        }
    }
    /// Number of bytes to skip at the start of `b` to land on a character boundary.
    ///
    /// For the legacy multibyte encodings a slice has no context before it, so this cannot
    /// tell a trail byte from a lead byte; those use [`crate::text::TextBuf::snap_char`],
    /// which has the document around the offset. Callers here already start on a boundary.
    pub fn snap_forward(&self, b: &[u8]) -> usize {
        match self.enc {
            Encoding::Utf8 => b.iter().take(3).take_while(|&&x| x & 0xC0 == 0x80).count(),
            Encoding::Utf16Le | Encoding::Utf16Be => {
                if b.len() >= 2 {
                    let u = if self.enc == Encoding::Utf16Le {
                        u16::from_le_bytes([b[0], b[1]])
                    } else {
                        u16::from_be_bytes([b[0], b[1]])
                    };
                    if (0xDC00..=0xDFFF).contains(&u) {
                        return 2;
                    }
                }
                0
            }
            _ => 0,
        }
    }

    /// Encodes text into this encoding (unmappable characters become '?').
    pub fn encode(&self, s: &str) -> Vec<u8> {
        match self.enc {
            Encoding::Utf8 => s.as_bytes().to_vec(),
            Encoding::Utf16Le => s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
            Encoding::Utf16Be => s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect(),
            e if e.is_multibyte() => {
                encode_multibyte(e.multibyte_rs().expect("multibyte encoding"), s)
            }
            _ => {
                let rev = single_byte_reverse(self.enc);
                s.chars()
                    .map(|c| {
                        if (c as u32) < 0x80 {
                            c as u8
                        } else {
                            *rev.get(&c).unwrap_or(&b'?')
                        }
                    })
                    .collect()
            }
        }
    }

    /// True if every character of `s` can be represented in this encoding.
    pub fn can_encode(&self, s: &str) -> bool {
        match self.enc {
            Encoding::Utf8 | Encoding::Utf16Le | Encoding::Utf16Be => true,
            e if e.is_multibyte() => {
                let enc = e.multibyte_rs().expect("multibyte encoding");
                let mut buf = [0u8; 4];
                s.chars()
                    .all(|c| (c as u32) < 0x80 || !enc.encode(c.encode_utf8(&mut buf)).2)
            }
            _ => {
                let rev = single_byte_reverse(self.enc);
                s.chars().all(|c| (c as u32) < 0x80 || rev.contains_key(&c))
            }
        }
    }

    /// Lossy decode to a String.
    pub fn decode_lossy(&self, b: &[u8]) -> String {
        if self.enc == Encoding::Utf8 {
            return String::from_utf8_lossy(b).into_owned();
        }
        let mut out = String::with_capacity(b.len());
        self.decode_into(b, &mut out);
        out
    }

    /// Appends the decoded characters of `b` to `out`.
    pub fn decode_into(&self, b: &[u8], out: &mut String) {
        match self.enc {
            Encoding::Utf8 => out.push_str(&String::from_utf8_lossy(b)),
            e if e.is_single_byte() => {
                let t = single_byte_table(e);
                out.extend(b.iter().map(|&x| t[x as usize]));
            }
            e if e.is_multibyte() => {
                let enc = e.multibyte_rs().expect("multibyte encoding");
                let (s, _) = enc.decode_without_bom_handling(b);
                out.push_str(&s);
            }
            _ => {
                let mut i = 0;
                while i < b.len() {
                    let (c, l) = self.decode_char(&b[i..]);
                    out.push(c);
                    i += l;
                }
            }
        }
    }

    /// Source byte width of a decoded character (exact inverse of `decode_char` for non-UTF-8).
    ///
    /// Not defined for the legacy multibyte encodings: one Unicode character can come from
    /// different byte lengths there (and one Big5 pair gives two characters), so search maps
    /// decoded offsets with the widths recorded while decoding.
    #[inline]
    pub fn src_width(&self, c: char) -> usize {
        match self.enc {
            Encoding::Utf8 => c.len_utf8(),
            Encoding::Utf16Le | Encoding::Utf16Be => c.len_utf16() * 2,
            e if e.is_multibyte() => 0,
            _ => 1,
        }
    }

    /// Bytes to insert for a line break in the given style.
    pub fn line_break(&self, style: LineEnding) -> Vec<u8> {
        let s = match (style, self.nl) {
            (_, NlByte::Cr) | (LineEnding::Cr, _) => "\r",
            (LineEnding::CrLf, _) => "\r\n",
            (LineEnding::Lf, _) | (LineEnding::Mixed, _) => "\n",
            (LineEnding::Unknown, _) => {
                if cfg!(windows) {
                    "\r\n"
                } else {
                    "\n"
                }
            }
        };
        self.encode(s)
    }
}

/// Result of sniffing the beginning of a file.
#[derive(Clone, Copy, Debug)]
pub struct Detected {
    pub codec: Codec,
    pub line_ending: LineEnding,
    pub looks_binary: bool,
}

/// Detects encoding, line endings and binary-ness from a sample (normally the first 1 MB).
pub fn detect(sample: &[u8], whole_file: bool) -> Detected {
    let (enc, bom_len) = detect_encoding(sample, whole_file);
    detect_with(sample, whole_file, enc, bom_len)
}

/// Like [`detect`] but with a forced encoding.
pub fn detect_with(sample: &[u8], whole_file: bool, enc: Encoding, bom_len: usize) -> Detected {
    let bom_len = if sample.starts_with(enc.bom()) && !enc.bom().is_empty() {
        enc.bom().len()
    } else {
        bom_len.min(sample.len())
    };
    let content = &sample[bom_len.min(sample.len())..];
    let (nl, line_ending) = detect_line_endings(content, enc, whole_file);
    let looks_binary = looks_binary(content, enc);
    Detected {
        codec: Codec::new(enc, nl, bom_len),
        line_ending,
        looks_binary,
    }
}

pub fn detect_encoding(s: &[u8], whole_file: bool) -> (Encoding, usize) {
    if s.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (Encoding::Utf8, 3);
    }
    if s.starts_with(&[0xFF, 0xFE]) {
        return (Encoding::Utf16Le, 2);
    }
    if s.starts_with(&[0xFE, 0xFF]) {
        return (Encoding::Utf16Be, 2);
    }
    let head = &s[..s.len().min(64 * 1024)];
    if head.len() >= 4 {
        let pairs = head.len() / 2;
        let (mut ze, mut zo) = (0usize, 0usize);
        for p in head.chunks_exact(2) {
            ze += (p[0] == 0) as usize;
            zo += (p[1] == 0) as usize;
        }
        if zo * 10 > pairs * 3 && ze * 20 < pairs {
            return (Encoding::Utf16Le, 0);
        }
        if ze * 10 > pairs * 3 && zo * 20 < pairs {
            return (Encoding::Utf16Be, 0);
        }
    }
    match std::str::from_utf8(s) {
        Ok(_) => return (Encoding::Utf8, 0),
        Err(e) if e.error_len().is_none() && !whole_file => return (Encoding::Utf8, 0),
        Err(_) => {}
    }
    // Mostly-UTF-8 with a few bad bytes still counts as UTF-8.
    let (mut multibyte, mut bad) = (0usize, 0usize);
    let mut i = 0;
    while i < s.len() {
        if s[i] < 0x80 {
            i += 1;
            continue;
        }
        let (c, l) = utf8_char(&s[i..]);
        if c == REPLACEMENT && l == 1 {
            bad += 1;
        } else {
            multibyte += 1;
        }
        i += l;
    }
    if multibyte > 0 && bad * 20 < multibyte {
        return (Encoding::Utf8, 0);
    }
    if let Some(enc) = detect_multibyte(s) {
        return (enc, 0);
    }
    (single_byte_guess(s), 0)
}

/// Recognises the legacy Chinese encodings in bytes that are not valid UTF-8. chardetng's
/// statistical model tells GBK/GB18030 from Big5 and from the Western and Cyrillic code
/// pages; only a Chinese guess is taken, the rest stays with [`single_byte_guess`].
fn detect_multibyte(s: &[u8]) -> Option<Encoding> {
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(s, true);
    let guess = detector.guess(None, chardetng::Utf8Detection::Deny);
    if guess == encoding_rs::GBK || guess == encoding_rs::GB18030 {
        // Both decode the same bytes; four-byte sequences only exist in GB18030.
        return Some(if uses_gb18030_four_byte(s) {
            Encoding::Gb18030
        } else {
            Encoding::Gbk
        });
    }
    if guess == encoding_rs::BIG5 {
        return Some(Encoding::Big5);
    }
    None
}

/// True if `s` contains a GB18030 four-byte sequence (lead, digit, lead, digit).
fn uses_gb18030_four_byte(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        let n = gb_char_len(&s[i..]);
        if n == 4 {
            return true;
        }
        i += n;
    }
    false
}

fn single_byte_guess(s: &[u8]) -> Encoding {
    let (mut hi, mut mid, mut letters, mut undefined_1252) = (0usize, 0usize, 0usize, 0usize);
    for &b in s {
        match b {
            0xC0..=0xFF => hi += 1,
            0x81 | 0x8D | 0x8F | 0x90 | 0x9D => {
                undefined_1252 += 1;
                mid += 1
            }
            0x80..=0xBF => mid += 1,
            b if b.is_ascii_alphabetic() => letters += 1,
            _ => {}
        }
    }
    // Cyrillic text in 1251 is dominated by bytes 0xC0..0xFF; Western text has few of them.
    if hi > mid && hi * 10 > (hi + letters) * 3 {
        Encoding::Windows1251
    } else if undefined_1252 > 0 {
        Encoding::Latin1
    } else {
        Encoding::Windows1252
    }
}

fn looks_binary(content: &[u8], enc: Encoding) -> bool {
    let head = &content[..content.len().min(64 * 1024)];
    if head.is_empty() {
        return false;
    }
    if enc.is_utf16() {
        let units = head.len() / 2;
        let nul_units = head
            .chunks_exact(2)
            .filter(|p| p[0] == 0 && p[1] == 0)
            .count();
        return units > 0 && nul_units * 100 > units;
    }
    let nul = count_byte(head, 0) as usize;
    let ctrl = head
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B))
        .count();
    nul * 100 > head.len() || ctrl * 10 > head.len()
}

fn detect_line_endings(content: &[u8], enc: Encoding, whole_file: bool) -> (NlByte, LineEnding) {
    let unit = enc.unit();
    let unit_at = |i: usize| -> u16 {
        match enc {
            Encoding::Utf16Le => u16::from_le_bytes([content[i], content[i + 1]]),
            Encoding::Utf16Be => u16::from_be_bytes([content[i], content[i + 1]]),
            _ => content[i] as u16,
        }
    };
    let n = content.len() / unit * unit;
    let (mut crlf, mut lf, mut cr) = (0u64, 0u64, 0u64);
    let mut i = 0;
    while i < n {
        let u = unit_at(i);
        if u == 0x0A {
            lf += 1;
        } else if u == 0x0D {
            if i + unit < n {
                if unit_at(i + unit) == 0x0A {
                    crlf += 1;
                    i += unit;
                } else {
                    cr += 1;
                }
            } else if whole_file {
                cr += 1;
            }
        }
        i += unit;
    }
    if lf + crlf > 0 {
        let style = if cr > 0 || (crlf > 0 && lf > 0) {
            LineEnding::Mixed
        } else if crlf > 0 {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        };
        (NlByte::Lf, style)
    } else if cr > 0 {
        (NlByte::Cr, LineEnding::Cr)
    } else {
        (NlByte::Lf, LineEnding::Unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_byte_matches_naive() {
        let data: Vec<u8> = (0..100_003u32)
            .map(|i| {
                if i % 7 == 0 {
                    b'\n'
                } else {
                    (i % 200) as u8 + 20
                }
            })
            .collect();
        let naive = data.iter().filter(|&&b| b == b'\n').count() as u64;
        assert_eq!(count_byte(&data, b'\n'), naive);
        assert_eq!(
            count_byte(&data[..13], b'\n'),
            data[..13].iter().filter(|&&b| b == b'\n').count() as u64
        );
    }

    fn rand_bytes(n: usize, seed: u64, alphabet: &[u8]) -> Vec<u8> {
        let mut r = seed | 1;
        (0..n)
            .map(|_| {
                r ^= r << 13;
                r ^= r >> 7;
                r ^= r << 17;
                alphabet[(r % alphabet.len() as u64) as usize]
            })
            .collect()
    }

    #[test]
    fn count_byte_every_length_and_offset() {
        let data = rand_bytes(600, 7, b"ab\n\r\0\xff");
        for start in 0..17 {
            for end in start..data.len() {
                let s = &data[start..end];
                for needle in [b'\n', b'\r', 0, 0xff, b'z'] {
                    let naive = s.iter().filter(|&&b| b == needle).count() as u64;
                    assert_eq!(count_byte(s, needle), naive, "{start}..{end} {needle}");
                }
            }
        }
    }

    #[test]
    fn count_byte_large_and_saturated() {
        // Every byte a match: the per-lane counters reach their limit in every block.
        for n in [
            16 * 255 - 1,
            16 * 255,
            16 * 255 + 1,
            3 * 16 * 255 + 17,
            1 << 20,
        ] {
            let all = vec![b'\n'; n];
            assert_eq!(count_byte(&all, b'\n'), n as u64);
            assert_eq!(count_byte(&all, b'x'), 0);
        }
        let data = rand_bytes(5_000_003, 99, b"abcdefgh\n");
        let naive = data.iter().filter(|&&b| b == b'\n').count() as u64;
        assert_eq!(count_byte(&data, b'\n'), naive);
        assert_eq!(
            count_byte(&data[3..], b'\n'),
            count_byte_portable(&data[3..], b'\n')
        );
    }

    #[test]
    fn count_u16_matches_naive() {
        for seed in 1..4 {
            let data = rand_bytes(200_001, seed, b"\n\0\r ");
            for start in 0..5 {
                let ends = [
                    start,
                    start + 1,
                    start + 31,
                    16 * 4096 + 3,
                    16 * 4096 * 2 + 9,
                    data.len(),
                ];
                for end in ends {
                    let s = &data[start..end];
                    for unit in [*b"\n\0", *b"\0\n", *b"\r\0", *b"\0\0"] {
                        assert_eq!(
                            count_u16(s, unit),
                            count_u16_portable(s, unit),
                            "{seed} {start}..{end} {unit:?}"
                        );
                    }
                }
            }
        }
        let n = 16 * 4096 * 3 + 5;
        let all = b"\n\0".repeat(n);
        assert_eq!(count_u16(&all, *b"\n\0"), n as u64);
        assert_eq!(count_u16(&all, *b"\0\n"), 0);
        assert_eq!(count_u16(&all[1..], *b"\0\n"), n as u64 - 1);
    }

    #[test]
    fn count_nl_utf16_respects_alignment() {
        let text: String = (0..5000).map(|i| format!("рядок {i}\n")).collect();
        let le: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let be: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        for (enc, data) in [(Encoding::Utf16Le, &le), (Encoding::Utf16Be, &be)] {
            let codec = Codec::new(enc, NlByte::Lf, 0);
            assert_eq!(codec.count_nl(data, 0), 5000);
            // At an odd absolute offset the first byte is the second half of a unit.
            assert_eq!(codec.count_nl(&data[1..], 1), 5000);
            for mid in [12_344, 12_346] {
                assert_eq!(
                    codec.count_nl(&data[..mid], 0) + codec.count_nl(&data[mid..], mid as u64),
                    5000,
                    "{mid}"
                );
            }
        }
    }

    #[test]
    fn detects_boms() {
        assert_eq!(
            detect_encoding(b"\xEF\xBB\xBFhi", true),
            (Encoding::Utf8, 3)
        );
        assert_eq!(
            detect_encoding(b"\xFF\xFEh\0i\0", true),
            (Encoding::Utf16Le, 2)
        );
        assert_eq!(
            detect_encoding(b"\xFE\xFF\0h\0i", true),
            (Encoding::Utf16Be, 2)
        );
    }

    #[test]
    fn detects_utf16_without_bom() {
        let le: Vec<u8> = "hello world\nsecond line\n"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        assert_eq!(detect_encoding(&le, true).0, Encoding::Utf16Le);
        let be: Vec<u8> = "hello world\nsecond line\n"
            .encode_utf16()
            .flat_map(|u| u.to_be_bytes())
            .collect();
        assert_eq!(detect_encoding(&be, true).0, Encoding::Utf16Be);
    }

    #[test]
    fn detects_utf8_and_single_byte() {
        assert_eq!(
            detect_encoding("привет мир\n".as_bytes(), true).0,
            Encoding::Utf8
        );
        let (cp1251, _, _) =
            encoding_rs::WINDOWS_1251.encode("Съешь же ещё этих мягких французских булок\n");
        assert_eq!(detect_encoding(&cp1251, true).0, Encoding::Windows1251);
        let (cp1252, _, _) =
            encoding_rs::WINDOWS_1252.encode("Le café est très bon à Paris, déjà vu.\n");
        assert_eq!(detect_encoding(&cp1252, true).0, Encoding::Windows1252);
        // Truncated multibyte char at the end of a partial sample is still UTF-8.
        let s = "абв".as_bytes();
        assert_eq!(detect_encoding(&s[..s.len() - 1], false).0, Encoding::Utf8);
    }

    #[test]
    fn detects_line_endings() {
        assert_eq!(detect(b"a\r\nb\r\n", true).line_ending, LineEnding::CrLf);
        assert_eq!(detect(b"a\nb\n", true).line_ending, LineEnding::Lf);
        assert_eq!(detect(b"a\r\nb\n", true).line_ending, LineEnding::Mixed);
        let d = detect(b"a\rb\rc", true);
        assert_eq!((d.line_ending, d.codec.nl), (LineEnding::Cr, NlByte::Cr));
        assert_eq!(detect(b"abc", true).line_ending, LineEnding::Unknown);
    }

    #[test]
    fn detects_binary() {
        let mut v = vec![0u8; 1000];
        v.extend_from_slice(b"some text");
        assert!(detect(&v, true).looks_binary);
        assert!(!detect(b"plain text\n", true).looks_binary);
    }

    #[test]
    fn utf16_newline_alignment() {
        let c = Codec::new(Encoding::Utf16Le, NlByte::Lf, 0);
        // U+0A0A ("\n\n" bytes) is not a newline; a real newline follows.
        let bytes = [0x0A, 0x0A, 0x41, 0x00, 0x0A, 0x00];
        assert_eq!(c.find_nl(&bytes, 0), Some(4));
        assert_eq!(c.count_nl(&bytes, 0), 1);
        assert_eq!(c.rfind_nl(&bytes, 0), Some(4));
        let be = Codec::new(Encoding::Utf16Be, NlByte::Lf, 0);
        let bytes = [0x0A, 0x0A, 0x00, 0x41, 0x00, 0x0A];
        assert_eq!(be.find_nl(&bytes, 0), Some(4));
        assert_eq!(be.count_nl(&bytes, 0), 1);
    }

    #[test]
    fn decode_invalid_never_panics() {
        let c = Codec::utf8();
        let bytes = [0xFF, 0xC3, b'a', 0xE2, 0x82];
        let mut i = 0;
        let mut out = Vec::new();
        while i < bytes.len() {
            let (ch, l) = c.decode_char(&bytes[i..]);
            out.push(ch);
            i += l;
        }
        assert_eq!(
            out,
            vec![REPLACEMENT, REPLACEMENT, 'a', REPLACEMENT, REPLACEMENT]
        );
        let u16c = Codec::new(Encoding::Utf16Le, NlByte::Lf, 0);
        assert_eq!(
            u16c.decode_char(&[0x00, 0xD8, 0x41, 0x00]),
            (REPLACEMENT, 2)
        );
        assert_eq!(u16c.decode_char(&[0x3D, 0xD8, 0x00, 0xDE]), ('😀', 4));
        assert_eq!(u16c.decode_char(&[0x41]), (REPLACEMENT, 1));
    }

    #[test]
    fn prev_char_and_snap() {
        let c = Codec::utf8();
        let s = "aé😀".as_bytes();
        assert_eq!(c.prev_char_len(s), 4);
        assert_eq!(c.prev_char_len(&s[..3]), 2);
        assert_eq!(c.snap_forward(&s[4..]), 3);
        assert_eq!(c.snap_forward(&s[3..]), 0);
    }

    #[test]
    fn single_byte_roundtrip() {
        let c = Codec::new(Encoding::Windows1251, NlByte::Lf, 0);
        let bytes = c.encode("Привет, мир!");
        assert_eq!(c.decode_lossy(&bytes), "Привет, мир!");
        assert!(!c.can_encode("日本"));
    }

    fn mb(enc: Encoding) -> Codec {
        Codec::new(enc, NlByte::Lf, 0)
    }

    #[test]
    fn gbk_roundtrip_and_unmappable() {
        let c = mb(Encoding::Gbk);
        let text = "2024-05-01 10:00:00 INFO 用户登录成功：张三\n错误码：无法连接数据库\n";
        let bytes = c.encode(text);
        assert_eq!(c.decode_lossy(&bytes), text);
        assert!(c.can_encode(text));
        assert_eq!(bytes, encoding_rs::GBK.encode(text).0.as_ref());
        // GB2312's hanzi are the same bytes in GBK.
        assert_eq!(c.encode("中文"), vec![0xD6, 0xD0, 0xCE, 0xC4]);
        assert_eq!(c.decode_lossy(&[0xD6, 0xD0, 0xCE, 0xC4]), "中文");
        // The euro sign is the single byte 0x80 in GBK.
        assert_eq!(c.encode("€"), vec![0x80]);
        assert_eq!(c.decode_lossy(&[0x80]), "€");
        assert!(!c.can_encode("😀"));
        assert_eq!(c.encode("A😀B"), b"A?B");
    }

    #[test]
    fn gb18030_roundtrip_includes_four_byte_characters() {
        let c = mb(Encoding::Gb18030);
        let text = "中文日志：用户登录成功 😀\n";
        let bytes = c.encode(text);
        assert!(bytes.len() > text.chars().filter(|c| !c.is_ascii()).count());
        assert_eq!(c.decode_lossy(&bytes), text);
        assert!(c.can_encode(text));
        assert_eq!(c.encode("中文"), vec![0xD6, 0xD0, 0xCE, 0xC4]);
        // U+1F600 is four bytes in GB18030.
        let emoji = c.encode("😀");
        assert_eq!(emoji.len(), 4);
        assert_eq!(c.decode_char(&emoji), ('😀', 4));
    }

    #[test]
    fn big5_roundtrip_and_unmappable() {
        let c = mb(Encoding::Big5);
        let text = "繁體中文測試：使用者登入成功\n";
        let bytes = c.encode(text);
        assert_eq!(c.decode_lossy(&bytes), text);
        assert!(c.can_encode(text));
        assert_eq!(c.encode("中"), vec![0xA4, 0xA4]);
        assert!(!c.can_encode("😀"));
        assert_eq!(c.encode("A😀B"), b"A?B");
        // One Big5 pair that stands for a letter with a combining tone mark.
        let pair = [0x88, 0x62];
        assert_eq!(c.decode_lossy(&pair), "Ê\u{0304}");
        assert_eq!(c.decode_char(&pair), ('Ê', 2));
        assert_eq!(c.char_len(&pair), 2);
        assert!(c.emits_two_chars(&pair));
        assert_eq!(c.prev_char_len(&[b'A', 0x88, 0x62]), 2);
    }

    #[test]
    fn multibyte_lengths_walk_like_the_decoder() {
        let samples = [
            (Encoding::Gbk, "abc 中文，标点。\r\n第二行：123"),
            (Encoding::Gb18030, "中文 😀 混合 ascii\n结束"),
            (Encoding::Big5, "abc 繁體中文，標點。\r\n第二行：123"),
        ];
        for (enc, text) in samples {
            let c = mb(enc);
            let bytes = c.encode(text);
            assert_eq!(c.decode_lossy(&bytes), text, "{enc:?}");
            let mut i = 0;
            let mut walked = String::new();
            let mut lens = Vec::new();
            let mut boundaries = vec![0usize];
            while i < bytes.len() {
                let (ch, l) = c.decode_char(&bytes[i..]);
                assert!(l >= 1 && i + l <= bytes.len(), "{enc:?} at {i}");
                walked.push(ch);
                lens.push(l);
                i += l;
                boundaries.push(i);
            }
            assert_eq!(i, bytes.len());
            assert_eq!(walked, text, "{enc:?}");
            for (k, &off) in boundaries.iter().enumerate().skip(1) {
                let from = off.saturating_sub(4);
                assert_eq!(
                    c.prev_char_len(&bytes[from..off]),
                    lens[k - 1],
                    "{enc:?} at {off}"
                );
            }
        }
    }

    #[test]
    fn multibyte_malformed_sequences_match_encoding_rs() {
        // Every two-byte input, valid or not: walking with decode_char must give what
        // encoding_rs decodes, and the lengths must cover the input exactly.
        for enc in [Encoding::Gbk, Encoding::Gb18030, Encoding::Big5] {
            let c = mb(enc);
            let rs = enc.multibyte_rs().unwrap();
            for b0 in 0u16..=255 {
                for b1 in 0u16..=255 {
                    let data = [b0 as u8, b1 as u8];
                    let (want, _) = rs.decode_without_bom_handling(&data);
                    let mut i = 0;
                    let mut got = String::new();
                    let mut steps = 0;
                    while i < data.len() {
                        let (ch, l) = c.decode_char(&data[i..]);
                        assert!(l >= 1 && i + l <= data.len(), "{enc:?} {data:02X?} at {i}");
                        got.push(ch);
                        i += l;
                        steps += 1;
                        assert!(steps <= 2);
                    }
                    if enc == Encoding::Big5 && c.emits_two_chars(&data) {
                        // The pair is one sequence that decodes to two characters; the walk
                        // yields the first (the second is a zero-width combining mark).
                        assert_eq!(
                            got.chars().next(),
                            want.chars().next(),
                            "{enc:?} {data:02X?}"
                        );
                    } else {
                        assert_eq!(got, want, "{enc:?} {data:02X?}");
                    }
                }
            }
        }
        // Malformed GB18030 four-byte forms.
        let c = mb(Encoding::Gb18030);
        assert_eq!(c.decode_char(&[0x81, 0x30, 0x41]), (REPLACEMENT, 1));
        assert_eq!(c.decode_lossy(&[0x81, 0x30, 0x41]), "\u{FFFD}0A");
        assert_eq!(c.decode_char(&[0x81, 0x30, 0x81, 0x41]), (REPLACEMENT, 1));
        let odd = [0x81, 0x30, 0x81, 0x41];
        assert_eq!(
            c.decode_lossy(&odd),
            encoding_rs::GB18030.decode_without_bom_handling(&odd).0
        );
        assert_eq!(c.decode_char(&[0x81, 0x30, 0x81, 0x30]), ('\u{0080}', 4));
        assert_eq!(c.decode_char(&[0xFE, 0x39, 0xFE, 0x39]), (REPLACEMENT, 4));
        assert_eq!(c.decode_char(&[0xD6, 0xFF]), (REPLACEMENT, 2));
        assert_eq!(c.decode_char(&[0xD6, 0x7F]), (REPLACEMENT, 1));
        // A truncated sequence at the end of the file is one replacement character.
        assert_eq!(c.decode_char(&[0xD6]), (REPLACEMENT, 1));
        assert_eq!(c.decode_char(&[0xD6, 0x30]), (REPLACEMENT, 2));
        assert_eq!(c.decode_char(&[0xD6, 0x30, 0x81]), (REPLACEMENT, 3));
    }

    #[test]
    fn prev_char_handles_ascii_trails_and_bad_high_trails() {
        let gbk = mb(Encoding::Gbk);
        // 0x81 0x41 is one GBK character whose trail byte is the ASCII letter A.
        let data = [b'A', 0x81, 0x41, b'B'];
        assert_eq!(gbk.char_len(&data[1..]), 2);
        assert_eq!(gbk.prev_char_len(&data[..3]), 2);
        assert_eq!(gbk.prev_char_len(&data[..4]), 1);
        let big5 = mb(Encoding::Big5);
        // 一 is A4 40 in Big5: the trail byte '@' is printable ASCII.
        let pair = [0xA4, 0x40];
        assert_eq!(big5.decode_lossy(&pair), "一");
        assert_eq!(big5.prev_char_len(&[b'A', 0xA4, 0x40]), 2);
        // A lead byte followed by an invalid high trail byte is one replacement character.
        for bad in [0x80, 0xA0, 0xFF] {
            assert_eq!(big5.char_len(&[0x81, bad]), 2);
            assert_eq!(big5.prev_char_len(&[b'A', 0x81, bad]), 2);
        }
        // A lead byte followed by an invalid ASCII byte takes only the lead; the ASCII byte
        // after it is a character of its own.
        assert_eq!(big5.prev_char_len(&[b'A', 0x81, b' ']), 1);
        assert_eq!(gbk.prev_char_len(&[b'A', 0x81, b' ']), 1);
    }

    #[test]
    fn detects_chinese_encodings() {
        let gbk_text = "2024-05-01 10:00:00 INFO 用户登录成功，正在处理订单。\n2024-05-01 10:00:01 WARN 数据库连接超时，请稍后重试。\n";
        let gbk = encoding_rs::GBK.encode(gbk_text).0.into_owned();
        assert_eq!(detect_encoding(&gbk, true).0, Encoding::Gbk);
        let big5_text = "2024-05-01 10:00:00 INFO 使用者登入成功，系統正在處理訂單。\n2024-05-01 10:00:01 WARN 資料庫連線逾時，請稍後重試。\n";
        let big5 = encoding_rs::BIG5.encode(big5_text).0.into_owned();
        assert_eq!(detect_encoding(&big5, true).0, Encoding::Big5);
        let gb_text = "中文日志：用户登录成功 😀\n";
        let gb = encoding_rs::GB18030.encode(gb_text).0.into_owned();
        assert_eq!(detect_encoding(&gb, true).0, Encoding::Gb18030);
    }

    #[test]
    fn detects_short_chinese_logs() {
        // Logs much shorter than the 1 MB sample still get their encoding right.
        for s in [
            "中文\n",
            "用户登录成功\n",
            "错误：连接超时\n",
            "2024-05-01 10:00:00 INFO 用户登录成功\n",
            "2024-05-01 10:00:00 ERROR 数据库连接失败，请检查网络设置。\n",
            "系统启动完成\n正在加载配置文件...\n加载成功\n",
        ] {
            let bytes = encoding_rs::GBK.encode(s).0.into_owned();
            assert_eq!(detect_encoding(&bytes, true).0, Encoding::Gbk, "{s:?}");
        }
        for s in ["使用者登入成功\n", "繁體中文\n", "錯誤：連線逾時\n"] {
            let bytes = encoding_rs::BIG5.encode(s).0.into_owned();
            assert_eq!(detect_encoding(&bytes, true).0, Encoding::Big5, "{s:?}");
        }
    }
}
