//! `priory accounts add`, which sets up another account's config folder, and the drift that
//! `priory accounts` reports in it.

use super::*;
use serde_json::Value;

const RUNNER: &str = "# This desktop.\nplatform = { os = \"linux\" }\n";

/// A setup whose main account's folder, `claude`, holds settings, a `CLAUDE.md`, skills and
/// transcripts, and whose runner file names no other account yet.
fn folders(name: &str) -> Setup {
    let setup = Setup::new(name);
    let main = setup.dir.join("claude");
    fs::create_dir_all(main.join("skills/a-skill")).unwrap();
    fs::create_dir_all(main.join("projects")).unwrap();
    fs::write(main.join("settings.json"), "{}\n").unwrap();
    fs::write(main.join("CLAUDE.md"), "# Mine\n").unwrap();
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    fs::write(setup.dir.join("factory/runners/runner.toml"), RUNNER).unwrap();
    setup
}

fn accounts(setup: &Setup, args: &[&str]) -> std::process::Output {
    let factory = setup.dir.join("factory");
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("HOME", setup.dir.join("home"))
        .arg("accounts")
        .args(args)
        .arg(&factory)
        .output()
        .unwrap()
}

/// Every path under `dir` with what it is: a link's target, a file's content, or a folder.
fn tree(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.file_type().is_symlink() {
            found.push((
                path.clone(),
                format!("-> {:?}", fs::read_link(&path).unwrap()),
            ));
        } else if meta.is_dir() {
            found.push((path.clone(), "folder".to_owned()));
            found.extend(tree(&path));
        } else {
            let bytes = fs::read(&path).unwrap();
            found.push((path.clone(), String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    found.sort();
    found
}

#[test]
fn accounts_add_links_a_new_folder_to_the_main_one_and_reports_a_link_that_turned_into_a_file() {
    let setup = folders("accounts-add");
    let (main, second) = (setup.dir.join("claude"), setup.dir.join("second"));
    let out = accounts(&setup, &["add", "second", second.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let printed = String::from_utf8(out.stdout).unwrap();
    assert!(
        printed.contains(&format!(
            "sign it in with: CLAUDE_CONFIG_DIR={} claude auth login",
            second.display()
        )),
        "{printed}"
    );
    let mode = fs::metadata(&second).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    for part in ["settings.json", "CLAUDE.md", "skills", "projects"] {
        assert_eq!(fs::read_link(second.join(part)).unwrap(), main.join(part));
    }
    for part in ["agents", "commands", "plugins"] {
        assert!(fs::symlink_metadata(second.join(part)).is_err(), "{part}");
    }
    // Only the first start's end, so a run there meets no theme question, and nothing of main's.
    let config = second.join(".claude.json");
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        "{\"hasCompletedOnboarding\": true}\n"
    );
    assert_eq!(
        fs::metadata(&config).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let runner = fs::read_to_string(setup.dir.join("factory/runners/runner.toml")).unwrap();
    assert!(runner.starts_with(RUNNER), "{runner}");
    let listed = accounts(&setup, &["--json"]);
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed["accounts"][1]["name"], "second");
    assert_eq!(listed["accounts"][1]["drift"], json!([]));
    assert_eq!(listed["accounts"][1]["onboarded"], true);
    fs::write(&config, "{}\n").unwrap();
    let printed = String::from_utf8(accounts(&setup, &[]).stdout).unwrap();
    let unfinished = format!(
        "second: {0} has not finished Claude Code's first start, whose theme question a run would wait on: run CLAUDE_CONFIG_DIR={0} claude once and pick a theme",
        second.display()
    );
    assert!(printed.contains(&unfinished), "{printed}");
    fs::write(&config, "{\"hasCompletedOnboarding\": true}\n").unwrap();
    fs::set_permissions(&second, fs::Permissions::from_mode(0o750)).unwrap();
    let printed = String::from_utf8(accounts(&setup, &[]).stdout).unwrap();
    let open = format!(
        "second: {0} is open to its group or others (mode 750): run chmod 700 {0}",
        second.display()
    );
    assert!(printed.contains(&open), "{printed}");
    fs::set_permissions(&second, fs::Permissions::from_mode(0o700)).unwrap();

    fs::remove_file(second.join("settings.json")).unwrap();
    fs::write(second.join("settings.json"), "{\"model\": \"mine\"}\n").unwrap();
    let out = accounts(&setup, &[]);
    assert!(out.status.success(), "{out:?}");
    let printed = String::from_utf8(out.stdout).unwrap();
    let drifted = format!(
        "second drifted: settings.json is a file, not a link to {}",
        main.join("settings.json").display()
    );
    assert!(printed.contains(&drifted), "{printed}");
    assert_eq!(
        fs::read_to_string(second.join("settings.json")).unwrap(),
        "{\"model\": \"mine\"}\n"
    );
}

#[test]
fn accounts_add_refuses_a_signed_in_folder_a_file_it_would_replace_and_a_taken_name_and_changes_nothing()
 {
    let setup = folders("accounts-add-refusals");
    let [signed, held, open] = ["signed", "held", "open"].map(|name| setup.dir.join(name));
    for (folder, mode) in [(&signed, 0o700), (&held, 0o700), (&open, 0o755)] {
        fs::create_dir_all(folder).unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }
    fs::write(signed.join(".credentials.json"), "not read").unwrap();
    fs::write(held.join("settings.json"), "{\"model\": \"mine\"}\n").unwrap();
    let second = setup.dir.join("second");
    assert!(
        accounts(&setup, &["add", "second", second.to_str().unwrap()])
            .status
            .success()
    );
    let before = tree(&setup.dir.join("factory"));
    let touched = [&signed, &held, &open, &second, &setup.dir.join("other")];
    let folders: Vec<_> = touched.iter().map(|folder| tree(folder)).collect();
    for (name, folder, refusal) in [
        ("third", &signed, "holds a .credentials.json"),
        ("third", &signed, "add its entry to the runner file by hand"),
        (
            "third",
            &open,
            "is open to its group or others (mode 755): run chmod 700",
        ),
        ("third", &held, "holds settings.json"),
        ("second", &setup.dir.join("other"), "names `second` twice"),
        ("main", &setup.dir.join("other"), "names `main`"),
    ] {
        let out = accounts(&setup, &["add", name, folder.to_str().unwrap()]);
        assert!(!out.status.success(), "{name} {folder:?}");
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(error.contains(refusal), "{error}");
        assert!(!error.contains("not read"), "{error}");
    }
    assert_eq!(tree(&setup.dir.join("factory")), before);
    let after: Vec<_> = touched.iter().map(|folder| tree(folder)).collect();
    assert_eq!(after, folders);
    assert!(fs::symlink_metadata(setup.dir.join("other")).is_err());
}

#[test]
fn accounts_add_that_cannot_write_the_runner_file_leaves_no_folder_behind() {
    let setup = folders("accounts-add-undo");
    let runners = setup.dir.join("factory/runners");
    fs::set_permissions(&runners, fs::Permissions::from_mode(0o555)).unwrap();
    // Root writes into a read-only folder anyway, so the failure cannot happen.
    let root = fs::write(runners.join("probe"), "").is_ok();
    let second = setup.dir.join("second");
    let out = accounts(&setup, &["add", "second", second.to_str().unwrap()]);
    fs::set_permissions(&runners, fs::Permissions::from_mode(0o755)).unwrap();
    if root {
        return;
    }
    assert!(!out.status.success(), "{out:?}");
    assert!(fs::symlink_metadata(&second).is_err());
    assert_eq!(
        fs::read_to_string(runners.join("runner.toml")).unwrap(),
        RUNNER
    );
}

#[test]
fn accounts_add_is_refused_inside_a_run() {
    let setup = folders("accounts-add-in-run");
    let second = setup.dir.join("second");
    let out = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("HOME", setup.dir.join("home"))
        .env("PRIORY_SESSION", "a-run")
        .args(["accounts", "add", "second", second.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(error.contains("only a person runs it"), "{error}");
    assert!(fs::symlink_metadata(&second).is_err());
}
