//! A save that is killed part way leaves the old file or the new one, never a mix or a short
//! file: `bigtext-cli replace --in-place` (the window saves the same way) is killed at moments
//! spread over its whole run.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn replace(file: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_bigtext-cli"))
        .args(["replace", "old", "newer"])
        .arg(file)
        .arg("--in-place")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn a_killed_save_leaves_the_old_file_or_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    let old = "an old line of the file\n".repeat(1_000_000).into_bytes();
    let new = "an newer line of the file\n".repeat(1_000_000).into_bytes();
    // How long a whole one takes, the slowest of three.
    let mut whole = Duration::ZERO;
    for _ in 0..3 {
        std::fs::write(&path, &old).unwrap();
        let t = Instant::now();
        assert!(replace(&path).wait().unwrap().success());
        whole = whole.max(t.elapsed());
        assert!(std::fs::read(&path).unwrap() == new, "not replaced");
    }
    let (mut kept, mut replaced, mut cut) = (0, 0, 0);
    const N: u32 = 40;
    for i in 0..N {
        std::fs::write(&path, &old).unwrap();
        let mut child = replace(&path);
        std::thread::sleep(whole * i / (N - 5));
        let _ = child.kill();
        child.wait().unwrap();
        let now = std::fs::read(&path).unwrap();
        if now == old {
            kept += 1;
        } else {
            assert!(now == new, "run {i}: {} bytes, neither text", now.len());
            replaced += 1;
        }
        // What the killed one was writing.
        for e in std::fs::read_dir(dir.path()).unwrap().flatten() {
            if e.path() != path {
                cut += 1;
                std::fs::remove_file(e.path()).unwrap();
            }
        }
    }
    println!("{kept} kept, {replaced} replaced, {cut} killed while writing; whole {whole:?}");
    assert!(kept > 0 && replaced > 0);
}
