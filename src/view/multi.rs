//! Multiple cursors: Ctrl+D adds the next occurrence of the selection, Alt+F3 selects all of
//! them, Ctrl+Alt+Up/Down add a cursor on the line above or below, Alt+Shift+I splits the
//! selection into lines, Ctrl+click and Alt+click add a cursor. Typing, pasting, Backspace,
//! Delete (with Ctrl, a word), Enter and Tab change the text at every cursor as one undoable
//! edit; the arrows (with Ctrl, by words), Home and End move them all, with Shift selecting;
//! Esc goes back to one cursor.

use egui::{Context, Event, Key};

use bigtext::text::rows;

use crate::app::document::Document;
use crate::view::text_view::{move_horizontal_from, vertical_target};

/// The most cursors one command makes (splitting a selection, every occurrence): edits at
/// every cursor run on the UI thread.
pub const MAX_CURSORS: usize = 10_000;

pub enum MultiEdit {
    Insert(String),
    /// One text per cursor, top to bottom (pasting as many lines as there are cursors).
    PerCursor(Vec<String>),
    Backspace,
    Delete,
}

/// Every selection as (start, end, primary), in text order, with overlapping ones merged.
pub fn selections(doc: &Document) -> Vec<(u64, u64, bool)> {
    let v = &doc.view;
    let mut all: Vec<(u64, u64, bool)> = std::iter::once((v.anchor, v.caret, true))
        .chain(v.extra.iter().map(|&(a, c)| (a, c, false)))
        .map(|(a, c, p)| (a.min(c), a.max(c), p))
        .collect();
    all.sort_by_key(|x| (x.0, x.1));
    let mut out: Vec<(u64, u64, bool)> = Vec::with_capacity(all.len());
    for (s, e, p) in all {
        match out.last_mut() {
            Some(last) if s < last.1 || (s == last.0 && e == last.1) => {
                last.1 = last.1.max(e);
                last.2 |= p;
            }
            _ => out.push((s, e, p)),
        }
    }
    out
}

/// Every cursor as (anchor, caret, primary), the primary one first, then `extra` in its order.
fn cursors(doc: &Document) -> Vec<(u64, u64, bool)> {
    std::iter::once((doc.view.anchor, doc.view.caret, true))
        .chain(doc.view.extra.iter().map(|&(a, c)| (a, c, false)))
        .collect()
}

/// Puts the cursors back: the primary one into the view's caret, the others into `extra`.
fn set_cursors(doc: &mut Document, cursors: Vec<(u64, u64, bool)>) {
    let mut extra = Vec::with_capacity(cursors.len());
    let mut primary = None;
    for (a, c, p) in cursors {
        if p && primary.is_none() {
            primary = Some((a, c));
        } else {
            extra.push((a, c));
        }
    }
    let (a, c) = primary
        .or_else(|| extra.pop())
        .unwrap_or((doc.view.anchor, doc.view.caret));
    doc.view.anchor = a;
    doc.view.caret = c;
    doc.view.extra = extra;
    doc.view.extra_version = doc.version;
    doc.view.extra_goals.clear();
    doc.view.desired_cell = None;
}

/// Makes `sels` (anchor, caret) the cursors, `sels[primary]` the main one. Nothing changes
/// for an empty list.
pub fn set_all(doc: &mut Document, sels: &[(u64, u64)], primary: usize) {
    if sels.is_empty() {
        return;
    }
    let list = sels
        .iter()
        .enumerate()
        .map(|(i, &(a, c))| (a, c, i == primary))
        .collect();
    set_cursors(doc, list);
    doc.view.block = None;
    doc.view.scroll_to_caret = true;
}

/// Adds a cursor (or selection), keeping the current one as an extra cursor.
pub fn add_cursor(doc: &mut Document, anchor: u64, caret: u64) {
    let len = doc.buf.len();
    let (anchor, caret) = (
        anchor.clamp(doc.min_caret(), len),
        caret.clamp(doc.min_caret(), len),
    );
    if doc.view.extra.is_empty() {
        doc.view.extra_version = doc.version;
    }
    let old = (doc.view.anchor, doc.view.caret);
    if old != (anchor, caret) && !doc.view.extra.contains(&(anchor, caret)) {
        doc.view.extra.push(old);
    }
    doc.view.extra.retain(|x| *x != (anchor, caret));
    doc.view.anchor = anchor;
    doc.view.caret = caret;
    doc.view.extra_goals.clear();
}

/// Ctrl+Alt+Up/Down: a cursor on the row above the topmost cursor (`up`) or below the lowest
/// one, in the same cell column, which it keeps through shorter lines when pressed again.
/// Returns false at the first or last row.
pub fn add_cursor_line(doc: &mut Document, up: bool, wrap: Option<usize>) -> bool {
    doc.view.block = None;
    let all = cursors(doc);
    let pick = all.iter().enumerate().map(|(i, x)| (x.1, i));
    let Some((c, i)) = (if up { pick.min() } else { pick.max() }) else {
        return false;
    };
    // The main cursor is the one added last; its column is the one to keep.
    let goal = if i == 0 { doc.view.desired_cell } else { None };
    let Some((off, cell)) = vertical_target(doc, c, if up { -1 } else { 1 }, wrap, goal) else {
        return false;
    };
    let same_row = |a: u64, b: u64| {
        rows::row_at(&doc.buf, a, wrap)
            .ok()
            .zip(rows::row_at(&doc.buf, b, wrap).ok())
            .is_some_and(|(x, y)| x.start == y.start)
    };
    if same_row(off, c) {
        return false;
    }
    add_cursor(doc, off, off);
    doc.view.desired_cell = Some(cell);
    doc.view.scroll_to_caret = true;
    true
}

/// Alt+Shift+I: every selection becomes one per line it covers (without the line break), with
/// the caret at the end of each; a selection that ends at a line's start leaves that line out.
/// Returns how many cursors there are, or `None` (nothing changed) if there would be more than
/// [`MAX_CURSORS`].
pub fn split_into_lines(doc: &mut Document) -> Option<usize> {
    let len = doc.buf.len();
    let mut out: Vec<(u64, u64, bool)> = Vec::new();
    for (s, e, primary) in selections(doc) {
        if s == e {
            out.push((s, s, primary));
            continue;
        }
        let mut from = s;
        let mut first = true;
        let Ok(mut seg) = rows::seg_containing(&doc.buf, s) else {
            out.push((s, e, primary));
            continue;
        };
        loop {
            if seg.has_nl || seg.is_last(len) {
                let to = seg.content_end.min(e).max(from);
                out.push((from, to, primary && first));
                first = false;
                if out.len() > MAX_CURSORS {
                    return None;
                }
                from = seg.next;
                if from >= e {
                    break;
                }
            }
            match rows::next_seg(&doc.buf, &seg) {
                Ok(Some(n)) if n.start < e => seg = n,
                // The rest of the selection, unread or past the end, stays one piece.
                _ => {
                    if from < e {
                        out.push((from, e, primary && first));
                    }
                    break;
                }
            }
        }
    }
    let n = out.len();
    set_cursors(doc, out);
    doc.view.block = None;
    doc.view.scroll_to_caret = true;
    Some(n)
}

/// Up/Down (`n` = -1 / 1) for every cursor; each keeps its own cell column through shorter
/// lines while Up and Down are pressed in a row.
fn move_vertical_all(doc: &mut Document, n: i64, shift: bool, wrap: Option<usize>) {
    let all = cursors(doc);
    let goals = std::mem::take(&mut doc.view.extra_goals);
    let goals = (goals.len() == all.len()).then_some(goals);
    let mut out: Vec<(u64, u64, bool)> = Vec::with_capacity(all.len());
    let mut kept: Vec<u32> = Vec::with_capacity(all.len());
    for (i, (a, c, p)) in all.into_iter().enumerate() {
        let goal = goals.as_ref().map(|g| g[i]);
        let (off, cell) = vertical_target(doc, c, n, wrap, goal).unwrap_or((c, goal.unwrap_or(0)));
        let m = (if shift { a } else { off }, off, p);
        // Cursors that meet become one.
        match out.iter_mut().find(|x| x.0 == m.0 && x.1 == m.1) {
            Some(x) => x.2 |= m.2,
            None => {
                out.push(m);
                kept.push(cell);
            }
        }
    }
    set_cursors(doc, out);
    // The main cursor stays first and `extra` keeps the order, as `extra_goals` lists them.
    doc.view.desired_cell = kept.first().copied();
    doc.view.extra_goals = kept;
    doc.view.scroll_to_caret = true;
}

/// Applies `e` at every cursor as one undoable edit. Returns false if nothing changed.
pub fn edit_all(doc: &mut Document, e: MultiEdit) -> bool {
    if !doc.editable() {
        return false;
    }
    let codec = doc.buf.codec;
    let (min, len) = (doc.min_caret(), doc.buf.len());
    let sels = selections(doc);
    let mut edits: Vec<(std::ops::Range<u64>, Vec<u8>)> = Vec::with_capacity(sels.len());
    let mut after: Vec<(u64, u64, bool)> = Vec::with_capacity(sels.len());
    let mut shift = 0i64;
    let mut prev_end = 0u64;
    for (i, &(s, end, primary)) in sels.iter().enumerate() {
        let (mut s, mut end) = (s, end);
        match &e {
            // A CRLF pair goes as one line break, as with a single caret.
            MultiEdit::Backspace if s == end && s > min => {
                s = match doc.crlf_before(s) {
                    Some(n) => s - n,
                    None => doc.buf.prev_char(s),
                }
            }
            MultiEdit::Delete if s == end && end < len => {
                end = doc.off_crlf(doc.buf.next_char(end), true)
            }
            _ => {}
        }
        s = s.max(prev_end);
        end = end.max(s);
        let text = match &e {
            MultiEdit::Insert(t) => codec.encode(t),
            MultiEdit::PerCursor(v) => codec.encode(v.get(i).map(String::as_str).unwrap_or("")),
            _ => Vec::new(),
        };
        let pos = (s as i64 + shift) as u64 + text.len() as u64;
        after.push((pos, pos, primary));
        shift += text.len() as i64 - (end - s) as i64;
        prev_end = end;
        if s != end || !text.is_empty() {
            edits.push((s..end, text));
        }
    }
    if edits.is_empty() {
        return false;
    }
    let batch = doc.buf.build_batch(&edits);
    let swap = doc.buf.apply_batch(batch);
    let p = after.iter().find(|x| x.2).map(|x| x.0).unwrap_or(0);
    doc.record(swap, (p, p));
    set_cursors(doc, after);
    true
}

/// Moves every cursor with `f(anchor, caret) -> (anchor, caret)`.
fn move_all(doc: &mut Document, f: impl Fn(&Document, u64, u64) -> (u64, u64)) {
    let v: Vec<(u64, u64, bool)> = std::iter::once((doc.view.anchor, doc.view.caret, true))
        .chain(doc.view.extra.iter().map(|&(a, c)| (a, c, false)))
        .collect();
    let moved: Vec<(u64, u64, bool)> = v
        .into_iter()
        .map(|(a, c, p)| {
            let (a, c) = f(doc, a, c);
            (a, c, p)
        })
        .collect();
    // Cursors that meet become one.
    let mut out: Vec<(u64, u64, bool)> = Vec::with_capacity(moved.len());
    for m in moved {
        match out.iter_mut().find(|x| x.0 == m.0 && x.1 == m.1) {
            Some(x) => x.2 |= m.2,
            None => out.push(m),
        }
    }
    set_cursors(doc, out);
    doc.view.scroll_to_caret = true;
}

/// The selected texts, top to bottom, one per line.
fn selected_text(doc: &Document) -> String {
    let eol = if doc.line_ending == bigtext::encoding::LineEnding::CrLf {
        "\r\n"
    } else {
        "\n"
    };
    selections(doc)
        .into_iter()
        .filter(|(s, e, _)| e > s && e - s <= 1 << 20)
        .filter_map(|(s, e, _)| doc.buf.read(s..e).map(|b| doc.buf.codec.decode_lossy(&b)))
        .collect::<Vec<_>>()
        .join(eol)
}

/// Handles an input event when there are several cursors; returns true if it was used.
pub fn handle_event(ctx: &Context, doc: &mut Document, ev: &Event, wrap: Option<usize>) -> bool {
    if doc.view.extra.is_empty() {
        return false;
    }
    let vertical = matches!(
        ev,
        Event::Key {
            key: Key::ArrowUp | Key::ArrowDown,
            modifiers: egui::Modifiers {
                command: false,
                alt: false,
                ..
            },
            ..
        }
    );
    if !vertical {
        doc.view.extra_goals.clear();
    }
    match ev {
        Event::Text(t) if !t.chars().all(|c| c.is_control()) => {
            edit_all(doc, MultiEdit::Insert(t.clone()));
        }
        Event::Ime(egui::ImeEvent::Commit(t)) if !t.is_empty() => {
            edit_all(doc, MultiEdit::Insert(t.clone()));
        }
        Event::Paste(s) => {
            let lines: Vec<String> = s.lines().map(str::to_string).collect();
            let n = selections(doc).len();
            let e = if n > 1 && lines.len() == n {
                MultiEdit::PerCursor(lines)
            } else {
                MultiEdit::Insert(s.clone())
            };
            edit_all(doc, e);
        }
        Event::Copy | Event::Cut => {
            ctx.copy_text(selected_text(doc));
            // Selections over 1 MB are left out of the clipboard, so a cut deletes nothing.
            let all_copied = selections(doc).iter().all(|(s, e, _)| e - s <= 1 << 20);
            if matches!(ev, Event::Cut) && all_copied {
                edit_all(doc, MultiEdit::Insert(String::new()));
            }
        }
        Event::Key {
            key,
            pressed: true,
            modifiers: m,
            ..
        } => {
            let (shift, cmd) = (m.shift, m.command);
            match key {
                Key::ArrowUp | Key::ArrowDown if vertical => {
                    let n = if *key == Key::ArrowUp { -1 } else { 1 };
                    move_vertical_all(doc, n, shift, wrap);
                }
                Key::ArrowLeft | Key::ArrowRight if cmd && !m.alt => {
                    let right = *key == Key::ArrowRight;
                    move_all(doc, |d, a, c| {
                        let n = move_horizontal_from(d, c, wrap, right, true);
                        (if shift { a } else { n }, n)
                    });
                }
                // Ctrl+Backspace / Ctrl+Delete: the word before / after each caret (or its
                // selection).
                Key::Backspace | Key::Delete if cmd && !m.alt => {
                    if doc.editable() {
                        let right = *key == Key::Delete;
                        move_all(doc, |d, a, c| {
                            if a != c {
                                return (a, c);
                            }
                            (move_horizontal_from(d, c, wrap, right, true), c)
                        });
                        edit_all(doc, MultiEdit::Insert(String::new()));
                    }
                }
                Key::Backspace if !cmd => {
                    edit_all(doc, MultiEdit::Backspace);
                }
                Key::Delete if !cmd => {
                    edit_all(doc, MultiEdit::Delete);
                }
                Key::Enter => {
                    let nl = doc
                        .buf
                        .codec
                        .decode_lossy(&doc.buf.codec.line_break(doc.line_ending));
                    edit_all(doc, MultiEdit::Insert(nl));
                }
                Key::Tab if !shift && !cmd => {
                    edit_all(doc, MultiEdit::Insert("\t".into()));
                }
                Key::ArrowLeft | Key::ArrowRight if !cmd => {
                    let right = *key == Key::ArrowRight;
                    move_all(doc, |d, a, c| {
                        if !shift && a != c {
                            let p = if right { a.max(c) } else { a.min(c) };
                            return (p, p);
                        }
                        let n = if right {
                            d.off_crlf(rows::next_stop(&d.buf, c), true)
                        } else {
                            d.off_crlf(rows::prev_stop(&d.buf, c), false)
                                .max(d.min_caret())
                        };
                        (if shift { a } else { n }, n)
                    });
                }
                Key::Home | Key::End if !cmd => {
                    let end = *key == Key::End;
                    move_all(doc, |d, a, c| {
                        let n = match rows::row_at(&d.buf, c, wrap) {
                            Ok(r) if end => r.end,
                            Ok(r) => r.start.max(d.min_caret()),
                            Err(_) => c,
                        };
                        (if shift { a } else { n }, n)
                    });
                }
                Key::Escape => {
                    doc.view.extra.clear();
                }
                // Only clear for single-cursor commands handled by text_view::handle_key.
                // A printable key press precedes the Text event that edits every cursor.
                _ => {
                    if matches!(
                        key,
                        Key::ArrowUp
                            | Key::ArrowDown
                            | Key::ArrowLeft
                            | Key::ArrowRight
                            | Key::PageUp
                            | Key::PageDown
                            | Key::Home
                            | Key::End
                            | Key::Backspace
                            | Key::Delete
                    ) || cmd
                        && (matches!(key, Key::A | Key::Z | Key::Y) || shift && *key == Key::K)
                    {
                        doc.view.extra.clear();
                    }
                    return false;
                }
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> (tempfile::TempDir, Document) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.txt");
        std::fs::write(&path, text).unwrap();
        let src = std::sync::Arc::new(
            bigtext::file::Source::open(&path, bigtext::file::OpenMode::Auto).unwrap(),
        );
        let det = bigtext::encoding::detect(&src.read(0..src.len()).unwrap(), true);
        let mut d = Document::loading(1, path);
        d.install(src, det, None, bigtext::jobs::noop_waker());
        (dir, d)
    }

    fn text(d: &Document) -> String {
        String::from_utf8(d.buf.read(0..d.buf.len()).unwrap().to_vec()).unwrap()
    }

    fn press(d: &mut Document, key: Key, modifiers: egui::Modifiers) -> bool {
        let ev = Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        handle_event(&Context::default(), d, &ev, None)
    }

    fn carets(d: &Document) -> Vec<(u64, u64)> {
        selections(d).iter().map(|x| (x.0, x.1)).collect()
    }

    #[test]
    fn cursors_on_the_lines_above_and_below_keep_the_column() {
        // Lines at 0..6, 7..9, 10..16.
        let (_t, mut d) = doc("abcdef\nab\nabcdef\n");
        d.select(4, 4);
        assert!(add_cursor_line(&mut d, false, None));
        // The short line gets its end, the next one column 4 again.
        assert_eq!(carets(&d), vec![(4, 4), (9, 9)]);
        assert!(add_cursor_line(&mut d, false, None));
        assert_eq!(carets(&d), vec![(4, 4), (9, 9), (14, 14)]);
        // The new cursor is the main one.
        assert_eq!(d.view.caret, 14);
        // Nothing above the first line.
        assert!(!add_cursor_line(&mut d, true, None));
        assert!(edit_all(&mut d, MultiEdit::Insert("|".into())));
        assert_eq!(text(&d), "abcd|ef\nab|\nabcd|ef\n");
    }

    #[test]
    fn up_and_down_move_every_cursor_in_its_own_column() {
        // Lines at 0..6, 7..9, 10..16, 17..23.
        let (_t, mut d) = doc("abcdef\nab\nabcdef\nabcdef");
        d.select(4, 4);
        add_cursor(&mut d, 14, 14);
        let none = egui::Modifiers::NONE;
        assert!(press(&mut d, Key::ArrowDown, none));
        assert_eq!(carets(&d), vec![(9, 9), (21, 21)]);
        // Through the short line the first one keeps column 4; the last one stops at the end.
        assert!(press(&mut d, Key::ArrowDown, none));
        assert_eq!(carets(&d), vec![(14, 14), (23, 23)]);
        assert!(press(&mut d, Key::ArrowUp, none));
        assert_eq!(carets(&d), vec![(9, 9), (14, 14)]);
        // Shift+Up selects from each cursor.
        assert!(press(&mut d, Key::ArrowUp, egui::Modifiers::SHIFT));
        assert_eq!(carets(&d), vec![(4, 9), (9, 14)]);
        assert_eq!(d.view.extra.len(), 1);
    }

    #[test]
    fn words_move_and_go_at_every_cursor() {
        let (_t, mut d) = doc("foo bar\nfoo bar\n");
        d.select(7, 7);
        add_cursor(&mut d, 15, 15);
        let ctrl = egui::Modifiers::COMMAND;
        assert!(press(&mut d, Key::ArrowLeft, ctrl));
        assert_eq!(carets(&d), vec![(4, 4), (12, 12)]);
        assert!(press(&mut d, Key::ArrowRight, ctrl));
        assert_eq!(carets(&d), vec![(7, 7), (15, 15)]);
        assert!(press(&mut d, Key::Backspace, ctrl));
        assert_eq!(text(&d), "foo \nfoo \n");
        assert_eq!(carets(&d), vec![(4, 4), (9, 9)]);
        // One undo step.
        d.undo();
        assert_eq!(text(&d), "foo bar\nfoo bar\n");
    }

    #[test]
    fn a_selection_splits_into_its_lines() {
        // Lines at 0..3, 4..7, 8..13.
        let (_t, mut d) = doc("one\ntwo\nthree\nfour");
        d.select(1, 14);
        assert_eq!(split_into_lines(&mut d), Some(3));
        // Without the line breaks, and not the empty start of "four".
        assert_eq!(carets(&d), vec![(1, 3), (4, 7), (8, 13)]);
        assert_eq!(d.view.caret, 3);
        d.view.extra.clear();
        d.select(5, 21);
        assert_eq!(split_into_lines(&mut d), Some(3));
        assert_eq!(carets(&d), vec![(5, 7), (8, 13), (14, 18)]);
        // Typing replaces every piece.
        assert!(edit_all(&mut d, MultiEdit::Insert("x".into())));
        assert_eq!(text(&d), "one\ntx\nx\nx");
        // CRLF: the pair is left out.
        let (_t, mut d) = doc("ab\r\ncd\r\n");
        d.select(0, 8);
        assert_eq!(split_into_lines(&mut d), Some(2));
        assert_eq!(carets(&d), vec![(0, 2), (4, 6)]);
    }

    #[test]
    fn too_many_lines_change_nothing() {
        let (_t, mut d) = doc(&"x\n".repeat(MAX_CURSORS + 1));
        let len = d.buf.len();
        d.select(0, len);
        assert_eq!(split_into_lines(&mut d), None);
        assert!(d.view.extra.is_empty());
        assert_eq!((d.view.anchor, d.view.caret), (0, len));
        d.select(0, len - 2);
        assert_eq!(split_into_lines(&mut d), Some(MAX_CURSORS));
    }

    #[test]
    fn set_all_makes_the_given_one_the_main_cursor() {
        let (_t, mut d) = doc("ab ab ab");
        set_all(&mut d, &[(0, 2), (3, 5), (6, 8)], 1);
        assert_eq!((d.view.anchor, d.view.caret), (3, 5));
        assert_eq!(carets(&d), vec![(0, 2), (3, 5), (6, 8)]);
    }

    #[test]
    fn text_after_a_key_press_reaches_every_cursor() {
        let (_dir, mut d) = doc("a\nb");
        add_cursor(&mut d, 2, 2);
        let ctx = Context::default();
        for ev in [
            Event::Key {
                key: Key::X,
                physical_key: Some(Key::X),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
            Event::Text("x".into()),
        ] {
            crate::view::text_view::handle_event(
                &ctx,
                &mut d,
                ev,
                None,
                crate::view::highlight::Lang::Plain,
                &mut Vec::new(),
            );
        }
        assert_eq!(text(&d), "xa\nxb");
        assert_eq!(carets(&d), [(1, 1), (4, 4)]);
    }

    #[test]
    fn typing_and_deleting_at_every_cursor() {
        let (_t, mut d) = doc("foo x foo y foo\n");
        // Three cursors after each "foo".
        d.select(3, 3);
        add_cursor(&mut d, 9, 9);
        add_cursor(&mut d, 15, 15);
        assert!(edit_all(&mut d, MultiEdit::Insert("!".into())));
        assert_eq!(text(&d), "foo! x foo! y foo!\n");
        assert_eq!(
            selections(&d).iter().map(|x| x.0).collect::<Vec<_>>(),
            vec![4, 11, 18]
        );
        assert!(edit_all(&mut d, MultiEdit::Backspace));
        assert!(edit_all(&mut d, MultiEdit::Backspace));
        assert_eq!(text(&d), "fo x fo y fo\n");
        // Each change at all cursors is one undo step.
        d.undo();
        d.undo();
        assert_eq!(text(&d), "foo! x foo! y foo!\n");
        d.undo();
        assert_eq!(text(&d), "foo x foo y foo\n");
    }

    #[test]
    fn crlf_pairs_go_as_one_break_at_every_cursor() {
        let (_t, mut d) = doc("ab\r\ncd\r\nx");
        d.select(4, 4);
        add_cursor(&mut d, 8, 8);
        assert!(edit_all(&mut d, MultiEdit::Backspace));
        assert_eq!(text(&d), "abcdx");
        d.undo();
        d.select(2, 2);
        add_cursor(&mut d, 6, 6);
        assert!(edit_all(&mut d, MultiEdit::Delete));
        assert_eq!(text(&d), "abcdx");
        d.undo();
        // Moving right from before a CR goes past the whole pair.
        assert_eq!(d.off_crlf(3, true), 4);
        assert_eq!(d.off_crlf(3, false), 2);
        assert_eq!(d.off_crlf(4, true), 4);
    }

    /// A batch edit (Replace All) keeps the old selection offsets: they are moved into the text
    /// and onto a character boundary, so later edits cannot hang or write broken UTF-8.
    #[test]
    fn a_selection_from_before_a_batch_edit_is_fitted_to_the_text() {
        let (_t, mut d) = doc("foo foo foo");
        let edits: Vec<_> = [0u64, 4, 8]
            .iter()
            .map(|&s| (s..s + 3, b"x".to_vec()))
            .collect();
        let batch = d.buf.build_batch(&edits);
        let swap = d.buf.apply_batch(batch);
        d.record(swap, (11, 11));
        assert_eq!(text(&d), "x x x");
        assert_eq!((d.view.anchor, d.view.caret), (5, 5));
        // An edit range past the end is cut to it instead of looping forever.
        let batch = d.buf.build_batch(&[(10..10, b"!".to_vec())]);
        let swap = d.buf.apply_batch(batch);
        d.record(swap, (5, 5));
        assert_eq!(text(&d), "x x x!");

        let (_t, mut d) = doc("a\u{e9}");
        let batch = d.buf.build_batch(&[(0..1, "\u{20ac}".as_bytes().to_vec())]);
        let swap = d.buf.apply_batch(batch);
        d.record(swap, (1, 1));
        assert_eq!(d.view.caret, 3, "inside the 3-byte euro sign");
        d.insert_text("z");
        assert_eq!(text(&d), "\u{20ac}z\u{e9}");
    }

    #[test]
    fn selections_are_replaced_and_overlaps_merge() {
        let (_t, mut d) = doc("aa bb aa bb\n");
        d.select(0, 2);
        add_cursor(&mut d, 6, 8);
        add_cursor(&mut d, 6, 8);
        assert_eq!(selections(&d).len(), 2);
        assert!(edit_all(
            &mut d,
            MultiEdit::PerCursor(vec!["1".into(), "2".into()])
        ));
        assert_eq!(text(&d), "1 bb 2 bb\n");
        assert!(edit_all(&mut d, MultiEdit::Delete));
        assert_eq!(text(&d), "1bb 2bb\n");
    }

    #[test]
    fn cursors_at_the_ends_stay_put() {
        let (_t, mut d) = doc("ab");
        d.select(0, 0);
        add_cursor(&mut d, 2, 2);
        assert!(edit_all(&mut d, MultiEdit::Backspace));
        assert_eq!(text(&d), "a");
        assert!(edit_all(&mut d, MultiEdit::Delete));
        assert_eq!(text(&d), "");
        assert!(!edit_all(&mut d, MultiEdit::Delete));
    }
}
