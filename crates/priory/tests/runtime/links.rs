//! Links on results, reports and asks: checked when set, and shown on every machine from the posts
//! on the log (docs/reference/tools.md#links).

use super::*;

/// An agent step whose pass waits on a person, so the task stays active and keeps posting.
const LINKED: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve", failed = "stop" }

[[steps]]
id = "approve"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "done", rejected = "stop" }
"#;

const SECRET: &str = "whsec-links-test-1234";

fn result(links: serde_json::Value) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": "passed", "summary": "Done", "links": links } })
}

fn review() -> serde_json::Value {
    json!({ "title": "Review and screenshots", "url": "https://claude.ai/artifact/abc" })
}

fn bench() -> serde_json::Value {
    json!({ "title": "Bench run", "url": "https://gist.github.com/x/1", "kind": "page" })
}

/// Runner `a`, whose agent tries the results `calls` in turn, and view-only `laptop` on its log.
fn linked(test: &str, calls: &[serde_json::Value]) -> (Setup, Setup, String) {
    let mut a = runner(test, "a", None);
    fs::write(a.dir.join("factory/workflows/implement.toml"), LINKED).unwrap();
    let mut laptop = runner(test, "laptop", Some(&a));
    with_serve(&laptop);
    a.calls(calls);
    a.publish(&requested(1));
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0), ("PRIORY_GITHUB_WEBHOOK_SECRET", SECRET)],
    );
    a.until("asks", |rows| rows.len() == 1);
    let address = laptop.start_viewing(T0);
    (a, laptop, address)
}

/// The view's page of `a`'s task 1 once `done` holds for it.
fn page(address: &str, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, page) =
            runner_http(address, "GET", "/api/tasks/a:github%3Aowner%2Frepo%231", "");
        if status == 200 && done(&page) {
            return page;
        }
        assert!(Instant::now() < deadline, "{status} {page}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn a_results_links_on_runner_a_show_with_their_kinds_on_a_view_only_machine() {
    let refused = [
        json!({ "title": "x", "url": "javascript:alert(1)" }),
        json!({ "title": "x", "url": format!("https://example.com/?key={SECRET}") }),
    ];
    let mut calls: Vec<serde_json::Value> =
        refused.iter().map(|link| result(json!([link]))).collect();
    calls.push(result(json!(vec![bench(); 11])));
    calls.push(result(json!([review(), bench()])));
    // One turn calls them in turn: a refused result ends no turn of its own.
    let (a, _laptop, address) = linked("links-result", &[json!(calls)]);

    let replies: Vec<(String, bool)> = a.replies().iter().map(reply).collect();
    assert_eq!(
        replies[..3],
        [
            (
                "link 1: only https: URLs are allowed, not javascript:".to_owned(),
                true
            ),
            (
                "link 1: it holds the value of the secret variable PRIORY_GITHUB_WEBHOOK_SECRET"
                    .to_owned(),
                true
            ),
            ("a list holds at most 10 links, not 11".to_owned(), true),
        ],
        "{replies:?}"
    );
    let kinded = json!([
        { "title": "Review and screenshots", "url": "https://claude.ai/artifact/abc", "kind": "artifact" },
        { "title": "Bench run", "url": "https://gist.github.com/x/1", "kind": "page" },
    ]);
    let own = a.priory(&["task", "1", "--json"]);
    let own: serde_json::Value = serde_json::from_slice(&own.stdout).unwrap();
    assert_eq!(own["results"][0]["links"], kinded, "{own}");
    let viewed = page(&address, |page| {
        page["results"]
            .as_array()
            .is_some_and(|results| !results.is_empty())
    });
    assert_eq!(viewed["results"][0]["links"], kinded, "{viewed}");
}

#[test]
fn a_link_flag_on_a_report_and_an_ask_infers_its_kind_and_shows_on_a_view_only_machine() {
    let (a, _laptop, address) = linked("links-flag", &[result(json!(null))]);
    let report = json!({ "date": "2026-11-21", "since": "2026-11-20T18:00:00Z", "greeting": "Hi", "sections": [] });
    let file = a.dir.join("report.json");
    fs::write(&file, report.to_string()).unwrap();

    let put = a.priory(&[
        "report",
        "put",
        "1",
        file.to_str().unwrap(),
        "--link",
        "Review=https://claude.ai/artifact/abc",
    ]);
    let asked = a.priory(&[
        "ask",
        "cache.ship",
        r#"{"question": "Ship it?", "options": ["yes", "no"]}"#,
        "--link",
        "Chart=https://example.com/p95.png",
    ]);
    let refused = a.priory(&[
        "ask",
        "cache.http",
        r#"{"question": "Q?"}"#,
        "--link",
        "Old=http://example.com",
    ]);

    assert!(put.status.success(), "{put:?}");
    assert!(asked.status.success(), "{asked:?}");
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("link 1: only https: URLs are allowed, not http:"),
        "{refused:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let shown = loop {
        let (status, body) = runner_http(&address, "GET", "/api/reports/a:1", "");
        if status == 200 {
            break body["report"].clone();
        }
        assert!(Instant::now() < deadline, "{status} {body}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(
        shown["links"],
        json!([{ "title": "Review", "url": "https://claude.ai/artifact/abc", "kind": "artifact" }]),
        "{shown}"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let ask = loop {
        let (_, asks) = runner_http(&address, "GET", "/api/asks?all=1", "");
        let found = asks["asks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ask| ask["question"] == "Ship it?")
            .cloned();
        if let Some(ask) = found {
            break ask;
        }
        assert!(Instant::now() < deadline, "{asks}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(
        ask["links"],
        json!([{ "title": "Chart", "url": "https://example.com/p95.png", "kind": "page" }]),
        "{ask}"
    );
}

#[test]
fn an_older_runners_post_with_no_links_serves_its_results_as_before() {
    let (a, _laptop, address) = linked("links-older", &[result(json!(null))]);
    let story = json!({
        "key": "github:owner/repo#9", "workflow": "implement", "state": "running", "step": "implement",
        "results": [{ "run": 1, "step": "implement", "outcome": "passed", "summary": "Old" }],
        "asks": [], "steps": [],
    });
    a.publish(
        &Message::new(
            "priory.task.posted",
            json!({ "runner": "b", "key": "github:owner/repo#9", "version": 1, "task": story }),
        )
        .subject("github:owner/repo#9"),
    );

    let deadline = Instant::now() + Duration::from_secs(60);
    let served = loop {
        let (status, body) = runner_http(
            &address,
            "GET",
            "/api/tasks/b:github%3Aowner%2Frepo%239",
            "",
        );
        if status == 200 {
            break body;
        }
        assert!(Instant::now() < deadline, "{status} {body}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(served["results"][0]["summary"], "Old", "{served}");
    assert!(served["results"][0].get("links").is_none(), "{served}");
}
