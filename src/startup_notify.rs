//! Ends the desktop's launch feedback (the busy cursor) on X11 for a launch that handed its
//! files to the BigText already running: it maps no window, so without the "remove" message of
//! the startup-notification specification the launcher keeps it going until a timeout (GTK's
//! is 30 s).

use std::sync::atomic::{AtomicBool, Ordering};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask, WindowClass,
};
use x11rb::wrapper::ConnectionExt as _;

/// Tells the desktop that this launch is done, when it started with a startup id on X11.
/// Safe to call more than once: sends the notification at most once per process.
pub fn finish() {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return;
    }
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some(id) = std::env::var("DESKTOP_STARTUP_ID")
        .ok()
        .filter(|id| !id.is_empty())
    {
        let _ = send(&format!("remove: ID={}", quote(&id)));
    }
}

/// A value as the specification writes it: quoted when it has a space, a quote or a backslash.
fn quote(value: &str) -> String {
    if value.contains([' ', '"', '\\']) {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        value.to_string()
    }
}

/// The message with its ending zero byte, in the 20-byte pieces of the client messages.
fn pieces(message: &str) -> Vec<[u8; 20]> {
    let mut bytes = message.as_bytes().to_vec();
    bytes.push(0);
    bytes
        .chunks(20)
        .map(|c| {
            let mut piece = [0; 20];
            piece[..c.len()].copy_from_slice(c);
            piece
        })
        .collect()
}

fn send(message: &str) -> Option<()> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let atom = |name: &[u8]| Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom);
    let (begin, more) = (
        atom(b"_NET_STARTUP_INFO_BEGIN")?,
        atom(b"_NET_STARTUP_INFO")?,
    );
    // The specification names a window of the sender in each message.
    let window = conn.generate_id().ok()?;
    conn.create_window(
        0,
        window,
        root,
        -100,
        -100,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new(),
    )
    .ok()?;
    for (i, piece) in pieces(message).into_iter().enumerate() {
        let kind = if i == 0 { begin } else { more };
        let event = ClientMessageEvent::new(8, window, kind, piece);
        conn.send_event(false, root, EventMask::PROPERTY_CHANGE, event)
            .ok()?;
    }
    conn.destroy_window(window).ok()?;
    // Delivered before the process exits.
    conn.sync().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_quoted_as_the_specification_asks() {
        assert_eq!(quote("kwin-7_TIME123"), "kwin-7_TIME123");
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }

    #[test]
    fn the_message_goes_in_pieces_of_20_bytes_ending_with_a_zero() {
        let p = pieces("remove: ID=0123456789");
        assert_eq!(p.len(), 2);
        assert_eq!(&p[0], b"remove: ID=012345678");
        assert_eq!(&p[1][..3], b"9\0\0");
        // A message of exactly 20 bytes needs a second piece for its zero.
        assert_eq!(pieces("12345678901234567890").len(), 2);
        assert_eq!(pieces("1234567890123456789").len(), 1);
    }
}
