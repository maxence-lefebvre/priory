//! The pictures and videos an ask shows: read beneath `.priory/` when it is asked, served from the
//! bytes stored then, and refused with the reason in place (docs/daemon/asks.md#pictures-in-an-ask).

use super::*;
use serde_json::Value;
use std::os::unix::fs::symlink;

pub(super) const SERVE: &str = "[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n";

/// A PNG of `width` by `height`: its signature and header chunk, which is all Priory reads.
pub(super) fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

/// An MP4 whose movie header says `seconds` at a time scale of 600.
pub(super) fn mp4(seconds: u32) -> Vec<u8> {
    let boxed = |kind: &[u8], body: &[u8]| {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(body);
        out
    };
    let mut mvhd = vec![0; 12];
    mvhd.extend(600u32.to_be_bytes());
    mvhd.extend((seconds * 600).to_be_bytes());
    let mut bytes = boxed(b"ftyp", b"isom\0\0\0\0");
    bytes.extend(boxed(b"moov", &boxed(b"mvhd", &mvhd)));
    bytes
}

const GIF: &[u8] = b"GIF89a\x20\x03\x58\x02\0\0\0;";

/// A folder of `setup` whose `.priory/` holds a before PNG, an after GIF and a video.
pub(super) fn work(setup: &Setup) -> PathBuf {
    let folder = setup.dir.join("work");
    fs::create_dir_all(folder.join(".priory")).unwrap();
    fs::write(folder.join(".priory/before.png"), png(640, 400)).unwrap();
    fs::write(folder.join(".priory/after.gif"), GIF).unwrap();
    fs::write(folder.join(".priory/walk.mp4"), mp4(126)).unwrap();
    folder
}

/// `priory ask NAME` from `folder` with `text` as the ask's text.
pub(super) fn ask_in(setup: &Setup, folder: &Path, name: &str, text: &str) -> Exit {
    let fields = json!({ "title": "Ship the page?", "text": text, "options": ["ship", "wait"] });
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["ask", name, &fields.to_string()])
        .current_dir(folder)
        .output()
        .unwrap()
}

/// Ask `id` as `priory asks --json` lists it.
fn listed(setup: &Setup, id: impl Into<Value>) -> Value {
    let id = id.into();
    let output = setup.priory(&["asks", "--json"]);
    let asks: Value = serde_json::from_slice(&output.stdout).unwrap();
    asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no ask {id} in {asks}"))
}

/// A `GET` of `path`, with the token or without it: its status, head and body.
pub(super) fn get(address: &str, path: &str, token: bool) -> (u16, String, Vec<u8>) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let auth = match token {
        true => format!("Authorization: Bearer {SERVE_TOKEN}\r\n"),
        false => String::new(),
    };
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\n{auth}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();
    let head = String::from_utf8(response[..split].to_vec()).unwrap();
    (
        head[9..12].parse().unwrap(),
        head,
        response[split + 4..].to_vec(),
    )
}

pub(super) const SHOWN: &str = "![Before: 12 results](.priory/before.png) ![After: 24 results](.priory/after.gif)\n\n\
    ![Paging forward](.priory/walk.mp4)\n\n![On the web](https://example.com/x.png)";

#[test]
fn an_ask_shows_each_picture_beneath_priory_and_the_server_serves_the_bytes_stored_when_asked() {
    let mut setup = Setup::new("pictures-served");
    setup.start();
    listening(&setup);
    let folder = work(&setup);

    let asked = ask_in(&setup, &folder, "page.ship", SHOWN);

    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(String::from_utf8_lossy(&asked.stderr), "");
    let pictures = listed(&setup, "page.ship")["pictures"].clone();
    let shown: Vec<_> = pictures
        .as_array()
        .unwrap()
        .iter()
        .map(|picture| {
            json!([
                picture["path"],
                picture["alt"],
                picture["kind"],
                picture["media"],
                picture["width"],
                picture["height"],
                picture["duration_ms"],
                picture["reason"]
            ])
        })
        .collect();
    assert_eq!(
        shown,
        [
            json!([
                ".priory/before.png",
                "Before: 12 results",
                "image",
                "image/png",
                640,
                400,
                null,
                null
            ]),
            json!([
                ".priory/after.gif",
                "After: 24 results",
                "image",
                "image/gif",
                800,
                600,
                null,
                null
            ]),
            json!([
                ".priory/walk.mp4",
                "Paging forward",
                "video",
                "video/mp4",
                null,
                null,
                126_000,
                null
            ]),
        ],
        "the https picture stays a link: {pictures}"
    );
    let url = pictures[0]["url"].as_str().unwrap().to_owned();
    let (mut server, address) = serving(&setup, SERVE, &[("TEST_TOKEN", SERVE_TOKEN)]);
    fs::write(folder.join(".priory/before.png"), png(1, 1)).unwrap();

    let (status, head, bytes) = get(&address, &url, true);
    let (unauthorized, _, _) = get(&address, &url, false);
    let (missing, _, _) = get(&address, &url.replace("/pictures/0", "/pictures/9"), true);
    let (bare, _, _) = get(&address, url.split('?').next().unwrap(), true);
    let stale = setup.priory(&["answer", "--expected", "1", "--", "page.ship", "ship"]);
    let again = listed(&setup, "page.ship")["pictures"][0]["url"]
        .as_str()
        .unwrap()
        .to_owned();
    let (earlier, _, _) = get(&address, &url, true);
    let (now, _, fresh) = get(&address, &again, true);
    server.kill().unwrap();
    server.wait().unwrap();

    assert_eq!(status, 200);
    assert_eq!(bytes, png(640, 400), "the bytes stored when it was asked");
    for header in [
        "Content-Type: image/png",
        "Content-Disposition: inline",
        "X-Content-Type-Options: nosniff",
        "Content-Security-Policy: sandbox",
    ] {
        assert!(head.contains(header), "{head}");
    }
    assert_eq!((unauthorized, missing), (401, 404));
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory answer: the plan of ask page.ship changed since revision 1: read revision 2 and answer again\n",
        "a picture that changed is a changed plan"
    );
    assert_eq!(listed(&setup, "page.ship")["pictures"][0]["width"], 1);
    assert_ne!(again, url, "revision 2's picture has an address of its own");
    assert_eq!(
        (bare, earlier, now),
        (404, 404, 200),
        "an address without its hash, or with revision 1's, is not found"
    );
    assert_eq!(fresh, png(1, 1));
}

#[test]
fn an_outside_ask_naming_a_picture_its_file_keeps_from_showing_stores_nothing_and_exits_1() {
    let setup = Setup::new("pictures-refused");
    let folder = work(&setup);
    let shots = folder.join(".priory");
    symlink(shots.join("before.png"), shots.join("link.png")).unwrap();
    let made = harness::command("mkfifo")
        .arg(shots.join("pipe.png"))
        .status()
        .unwrap();
    assert!(made.success());
    let mut big = png(640, 400);
    big.resize(11 * 1024 * 1024, 0);
    fs::write(shots.join("big.png"), big).unwrap();
    fs::write(shots.join("env.png"), "API_KEY=1\n").unwrap();
    fs::write(
        shots.join("draw.png"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    )
    .unwrap();
    fs::create_dir_all(folder.join("docs")).unwrap();
    fs::write(folder.join("docs/shot.png"), png(4, 4)).unwrap();
    let outside = "put the file itself in .priory/, not a symlink or a file outside .priory/";
    let refused = [
        (".priory/link.png", outside),
        (".priory/pipe.png", outside),
        (".priory/../docs/shot.png", outside),
        ("docs/shot.png", outside),
        (
            ".priory/big.png",
            "the file is 11.5 MB, over the limit of 10 MB",
        ),
        (
            ".priory/env.png",
            "it is not a PNG, JPEG, WebP, GIF, MP4 or WebM file",
        ),
        (
            ".priory/draw.png",
            "an SVG or HTML file is refused: it can carry script",
        ),
        (".priory/gone.png", "there is no file .priory/gone.png"),
        (
            "<.priory/a b.png>",
            "Priory reads only a path of letters, digits, dots, dashes, underscores and slashes",
        ),
    ];
    let text: String = refused
        .iter()
        .enumerate()
        .map(|(at, (path, _))| format!("![Shot {at}]({path})\n"))
        .collect();

    let asked = ask_in(&setup, &folder, "page.refused", &text);

    assert_eq!(asked.status.code(), Some(1), "{asked:?}");
    let said = String::from_utf8_lossy(&asked.stderr);
    assert!(
        said.starts_with("priory ask: ask not stored, since a picture it names will not show: "),
        "{said}"
    );
    for (path, why) in refused {
        let path = path.trim_matches(['<', '>']);
        assert!(
            said.contains(&format!("{path} shows no picture: {why}")),
            "{path}: {said}"
        );
    }
    let listed = setup.priory(&["asks", "--json"]);
    let asks = String::from_utf8_lossy(&listed.stdout);
    assert!(
        listed.status.success() && !asks.contains("page.refused"),
        "{asks}"
    );
}

#[test]
fn a_step_plans_picture_shows_on_its_approval_ask_and_a_changed_one_asks_again() {
    let mut setup = Setup::with_workflow("pictures-step", STEPS);
    fs::write(
        setup.dir.join("fake/probe"),
        "mkdir -p .priory && printf '\\211PNG\\r\\n\\032\\n\\0\\0\\0\\rIHDR\\0\\0\\0\\2\\0\\0\\0\\3' > .priory/shot.png\n",
    )
    .unwrap();
    let mut unsure = result("unsure");
    unsure["arguments"]["summary"] =
        json!("Page the results\n\n![The grid at 24 results](.priory/shot.png)");
    setup.calls(&[unsure]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| !rows.is_empty());
    let pictures = listed(&setup, 1)["pictures"].clone();
    assert_eq!(
        (
            &pictures[0]["alt"],
            &pictures[0]["width"],
            &pictures[0]["height"]
        ),
        (&json!("The grid at 24 results"), &json!(2), &json!(3)),
        "{pictures}"
    );
    let task = setup.priory(&["task", "1", "--json"]);
    let task: Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(task["plan_file"]["pictures"], pictures, "{task}");
    fs::write(
        setup
            .dir
            .join("home/worktrees/owner/repo/1/.priory/shot.png"),
        png(5, 5),
    )
    .unwrap();

    let stale = setup.priory(&["answer", "--revision", "1", "1", "approved"]);

    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("changed since revision 1"),
        "{stale:?}"
    );
    assert_eq!(listed(&setup, 1)["pictures"][0]["width"], 5);
}

/// Runner `a`'s ask as runner `b` lists it, once its post reached `b`.
fn mirrored(b: &Setup) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let output = b.priory(&["asks", "--json"]);
        let asks: Value = serde_json::from_slice(&output.stdout).unwrap();
        let found = asks["asks"].as_array().and_then(|asks| {
            asks.iter()
                .find(|ask| ask["runner"] == "a" && ask["title"] == "Ship the page?")
                .cloned()
        });
        if let Some(ask) = found {
            return ask;
        }
        assert!(Instant::now() < deadline, "b lists no ask of a: {asks}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn another_runner_fetches_a_picture_only_when_its_page_reads_it_and_says_when_the_owner_is_away() {
    let mut a = runner("pictures-travel", "a", None);
    let mut b = runner("pictures-travel", "b", Some(&a));
    a.start();
    b.start();
    listening(&a);
    let folder = work(&a);
    assert!(ask_in(&a, &folder, "page.ship", SHOWN).status.success());

    let ask = mirrored(&b);
    let pictures = ask["pictures"].as_array().unwrap().clone();
    let url = pictures[0]["url"].as_str().unwrap().to_owned();
    assert!(
        url.starts_with(&format!(
            "/api/asks/{}/pictures/0?v=",
            ask["id"].as_str().unwrap()
        )),
        "{url}"
    );
    assert_eq!(pictures[2]["kind"], "video");
    assert!(
        on_log(&a, "priory.ask.picture.wanted").is_empty(),
        "nothing is wanted before a page reads it"
    );
    let settings = fs::read_to_string(b.dir.join("factory/factory.toml")).unwrap();
    let (mut server, address) = serving(&b, SERVE, &[("TEST_TOKEN", SERVE_TOKEN)]);
    let (first, _, _) = get(&address, &url, true);
    let deadline = Instant::now() + Duration::from_secs(60);
    let (status, head, bytes) = loop {
        let (status, head, bytes) = get(&address, &url, true);
        if status != 202 || Instant::now() > deadline {
            break (status, head, bytes);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    server.kill().unwrap();
    server.wait().unwrap();

    assert_eq!(first, 202);
    assert_eq!((status, bytes), (200, png(640, 400)), "{head}");
    assert!(head.contains("Content-Type: image/png"), "{head}");
    assert_eq!(
        on_log(&a, "priory.ask.picture.sent").len(),
        1,
        "one part, sent once"
    );

    fs::write(b.dir.join("factory/factory.toml"), settings).unwrap();
    a.crash();
    let later = (jiff::Timestamp::now() + jiff::SignedDuration::from_mins(10)).to_string();
    let env = [("TEST_TOKEN", SERVE_TOKEN), ("PRIORY_NOW", later.as_str())];
    let (mut server, address) = serving(&b, SERVE, &env);
    let walk = pictures[2]["url"].as_str().unwrap();
    let (away, _, said) = get(&address, walk, true);
    server.kill().unwrap();
    server.wait().unwrap();
    b.crash();

    assert_eq!(away, 503);
    let said: Value = serde_json::from_slice(&said).unwrap();
    assert_eq!(said["runner"], "a", "{said}");
    let seen = said["last_seen"].as_str().unwrap();
    assert_eq!(
        said["error"],
        format!("the picture is on a, last seen {seen}: it cannot be read now")
    );
}

#[test]
fn an_older_runners_ask_post_lists_no_picture() {
    let mut b = runner("pictures-older", "b", None);
    b.start();
    let listed = json!({ "id": 9, "state": "open", "revision": 1, "title": "Ship the page?",
                         "text": "![Before](.priory/before.png)" });
    b.publish(
        &Message::new(
            "priory.ask.posted",
            json!({ "runner": "a", "ask": 9, "version": 1, "kind": "outside", "listed": listed }),
        )
        .subject("a:9"),
    );

    let ask = mirrored(&b);
    b.crash();

    assert_eq!(ask.get("pictures"), None, "{ask}");
}

/// `priory ask NAME` from `folder` with `text` as the ask's text and `.priory/plan.md` attached.
const PLAN: &str = ".priory/plan.md";

fn ask_with_plan(setup: &Setup, folder: &Path, name: &str, text: &str, plan: &str) -> Exit {
    let fields = json!({ "title": "Ship the page?", "text": text, "options": ["ship", "wait"] });
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["ask", name, &fields.to_string(), "--plan", plan])
        .current_dir(folder)
        .output()
        .unwrap()
}

#[test]
fn a_picture_an_attached_plan_names_beside_itself_shows_and_its_answer_is_checked_against_it() {
    let mut setup = Setup::new("pictures-sibling");
    setup.start();
    listening(&setup);
    let folder = work(&setup);
    let plan = "# Plan\n\n![Shot](shot.png)\n";
    fs::write(folder.join(".priory/plan.md"), plan).unwrap();
    fs::write(folder.join(".priory/shot.png"), png(3, 2)).unwrap();

    let asked = ask_with_plan(&setup, &folder, "page.sibling", "See the plan.", PLAN);

    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(String::from_utf8_lossy(&asked.stderr), "");
    let picture = listed(&setup, "page.sibling")["pictures"][0].clone();
    assert_eq!(
        (&picture["path"], &picture["width"], &picture["reason"]),
        (&json!("shot.png"), &json!(3), &Value::Null),
        "the path stays as the plan names it: {picture}"
    );
    let url = picture["url"].as_str().unwrap().to_owned();
    let (mut server, address) = serving(&setup, SERVE, &[("TEST_TOKEN", SERVE_TOKEN)]);
    let (status, _, bytes) = get(&address, &url, true);
    server.kill().unwrap();
    server.wait().unwrap();
    assert_eq!((status, bytes), (200, png(3, 2)));
    fs::write(folder.join(".priory/shot.png"), png(5, 5)).unwrap();

    let stale = setup.priory(&["answer", "--expected", "1", "--", "page.sibling", "ship"]);
    let answered = setup.priory(&["answer", "--expected", "2", "--", "page.sibling", "ship"]);

    assert!(
        String::from_utf8_lossy(&stale.stderr).contains("changed since revision 1"),
        "a changed sibling asks again: {stale:?}"
    );
    assert!(answered.status.success(), "{answered:?}");
}

#[test]
fn a_bare_picture_name_reads_priory_first_and_never_escapes_it() {
    let setup = Setup::new("pictures-bare");
    let folder = work(&setup);
    fs::write(folder.join(".priory/plan.md"), "# Plan\n").unwrap();
    fs::write(folder.join("outside.png"), png(4, 4)).unwrap();
    fs::write(folder.join("both.png"), png(6, 6)).unwrap();
    fs::write(folder.join(".priory/both.png"), png(7, 7)).unwrap();
    fs::create_dir_all(folder.join(".priory/shots")).unwrap();
    fs::write(folder.join(".priory/shots/nested.png"), png(8, 8)).unwrap();
    let outside = "put the file itself in .priory/, not a symlink or a file outside .priory/";
    let shown_text = "![Both](both.png)\n![Ours](.priory/both.png)\n![Nested](shots/nested.png)";
    let text = format!("![Gone](gone.png)\n![Out](../outside.png)\n{shown_text}");

    let refused = ask_with_plan(&setup, &folder, "page.bare", &text, PLAN);
    let asked = ask_with_plan(&setup, &folder, "page.bare", shown_text, PLAN);

    let said = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    for line in [
        "gone.png shows no picture: there is no file gone.png in .priory/;".to_owned(),
        format!("../outside.png shows no picture: {outside}."),
    ] {
        assert!(said.contains(&line), "{line}: {said}");
    }
    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(
        shown(&setup, "page.bare"),
        [
            json!(["both.png", 7, null]),
            json!([".priory/both.png", 7, null]),
            json!(["shots/nested.png", 8, null]),
        ],
        "the file in .priory/ wins over one at the root"
    );
}

/// Each picture ask `name` lists, as its path, its width and why it shows none.
fn shown(setup: &Setup, name: &str) -> Vec<Value> {
    listed(setup, name)["pictures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|picture| json!([picture["path"], picture["width"], picture["reason"]]))
        .collect()
}

#[test]
fn a_plans_picture_beside_it_shows_over_a_copy_or_a_symlink_at_the_root() {
    let setup = Setup::new("pictures-root");
    let folder = work(&setup);
    fs::write(folder.join(".priory/plan.md"), "![A](a.png)\n![B](b.png)\n").unwrap();
    fs::write(folder.join(".priory/a.png"), png(2, 2)).unwrap();
    fs::write(folder.join("a.png"), png(9, 9)).unwrap();
    fs::write(folder.join(".priory/b.png"), png(3, 3)).unwrap();
    symlink(folder.join(".priory/b.png"), folder.join("b.png")).unwrap();

    let asked = ask_with_plan(&setup, &folder, "page.root", "See the plan.", PLAN);

    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(String::from_utf8_lossy(&asked.stderr), "");
    assert_eq!(
        shown(&setup, "page.root"),
        [json!(["a.png", 2, null]), json!(["b.png", 3, null])]
    );
}

#[test]
fn a_plan_in_a_subfolder_reads_its_pictures_beside_itself_and_says_where_a_missing_one_goes() {
    let setup = Setup::new("pictures-subfolder");
    let folder = work(&setup);
    fs::create_dir_all(folder.join(".priory/shots")).unwrap();
    fs::write(
        folder.join(".priory/shots/plan.md"),
        "![Shot](shot.png)\n![Gone](gone.png)\n![Linked](linked.png)\n",
    )
    .unwrap();
    fs::write(folder.join(".priory/shots/shot.png"), png(5, 4)).unwrap();
    fs::write(folder.join(".priory/shot.png"), png(1, 1)).unwrap();
    symlink(
        folder.join(".priory/shots/shot.png"),
        folder.join("linked.png"),
    )
    .unwrap();
    let outside = "put the file itself in .priory/shots/, not a symlink or a file outside .priory/";

    let ask = || {
        ask_with_plan(
            &setup,
            &folder,
            "page.shots",
            "See the plan.",
            ".priory/shots/plan.md",
        )
    };

    let refused = ask();
    fs::write(folder.join(".priory/shots/plan.md"), "![Shot](shot.png)\n").unwrap();
    let asked = ask();

    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        format!(
            "priory ask: ask not stored, since a picture it names will not show: \
             gone.png shows no picture: there is no file gone.png in .priory/shots/; \
             linked.png shows no picture: {outside}. Put each file in place, or take the picture \
             out of the text, then ask again. An image inside a fenced code block names no file\n"
        )
    );
    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(shown(&setup, "page.shots"), [json!(["shot.png", 5, null])]);
}
