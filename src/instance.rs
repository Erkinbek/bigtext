//! One window for every launch: a second `bigtext app.log:120` hands its files to the BigText
//! already running (which opens them in new tabs and comes to the front) instead of starting
//! another process. The running one listens on a loopback port written, with a random token,
//! to a lock file next to the settings, which only this user can read; `--new-window` skips it.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use bigtext::search::Query;

use crate::app::raise::Raiser;
use crate::app::StartOptions;

const MAGIC: &str = "bigtext-open 1";

/// The lock file (`BIGTEXT_INSTANCE_DIR` for tests).
pub fn lock_path() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("BIGTEXT_INSTANCE_DIR") {
        return Some(PathBuf::from(d).join("instance.lock"));
    }
    Some(crate::app::extras::state_file()?.with_file_name("instance.lock"))
}

/// The token the desktop gave this launch, if it can go on a line of the request.
pub fn activation_token() -> Option<String> {
    std::env::var("XDG_ACTIVATION_TOKEN")
        .ok()
        .filter(|t| usable_token(t))
}

fn usable_token(token: &str) -> bool {
    !token.is_empty() && !token.contains(char::is_control)
}

/// The request's lines: files with their lines, the search, follow, hex, the activation token.
/// `activate`: with the activation token, if there is one.
pub fn encode(start: &StartOptions, token: &str, activate: bool) -> String {
    let mut s = format!("{MAGIC} {token}\n");
    for (p, line) in &start.files {
        // A remote address (user@host:/path, https://…) goes as it is.
        let remote = !p.exists() && crate::app::remote::parse(&p.to_string_lossy()).is_some();
        let abs = if remote {
            p.clone()
        } else {
            std::path::absolute(p).unwrap_or_else(|_| p.clone())
        };
        s.push_str(&format!(
            "file\t{}\t{}\n",
            abs.display(),
            line.map(|l| l.to_string()).unwrap_or_default()
        ));
    }
    if let Some(q) = &start.find {
        let flags = format!(
            "{}{}{}",
            if q.regex { "r" } else { "" },
            if q.case_sensitive { "c" } else { "" },
            if q.whole_word { "w" } else { "" }
        );
        s.push_str(&format!(
            "find\t{flags}\t{}\n",
            q.pattern.replace(['\n', '\r'], " ")
        ));
    }
    if start.follow {
        s.push_str("follow\n");
    }
    if start.hex {
        s.push_str("hex\n");
    }
    if let Some(t) = start
        .activation
        .as_deref()
        .filter(|t| activate && usable_token(t))
    {
        s.push_str(&format!("activate\t{t}\n"));
    }
    s.push_str(".\n");
    s
}

/// A request read back, when it carries `token`.
pub fn decode(lines: &[String], token: &str) -> Option<StartOptions> {
    let (head, rest) = lines.split_first()?;
    if head.strip_prefix(MAGIC)?.trim() != token {
        return None;
    }
    let mut start = StartOptions {
        files: Vec::new(),
        find: None,
        follow: false,
        hex: false,
        stdin: None,
        activation: None,
    };
    for l in rest {
        let mut it = l.splitn(3, '\t');
        match it.next()? {
            "file" => {
                let path = PathBuf::from(it.next()?);
                let line = it.next().and_then(|n| n.parse().ok());
                start.files.push((path, line));
            }
            "find" => {
                let flags = it.next()?;
                let pattern = it.next()?.to_string();
                start.find = Some(Query {
                    pattern,
                    regex: flags.contains('r'),
                    case_sensitive: flags.contains('c'),
                    whole_word: flags.contains('w'),
                    ..Default::default()
                });
            }
            "follow" => start.follow = true,
            "hex" => start.hex = true,
            "activate" => start.activation = Some(it.next()?.to_string()),
            "." => break,
            _ => return None,
        }
    }
    Some(start)
}

/// Hands `start` to the running BigText; true when it took it.
pub fn try_send(lock: &Path, start: &StartOptions) -> bool {
    match send(lock, start, true) {
        Reply::Ok => true,
        // A BigText older than the activate line refuses the whole request and opens nothing,
        // so it gets the request again without that line. Not after any other answer or the
        // wait running out: the files may have been opened then.
        Reply::Closed if start.activation.as_deref().is_some_and(usable_token) => {
            matches!(send(lock, start, false), Reply::Ok)
        }
        _ => false,
    }
}

enum Reply {
    Ok,
    /// The connection was closed without a byte back: the request was refused.
    Closed,
    Other,
}

fn send(lock: &Path, start: &StartOptions, activate: bool) -> Reply {
    let Ok(text) = std::fs::read_to_string(lock) else {
        return Reply::Other;
    };
    let mut parts = text.split_whitespace();
    let (Some(port), Some(token), pid) = (
        parts.next().and_then(|p| p.parse::<u16>().ok()),
        parts.next(),
        parts.next().and_then(|p| p.parse::<u32>().ok()),
    ) else {
        return Reply::Other;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return Reply::Other;
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(2000)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(1000)));
    // Windows lets only the foreground process give the focus away.
    #[cfg(windows)]
    if let Some(pid) = pid {
        #[link(name = "user32")]
        extern "system" {
            fn AllowSetForegroundWindow(pid: u32) -> i32;
        }
        // SAFETY: a plain Win32 call with a process id.
        unsafe {
            AllowSetForegroundWindow(pid);
        }
    }
    #[cfg(not(windows))]
    let _ = pid;
    if s.write_all(encode(start, token, activate).as_bytes())
        .is_err()
    {
        return Reply::Other;
    }
    let mut reply = String::new();
    match BufReader::new(&s).read_line(&mut reply) {
        Ok(0) => Reply::Closed,
        Ok(_) if reply.trim() == "ok" => Reply::Ok,
        _ => Reply::Other,
    }
}

/// Listens for other launches; each request goes to `deliver`. The lock file names this
/// process and is removed by [`Server::drop`], which also marks the listener as closing so
/// any concurrent launch opens its own window instead of being swallowed by a dying process.
pub struct Server {
    lock: PathBuf,
    token: String,
    closing: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        // Only while it is still ours (another window may have taken over).
        if std::fs::read_to_string(&self.lock).is_ok_and(|t| t.contains(&self.token)) {
            let _ = std::fs::remove_file(&self.lock);
        }
    }
}

fn random_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    h.write_u32(std::process::id());
    let a = h.finish();
    let mut h2 = std::collections::hash_map::RandomState::new().build_hasher();
    h2.write_u64(a);
    format!("{a:016x}{:016x}", h2.finish())
}

pub fn serve(
    lock: PathBuf,
    deliver: impl Fn(StartOptions) + Send + 'static,
) -> std::io::Result<Server> {
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let port = listener.local_addr()?.port();
    let token = random_token();
    if let Some(dir) = lock.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = lock.with_extension("lock.tmp");
    std::fs::write(&temp, format!("{port} {token} {}\n", std::process::id()))?;
    std::fs::rename(&temp, &lock)?;
    let tok = token.clone();
    let closing = Arc::new(AtomicBool::new(false));
    let stop = closing.clone();
    bigtext::jobs::spawn("instance", move || {
        for conn in listener.incoming() {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let Ok(mut s) = conn else { continue };
            let _ = s.set_read_timeout(Some(Duration::from_millis(2000)));
            let mut lines = Vec::new();
            let mut r = BufReader::new(&s);
            loop {
                let mut l = String::new();
                match r.read_line(&mut l) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let l = l.trim_end_matches(['\r', '\n']).to_string();
                        let end = l == ".";
                        lines.push(l);
                        if end || lines.len() > 10_000 {
                            break;
                        }
                    }
                }
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            if let Some(start) = decode(&lines, &tok) {
                deliver(start);
                let _ = s.write_all(b"ok\n");
            }
        }
    });
    Ok(Server {
        lock,
        token,
        closing,
    })
}

/// The channel side of [`serve`] for the app: requests become messages, and `to_front` asks
/// the window to come back (the app reads its messages only while the window is shown). On
/// Wayland a minimized window does not even see `to_front`, so `raiser` acts from here.
pub fn serve_app(
    lock: PathBuf,
    tx: Sender<crate::app::Msg>,
    waker: bigtext::jobs::Waker,
    to_front: Arc<AtomicBool>,
    raiser: Raiser,
) -> Option<Server> {
    serve(lock, move |mut start| {
        let activation = start.activation.take();
        let _ = tx.send(crate::app::Msg::OpenRequest(Box::new(start)));
        if let Some(token) = activation {
            raiser.raise(&token);
        }
        to_front.store(true, Ordering::Release);
        waker();
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_hands_over_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("instance.lock");
        let (tx, rx) = std::sync::mpsc::channel();
        let server = serve(lock.clone(), move |s| {
            let _ = tx.send(s);
        })
        .unwrap();
        let start = StartOptions {
            files: vec![
                (PathBuf::from("/logs/a b.log"), Some(120)),
                (PathBuf::from("/logs/c.log"), None),
            ],
            find: Some(Query {
                pattern: "time\tout".into(),
                regex: true,
                case_sensitive: true,
                ..Default::default()
            }),
            follow: true,
            hex: true,
            stdin: None,
            activation: None,
        };
        assert!(try_send(&lock, &start));
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(got.files.len(), 2);
        assert_eq!(got.files[0].1, Some(120));
        assert!(got.files[0].0.ends_with("a b.log"));
        assert_eq!(
            got.find
                .as_ref()
                .map(|q| (q.pattern.as_str(), q.regex, q.case_sensitive)),
            Some(("time\tout", true, true))
        );
        assert!(got.follow && got.hex);
        // A wrong token is refused.
        let text = std::fs::read_to_string(&lock).unwrap();
        let port = text.split_whitespace().next().unwrap();
        std::fs::write(&lock, format!("{port} wrong {}", std::process::id())).unwrap();
        assert!(!try_send(&lock, &start));
        std::fs::write(&lock, text).unwrap();
        drop(server);
        assert!(!lock.exists());
        assert!(!try_send(&lock, &start));
    }

    #[test]
    fn the_activation_token_goes_with_the_files() {
        let sent = |activation: Option<&str>| {
            let start = StartOptions {
                files: vec![(PathBuf::from("/logs/a.log"), None)],
                activation: activation.map(Into::into),
                ..Default::default()
            };
            let lines: Vec<String> = encode(&start, "t", true).lines().map(Into::into).collect();
            let got = decode(&lines, "t").unwrap();
            assert_eq!(got.files.len(), 1);
            got.activation
        };
        assert_eq!(sent(Some("kwin-42")).as_deref(), Some("kwin-42"));
        assert_eq!(sent(None), None);
        assert_eq!(sent(Some("")), None);
        assert_eq!(sent(Some("x\nfile\t/etc/passwd\t")), None);
    }

    /// A fake running BigText on its own lock file: `answer` gets each request's lines and
    /// says what to send back (`None`: close without a word); the requests are kept.
    fn fake_server(
        dir: &Path,
        answer: impl Fn(&[String]) -> Option<&'static str> + Send + 'static,
    ) -> (PathBuf, Arc<std::sync::Mutex<Vec<Vec<String>>>>) {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let lock = dir.join("instance.lock");
        let port = listener.local_addr().unwrap().port();
        std::fs::write(&lock, format!("{port} tok 1\n")).unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = seen.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut s) = conn else { continue };
                let lines: Vec<String> = BufReader::new(&s)
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|l| l != ".")
                    .collect();
                let reply = answer(&lines);
                kept.lock().unwrap().push(lines);
                if let Some(r) = reply {
                    let _ = s.write_all(r.as_bytes());
                    std::thread::sleep(Duration::from_millis(2500));
                }
            }
        });
        (lock, seen)
    }

    fn with_token() -> StartOptions {
        StartOptions {
            files: vec![(PathBuf::from("/logs/a.log"), None)],
            activation: Some("kwin-7".into()),
            ..Default::default()
        }
    }

    #[test]
    fn an_older_window_that_refuses_the_token_gets_the_files_without_it() {
        let dir = tempfile::tempdir().unwrap();
        // An older BigText does not know the activate line: it closes without a word.
        let (lock, seen) = fake_server(dir.path(), |lines| {
            (!lines.iter().any(|l| l.starts_with("activate"))).then_some("ok\n")
        });
        assert!(try_send(&lock, &with_token()));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].iter().any(|l| l == "activate\tkwin-7"));
        assert!(!seen[1].iter().any(|l| l.starts_with("activate")));
        assert!(seen[1].iter().any(|l| l.starts_with("file\t")));
    }

    #[test]
    fn a_window_that_answers_or_stays_silent_gets_one_request() {
        let dir = tempfile::tempdir().unwrap();
        // Something else than "ok": maybe opened, so not sent again.
        let (lock, seen) = fake_server(dir.path(), |_| Some("busy\n"));
        assert!(!try_send(&lock, &with_token()));
        assert_eq!(seen.lock().unwrap().len(), 1);
        // No answer within the wait: maybe opened too.
        let (lock, seen) = fake_server(dir.path(), |_| Some(""));
        assert!(!try_send(&lock, &with_token()));
        assert_eq!(seen.lock().unwrap().len(), 1);
        // Closed without a word, but there was no token to leave out.
        let (lock, seen) = fake_server(dir.path(), |_| None);
        let plain = StartOptions {
            activation: None,
            ..with_token()
        };
        assert!(!try_send(&lock, &plain));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_handed_over_file_asks_the_window_to_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("instance.lock");
        let (tx, rx) = std::sync::mpsc::channel();
        let woken = Arc::new(AtomicBool::new(false));
        let to_front = Arc::new(AtomicBool::new(false));
        let w = woken.clone();
        let _server = serve_app(
            lock.clone(),
            tx,
            Arc::new(move || w.store(true, Ordering::Release)),
            to_front.clone(),
            Raiser::default(),
        )
        .unwrap();
        let start = StartOptions {
            files: vec![(PathBuf::from("/logs/a.log"), None)],
            find: None,
            follow: false,
            hex: false,
            stdin: None,
            activation: None,
        };
        assert!(try_send(&lock, &start));
        let msg = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(msg, crate::app::Msg::OpenRequest(_)));
        // Set before the reply, which comes after `deliver`.
        assert!(to_front.load(Ordering::Acquire));
        assert!(woken.load(Ordering::Acquire));
    }

    #[test]
    fn a_closing_server_removes_lock_and_refuses_late_launches() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("instance.lock");
        let stale_copy = dir.path().join("stale.lock");
        let server = serve(lock.clone(), |_| {}).unwrap();
        std::fs::copy(&lock, &stale_copy).unwrap();
        drop(server);
        assert!(!lock.exists());
        let start = StartOptions {
            files: vec![(PathBuf::from("/logs/a.log"), None)],
            ..Default::default()
        };
        assert!(!try_send(&stale_copy, &start));
    }
}
