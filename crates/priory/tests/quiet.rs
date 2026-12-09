//! `priory quiet --for DURATION`: no notification goes out until it ends, and the desk says so.

#[allow(dead_code)]
mod harness;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

const NOW: &str = "2026-12-09T10:00:00Z";

fn dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("quiet")
        .join(name);
    priory_runtime::runtime::remove_sealed(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn priory(dir: &Path, now: &str, args: &[&str]) -> Output {
    harness::priory()
        .args(args)
        .env("PRIORY_DB", dir.join("priory.db"))
        .env("HERDR_BUS_DB", dir.join("bus.db"))
        .env("PRIORY_HOME", dir.join("home"))
        .env("PRIORY_NOW", now)
        .output()
        .unwrap()
}

fn text(output: &Output) -> (Option<i32>, String, String) {
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn quiet_refuses_a_missing_or_bad_duration_and_changes_nothing() {
    let dir = dir("refused");
    for args in [
        &["quiet"][..],
        &["quiet", "1h"],
        &["quiet", "--until", "1h"],
        &["quiet", "--for"],
        &["quiet", "--for", "1h", "extra"],
        &["quiet", "--off", "now"],
    ] {
        let (code, _, stderr) = text(&priory(&dir, NOW, args));
        assert_eq!(code, Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains("priory quiet --for DURATION"), "{stderr}");
        assert!(stderr.contains("priory quiet --off"), "{stderr}");
    }
    let (code, _, soon) = text(&priory(&dir, NOW, &["quiet", "--for", "soon"]));
    assert_eq!(code, Some(1), "{soon}");
    assert!(soon.starts_with("priory quiet: soon: "), "{soon}");
    let (code, _, long) = text(&priory(&dir, NOW, &["quiet", "--for", "8d"]));
    assert_eq!(code, Some(1), "{long}");
    assert!(long.contains("is more than 7 days away"), "{long}");

    let (_, desk, _) = text(&priory(&dir, NOW, &["desk"]));
    assert!(!desk.contains("quiet"), "{desk}");
}

#[test]
fn the_desk_says_notifications_are_quiet_until_the_end() {
    let dir = dir("holds");

    let (code, stdout, stderr) = text(&priory(&dir, NOW, &["quiet", "--for", "1h"]));
    let (_, during, _) = text(&priory(&dir, "2026-12-09T10:59:59Z", &["desk"]));
    let (_, after, _) = text(&priory(&dir, "2026-12-09T11:00:00Z", &["desk"]));

    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        stdout,
        "notifications are quiet until 2026-12-09T11:00:00Z: nothing is acknowledged, and each \
         unacknowledged alarm notifies again then\n"
    );
    assert!(
        during.starts_with("notifications are quiet until 2026-12-09T11:00:00Z\n"),
        "{during}"
    );
    assert!(!after.contains("quiet"), "{after}");
}

#[test]
fn quiet_off_ends_it_early_and_says_so_when_nothing_was_quiet() {
    let dir = dir("off");
    let at = "2026-12-09T10:30:00Z";

    let (code, _, stderr) = text(&priory(&dir, NOW, &["quiet", "--for", "1h"]));
    let (_, off, _) = text(&priory(&dir, at, &["quiet", "--off"]));
    let (_, desk, _) = text(&priory(&dir, at, &["desk"]));
    let (_, again, _) = text(&priory(&dir, at, &["quiet", "--off"]));

    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        off,
        "notifications are on again since 2026-12-09T10:30:00Z: each unacknowledged alarm notifies again\n"
    );
    assert!(!desk.contains("quiet"), "{desk}");
    assert_eq!(again, "notifications were not quiet\n");
}
