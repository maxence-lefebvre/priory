use super::*;

fn screen_row(screen: &serde_json::Value, index: usize) -> &str {
    screen["lines"][index].as_str().unwrap_or("")
}

#[test]
fn a_runs_screen_returns_its_rows_blank_ones_kept_its_size_and_a_hash_that_follows_the_text() {
    let setup = Setup::running("screen");
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);
    setup.tmux_out(&["resize-window", "-t", "=priory-1", "-x", "120", "-y", "30"]);
    setup.shows("=priory-1:", "\x1b[?25lfirst row\r\n\r\nthird row   ");

    let screen = screen_once(&address, |screen| screen_row(screen, 2) == "third row");

    assert_eq!(screen["run"], 1);
    assert_eq!(screen["task"], 1);
    assert_eq!(
        (screen["width"].clone(), screen["height"].clone()),
        (json!(120), json!(30))
    );
    assert_eq!(screen["lines"].as_array().unwrap().len(), 30);
    assert_eq!(
        (screen_row(&screen, 0), screen_row(&screen, 1)),
        ("first row", "")
    );
    assert_eq!(screen["cursor"], json!(null));
    assert_eq!(screen["redacted"], 0);
    assert_eq!(
        screen.get("keyboard"),
        None,
        "only \"type\" offers the keyboard"
    );
    let hash = screen["hash"].as_str().unwrap().to_owned();
    let (status, same) = http(
        &address,
        "GET",
        &format!("/api/runs/1/screen?have={hash}"),
        "",
        "",
    );
    assert_eq!(
        (
            status,
            serde_json::from_str::<serde_json::Value>(&same).unwrap()
        ),
        (
            200,
            json!({ "hash": hash, "same": true, "scrollback": screen["scrollback"] })
        )
    );

    setup.shows("=priory-1:", "\x1b[?25hnew text");
    let changed = screen_once(&address, |screen| screen_row(screen, 0) == "new text");
    assert_ne!(changed["hash"], json!(hash));
    assert!(changed["cursor"]["x"].is_u64(), "{changed}");
    let cli = setup.priory(&["screen", "1", "--json"]);
    assert!(cli.status.success(), "{cli:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&cli.stdout).unwrap(),
        changed
    );
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_runs_screen_keeps_its_colour_codes_drops_links_and_hides_a_secret_a_code_splits() {
    let setup = Setup::running("screen-colours");
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);
    setup.shows(
        "=priory-1:",
        "\x1b[31mred\x1b[0m T=s3cret\x1b[1m-token\x1b[0m end\r\n\x1b]8;;http://x.example\x1b\\link\x1b]8;;\x1b\\ after",
    );

    let screen = screen_once(&address, |screen| screen_row(screen, 1).ends_with("after"));

    assert_eq!(
        screen_row(&screen, 0),
        "\x1b[31mred\x1b[39m T=[redacted]\x1b[1m\x1b[0m end"
    );
    assert_eq!(screen_row(&screen, 1), "link after");
    assert_eq!(screen["redacted"], 1);
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_runs_screen_takes_earlier_rows_up_to_its_cap_and_hashes_them_and_the_cli_takes_the_same() {
    let setup = Setup::running("screen-history");
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);
    // A pane takes the history limit it was made with, so a new one holds more than the cap.
    setup.tmux_out(&["set-option", "-g", "history-limit", "3000"]);
    let tagged = setup.tmux_out(&[
        "list-panes",
        "-s",
        "-t",
        "=priory-1:",
        "-F",
        "#{pane_id} #{@priory}",
    ]);
    let (old, tag) = tagged.trim().split_once(' ').unwrap();
    let new = setup.tmux_out(&[
        "split-window",
        "-P",
        "-F",
        "#{pane_id}",
        "-t",
        old,
        "seq 1 2600; sleep 600",
    ]);
    setup.tmux_out(&["set-option", "-p", "-t", new.trim(), "@priory", tag]);
    setup.tmux_out(&["kill-pane", "-t", old]);
    // The count and the rows are two tmux reads, so the count can lag rows that hold 2600.
    let screen = screen_once(&address, |screen| {
        screen.to_string().contains("\"2600\"")
            && screen["scrollback"]
                .as_u64()
                .is_some_and(|rows| rows > 2000)
    });
    let height = screen["height"].as_u64().unwrap() as usize;
    assert_eq!(screen["earlier"], 0);
    assert!(
        screen["scrollback"].as_u64().unwrap() > 2000,
        "{}",
        screen["scrollback"]
    );

    let (status, body) = http(&address, "GET", "/api/runs/1/screen?history=5", "", "");
    let five: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!((status, five["earlier"].clone()), (200, json!(5)));
    assert_eq!(
        five["lines"].as_array().unwrap()[5..],
        screen["lines"].as_array().unwrap()[..]
    );
    let first: u32 = screen_row(&screen, 0).parse().unwrap();
    assert_eq!(screen_row(&five, 0), (first - 5).to_string());
    assert_ne!(five["hash"], screen["hash"]);
    let (_, same) = http(
        &address,
        "GET",
        &format!(
            "/api/runs/1/screen?history=5&have={}",
            five["hash"].as_str().unwrap()
        ),
        "",
        "",
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&same).unwrap()["same"],
        true
    );

    let (_, body) = http(&address, "GET", "/api/runs/1/screen?history=99999", "", "");
    let capped: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(capped["earlier"], 2000);
    assert_eq!(capped["lines"].as_array().unwrap().len(), 2000 + height);
    let (status, _) = http(&address, "GET", "/api/runs/1/screen?history=many", "", "");
    assert_eq!(status, 400);
    let cli = |rows: &str| {
        let cli = setup.priory(&["screen", "1", "--history", rows, "--json"]);
        assert!(cli.status.success(), "{cli:?}");
        serde_json::from_slice::<serde_json::Value>(&cli.stdout).unwrap()
    };
    assert_eq!(cli("5")["hash"], five["hash"]);
    assert_eq!(cli("99999")["hash"], capped["hash"]);
    assert!(
        !setup
            .priory(&["screen", "1", "--history", "many"])
            .status
            .success()
    );
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_runs_screen_reads_its_tagged_pane_not_the_active_one_and_refuses_a_run_it_cannot_show() {
    let setup = Setup::running("screen-panes");
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);
    setup.shows("=priory-1:", "the agent's pane");
    setup.tmux_out(&[
        "split-window",
        "-t",
        "=priory-1:",
        "printf 'another program'; sleep 600",
    ]);

    let screen = screen_once(&address, |screen| {
        screen_row(screen, 0) == "the agent's pane"
    });
    assert!(
        !screen["lines"].to_string().contains("another program"),
        "{screen}"
    );

    let sentence = "tmux session priory-1 on this tmux server runs no live pane of run 1's agent; \
                    run attach with the daemon's TMUX and TMUX_TMPDIR";
    let tagged = setup.tmux_out(&[
        "list-panes",
        "-s",
        "-t",
        "=priory-1:",
        "-F",
        "#{pane_id} #{@priory}",
    ]);
    let agent = tagged
        .lines()
        .find(|line| line.split(' ').nth(1).is_some_and(|tag| !tag.is_empty()))
        .unwrap();
    let pane = agent.split(' ').next().unwrap();
    setup.tmux_out(&["set-option", "-p", "-t", pane, "@priory", "another-session"]);
    // The run is still live, so the page keeps asking until the daemon ends it.
    let (status, body) = http(&address, "GET", "/api/runs/1/screen", "", "");
    assert_eq!(
        (status, body),
        (503, json!({ "error": sentence }).to_string())
    );
    let (status, body) = http(&address, "GET", "/api/runs/9/screen", "", "");
    assert_eq!(
        (status, body),
        (404, json!({ "error": "no run 9" }).to_string())
    );
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "UPDATE runs SET ended = '2026-11-21T10:00:00Z', ended_as = 'cancelled' WHERE id = 1",
            [],
        )
        .unwrap();
    let (status, body) = http(&address, "GET", "/api/runs/1/screen", "", "");
    assert_eq!(
        (status, body),
        (
            404,
            json!({ "error": "run 1 ended as cancelled" }).to_string()
        )
    );
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_runs_screen_and_priory_screen_dir_hide_the_factorys_secrets_and_the_hash_ignores_them() {
    let setup = Setup::running("screen-secrets");
    let serve = format!(
        "{WATCH}redact_env = [\"TEST_ONE\", \"TEST_TWO\"]\n\n[webhooks.github]\nsecret_env = \"TEST_HOOK\"\n\n\
         [telemetry]\notlp = \"http://127.0.0.1:4318\"\nheaders_env = \"TEST_HEADERS\"\n"
    );
    let env = [
        ("TEST_TOKEN", SERVE_TOKEN),
        ("TEST_HOOK", "hook-secret-value"),
        (
            "TEST_HEADERS",
            "x-api-key=header-secret-9,x-short=tiny,authorization=Bearer%20opaque-secret-12",
        ),
        ("TEST_ONE", "overlap-secret-one"),
        ("TEST_TWO", "secret-one-and-more"),
    ];
    let (mut server, address) = serving(&setup, &serve, &env);
    let screen = |github: &str| {
        format!(
            "token {SERVE_TOKEN} hook hook-secret-value\r\nheader header-secret-9 tiny Bearer opaque-secret-12\r\n\
             gh {github} and overlap-secret-one-and-more\r\n\x1b[50;1H-----BEGIN RSA PRIVATE KEY-----"
        )
    };
    setup.shows(
        "=priory-1:",
        &screen("ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
    );

    let shown = screen_once(&address, |screen| {
        screen_row(screen, 49).contains("redacted")
    });

    assert_eq!(
        (
            screen_row(&shown, 0),
            screen_row(&shown, 1),
            screen_row(&shown, 2),
            screen_row(&shown, 49)
        ),
        (
            "token [redacted] hook [redacted]",
            "header [redacted] tiny [redacted]",
            "gh [redacted] and [redacted]",
            "[redacted]"
        )
    );
    assert_eq!(shown["redacted"], 7);
    setup.shows(
        "=priory-1:",
        &screen("ghp_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
    );
    std::thread::sleep(Duration::from_millis(300));
    let again = screen_once(&address, |screen| screen_row(screen, 49) == "[redacted]");
    assert_eq!(again["hash"], shown["hash"]);
    let cli = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["screen", setup.dir.join("factory").to_str().unwrap(), "1"])
        .envs(env)
        .output()
        .unwrap();
    assert!(cli.status.success(), "{cli:?}");
    let rows: Vec<_> = std::str::from_utf8(&cli.stdout).unwrap().lines().collect();
    assert_eq!(
        (rows[0], rows[1], rows[2], rows[49]),
        (
            "token [redacted] hook [redacted]",
            "header [redacted] tiny [redacted]",
            "gh [redacted] and [redacted]",
            "[redacted]"
        )
    );
    server.kill().unwrap();
    server.wait().unwrap();
    let log = fs::read_to_string(setup.dir.join("serve.log")).unwrap();
    for (_, secret) in env {
        assert!(!log.contains(secret), "{log}");
    }
}

#[test]
fn a_screen_gives_up_on_a_hung_tmux_at_its_deadline_and_a_third_at_once_gets_503() {
    let setup = Setup::running("screen-hung");
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);
    let revision = http(&address, "GET", "/api/desk", "", "").1;
    let revision =
        serde_json::from_str::<serde_json::Value>(&revision).unwrap()["revision"].clone();
    for _ in 0..4 {
        let (address, path) = (address.clone(), format!("/api/events?since={revision}"));
        std::thread::spawn(move || http(&address, "GET", &path, "", ""));
    }
    fs::write(setup.dir.join("fake/tmux-hang-panes"), "").unwrap();
    let started = Instant::now();
    let hung: Vec<_> = (0..2)
        .map(|_| {
            let address = address.clone();
            std::thread::spawn(move || http(&address, "GET", "/api/runs/1/screen", "", ""))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(500));

    let (status, body) = http(&address, "GET", "/api/runs/1/screen", "", "");
    assert_eq!(status, 503, "{body}");
    assert_eq!(http(&address, "GET", "/api/desk", "", "").0, 200);
    // The run is live, so a read tmux did not answer in time is one to retry.
    for hung in hung {
        assert_eq!(hung.join().unwrap().0, 503);
    }
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    fs::remove_file(setup.dir.join("fake/tmux-hang-panes")).unwrap();
    for _ in 0..3 {
        let (status, body) = http(&address, "GET", "/api/runs/1/screen", "", "");
        assert_eq!(status, 200, "{body}");
    }
    server.kill().unwrap();
    server.wait().unwrap();
}

/// The whole response to `GET path` with `auth` and an `Origin` of the server itself.
fn same_origin_get(address: &str, path: &str, auth: &str) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\n{auth}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn a_screen_is_never_cached_needs_the_token_and_terminal_off_serves_none() {
    let setup = Setup::running("screen-rules");
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);
    let path = "/api/runs/1/screen";

    let shown = same_origin_get(
        &address,
        path,
        &format!("Authorization: Bearer {SERVE_TOKEN}\r\n"),
    );
    let (head, _) = shown.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{shown}");
    assert!(head.contains("\r\nCache-Control: no-store\r\n"), "{head}");
    for auth in ["", "Authorization: Bearer wrong\r\n"] {
        let refused = same_origin_get(&address, path, auth);
        assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    }
    server.kill().unwrap();
    server.wait().unwrap();

    let factory = setup.dir.join("factory/factory.toml");
    let settings = fs::read_to_string(&factory).unwrap().replace(WATCH, "");
    fs::write(&factory, settings).unwrap();
    let (mut server, address) = serving(
        &setup,
        &format!("{WATCH}terminal = \"off\"\n"),
        &[("TEST_TOKEN", SERVE_TOKEN)],
    );
    let (status, body) = http(&address, "GET", path, "", "");
    assert_eq!(
        (status, body),
        (
            404,
            json!({ "error": "[serve] terminal = \"off\" serves no screen" }).to_string()
        )
    );
    server.kill().unwrap();
    server.wait().unwrap();
}
