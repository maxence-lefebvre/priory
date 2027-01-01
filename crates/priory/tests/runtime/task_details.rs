//! Another runner's task page reads the parts its post leaves out from that runner, over the log,
//! while a person has it open (docs/daemon/runners.md#a-tasks-detail-on-request).

use super::task_pages::until_page;
use super::*;

const KEY: &str = "github:owner/repo#1";
const NAMED: &str = "a:github%3Aowner%2Frepo%231";
const ON: &str = "[log]\ntask_details = true";

/// Runner `a` holds task 1 as `waiting`, with no room to start it, and runner `b` serves on the
/// same log, each with `tables` added to its factory.toml. Returns both and `b`'s address.
fn waiting_on_a(test: &str, tables: [&str; 2]) -> (Setup, Setup, String) {
    let mut a = runner(test, "a", None);
    let mut b = runner(test, "b", Some(&a));
    for (setup, table) in [&a, &b].into_iter().zip(tables) {
        let file = setup.dir.join("factory/factory.toml");
        let toml = fs::read_to_string(&file).unwrap();
        fs::write(file, format!("{toml}\n{table}\n")).unwrap();
    }
    with_serve(&b);
    a.publish(&requested(1));
    a.memory(0);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "waiting" }),
    );
    let address = start_serving(&mut b, T0);
    (a, b, address)
}

#[test]
fn another_runners_page_reads_its_held_prompts_on_request_and_a_token_stays_behind() {
    let (a, _b, address) = waiting_on_a("details", [ON, ON]);
    person(&a, "say", &["1", "Read the design note first."]);
    person(
        &a,
        "say",
        &["1", "The key is ghp_0123456789abcdefghijklmnopqrstuvwxyz"],
    );

    let page = until_page(&address, NAMED, |page| {
        page["detail"]["state"] == "kept"
            && page["prompts"]
                .as_array()
                .is_some_and(|prompts| prompts.len() == 2)
    });

    assert!(
        page["prompts"][0]
            .to_string()
            .contains("Read the design note first."),
        "{page}"
    );
    assert!(!page["prompts"][1].to_string().contains("ghp_"), "{page}");
    assert_eq!(
        page["prompts"][1]["withheld"], "it may hold a secret",
        "{page}"
    );
    assert!(page["detail"]["read"].is_string(), "{page}");
    assert!(page["spent_usd"].is_number(), "{page}");
    let sent = on_log(&a, "priory.task.detail.sent");
    assert!(
        sent.iter().all(|message| message.data["to"] == "priory.b"),
        "{sent:?}"
    );
    assert!(
        !sent
            .iter()
            .any(|message| message.data.to_string().contains("ghp_")),
        "the token never reaches the log: {sent:?}"
    );
}

#[test]
fn without_the_key_no_machine_wants_or_sends_a_detail() {
    let (a, _b, address) = waiting_on_a("no-details", ["", ""]);
    person(&a, "say", &["1", "Read the design note first."]);
    let page = until_page(&address, NAMED, |page| page["posted"].is_string());
    for _ in 0..3 {
        until_page(&address, NAMED, |page| page["detail"]["state"] == "off");
    }

    assert!(page["prompts"].is_null(), "{page}");
    for kind in ["priory.task.detail.wanted", "priory.task.detail.sent"] {
        assert!(on_log(&a, kind).is_empty(), "{kind}");
    }
    let alive = on_log(&a, "priory.runner.alive");
    assert_eq!(
        alive.last().unwrap().data["features"],
        json!(["carried-says", "report-abbot-comments"])
    );
}

#[test]
fn a_runner_that_names_no_detail_feature_gets_no_want_and_its_page_says_so() {
    // `a` stands for a runner one release behind: its alive message names no `task-details`.
    let (a, _b, address) = waiting_on_a("older-details", ["", ON]);
    logged(&a, "priory.runner.alive", json!({ "runner": "a" }));

    // The claim can show before the post: wait for both, so the page is the one a person reads.
    let page = until_page(&address, NAMED, |page| {
        page["detail"]["state"] == "older" && page["posted"].is_string()
    });

    assert!(
        page["prompts"].is_null(),
        "no detail from an older runner: {page}"
    );
    assert!(on_log(&a, "priory.task.detail.wanted").is_empty());
}
