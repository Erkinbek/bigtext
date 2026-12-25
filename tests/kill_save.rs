//! A save that is killed part way leaves the old file or the new one, never a mix or a short
//! file: `bigtext-cli replace --in-place` (the window saves the same way) is killed at moments
//! spread over its whole run.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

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
    std::fs::write(&path, &old).unwrap();
    assert!(replace(&path).wait().unwrap().success());
    assert!(std::fs::read(&path).unwrap() == new, "not replaced");
    // Killed later and later, until it was done before the kill a few times: how long a save
    // takes differs a lot from one to the next on a busy disk.
    let (mut kept, mut replaced, mut cut) = (0, 0, 0);
    let (mut delay, mut step) = (Duration::ZERO, Duration::from_millis(2));
    for i in 0..300 {
        if replaced == 5 {
            break;
        }
        std::fs::write(&path, &old).unwrap();
        let mut child = replace(&path);
        std::thread::sleep(delay);
        delay += step;
        step = step * 21 / 20;
        let _ = child.kill();
        child.wait().unwrap();
        let now = std::fs::read(&path).unwrap_or_else(|e| panic!("run {i}: the file is gone: {e}"));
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
    println!("{kept} kept, {replaced} replaced, {cut} killed while writing; last after {delay:?}");
    assert!(kept > 0 && replaced > 0);
}
