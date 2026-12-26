use super::*;

const SESSION: [(&str, &str); 1] = [("CLAUDE_CODE_SESSION_ID", "8f3c2a10")];

/// A request of revision 2026-07-28 from a client that declares the tasks extension when `tasks`.
fn modern(method: &str, mut params: serde_json::Value, tasks: bool) -> serde_json::Value {
    let mut capabilities = json!({});
    if tasks {
        capabilities["extensions"] = json!({ "io.modelcontextprotocol/tasks": {} });
    }
    params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": capabilities });
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

impl Setup {
    /// Runs `priory answer` with `args` until a daemon takes it, as after a restart.
    fn answer_ask(&self, args: &[&str]) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let answered = self.priory(&[&["answer"], args].concat());
            if answered.status.success() {
                return;
            }
            assert!(Instant::now() < deadline, "{answered:?}");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Waits until the fake `deliver` ran `calls` times.
    fn delivered_times(&self, calls: usize) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while delivered(self).len() < calls {
            assert!(Instant::now() < deadline, "{:?}", delivered(self));
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// The reply to one request, each from a new server, as a session's restarted server sends it.
    fn request(&self, env: &[(&str, &str)], request: serde_json::Value) -> serde_json::Value {
        let (exit, replies) = self.outside(env, &[request]);
        assert!(exit.status.success(), "{exit:?}");
        replies[0].clone()
    }

    /// Asks `name` as a task from the session `env`, and returns the task.
    fn ask_task(&self, env: &[(&str, &str)], name: &str, options: &[&str]) -> serde_json::Value {
        let params = json!({ "name": "ask", "arguments": mcp_ask(name, options) });
        self.request(env, modern("tools/call", params, true))["result"].clone()
    }

    fn poll_task(&self, env: &[(&str, &str)], task: &serde_json::Value) -> serde_json::Value {
        let params = json!({ "taskId": task["taskId"] });
        self.request(env, modern("tasks/get", params, true))
    }

    /// The text of a completed task's result.
    fn answered(&self, env: &[(&str, &str)], task: &serde_json::Value) -> String {
        let polled = self.poll_task(env, task)["result"].clone();
        assert_eq!(polled["status"], "completed", "{polled}");
        polled["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

#[test]
fn an_ask_that_declares_tasks_waits_and_completes_with_the_answer_through_restarts() {
    let mut setup = Setup::new("ask-task-answer");
    setup.start();
    listening(&setup);
    let plain = json!({ "name": "ask", "arguments": mcp_ask("cache.plain", &["ship"]) });

    let task = setup.ask_task(&SESSION, "cache.ship", &["ship", "wait"]);
    let untasked = setup.request(&SESSION, modern("tools/call", plain, false));
    let waiting = setup.poll_task(&SESSION, &task)["result"].clone();

    assert_eq!(task["resultType"], "task", "{task}");
    assert_eq!(task["status"], "working");
    assert_eq!(task["ttlMs"], serde_json::Value::Null);
    assert_eq!(task["pollIntervalMs"], 10_000);
    assert_eq!(untasked["result"]["resultType"], "complete");
    assert_eq!(
        untasked["result"]["content"][0]["text"],
        "stored as ask cache.plain; no delivery is set up for this session, so read the answer with asks"
    );
    assert_eq!(waiting["resultType"], "complete");
    assert_eq!(waiting["status"], "working");
    assert_eq!(
        waiting["statusMessage"],
        "Ask cache.ship waits for a person on the desk."
    );

    setup.crash();
    setup.start();
    listening(&setup);
    setup.answer_ask(&["--expected", "1", "--", "cache.ship", "ship"]);

    assert_eq!(
        setup.answered(&SESSION, &task),
        "A person answered ask cache.ship (revision 1): ship"
    );
}

#[test]
fn a_dismissal_completes_the_task_and_a_revision_keeps_it_working_until_its_own_answer() {
    let mut setup = Setup::new("ask-task-revise");
    setup.start();
    listening(&setup);
    let dismissed = setup.ask_task(&SESSION, "cache.drop", &["ship", "wait"]);
    let revised = setup.ask_task(&SESSION, "cache.ship", &["ship", "wait"]);

    setup.priory(&["dismiss", "cache.drop"]);
    let mut cli = mcp_ask("cache.ship", &["ship", "drop"]);
    cli.as_object_mut().unwrap().remove("id");
    setup.priory(&["ask", "cache.ship", &cli.to_string()]);

    assert_eq!(
        setup.answered(&SESSION, &dismissed),
        "A person dismissed ask cache.drop without an answer. Continue your task."
    );
    assert_eq!(
        setup.poll_task(&SESSION, &revised)["result"]["status"],
        "working"
    );

    setup.answer_ask(&["--expected", "2", "--", "cache.ship", "drop"]);

    assert_eq!(
        setup.answered(&SESSION, &revised),
        "A person answered ask cache.ship (revision 2): drop"
    );
}

#[test]
fn only_the_asking_session_reads_its_task_and_a_cancel_leaves_the_ask_on_the_desk() {
    let mut setup = Setup::new("ask-task-owner");
    setup.start();
    listening(&setup);
    let task = setup.ask_task(&SESSION, "cache.ship", &["ship", "wait"]);
    let mut guessed = task.clone();
    guessed["taskId"] = json!("ask-1-00000000000000000000000000000000");

    let foreign = setup.poll_task(&[("CLAUDE_CODE_SESSION_ID", "someone-else")], &task);
    let unknown = setup.poll_task(&SESSION, &guessed);
    let params = json!({ "taskId": task["taskId"] });
    let cancel = setup.request(&SESSION, modern("tasks/cancel", params, true));
    let cancelled = setup.poll_task(&SESSION, &task)["result"].clone();

    for refused in [&foreign, &unknown] {
        assert_eq!(refused["error"]["code"], -32602, "{refused}");
    }
    assert_eq!(cancel["result"]["resultType"], "complete", "{cancel}");
    assert_eq!(cancelled["status"], "cancelled");
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    assert_eq!(asks["asks"][0]["state"], "open", "{asks}");
}

#[test]
fn a_collected_answer_is_never_typed_and_one_no_poll_collects_is_delivered_once() {
    let mut setup = delivering("ask-task-deliver", "exit 0");
    setup.start();
    listening(&setup);
    let env = [
        ("HC_TERMINAL_ID", "t9"),
        ("CLAUDE_CODE_SESSION_ID", "8f3c2a10"),
    ];
    let collected = setup.ask_task(&env, "cache.ship", &["ship", "wait"]);
    let gone = setup.ask_task(&env, "cache.gone", &["ship", "wait"]);

    setup.answer_ask(&["--expected", "1", "--", "cache.ship", "ship"]);
    setup.answer_ask(&["--expected", "1", "--", "cache.gone", "wait"]);
    let text = setup.answered(&env, &collected);

    assert_eq!(text, "A person answered ask cache.ship (revision 1): ship");
    assert_eq!(delivered(&setup), Vec::<Vec<String>>::new());

    setup.delivered_times(1);
    delivery(&setup, "cache.gone", |delivery| {
        delivery["state"] == "delivered"
    });
    let late = setup.answered(&env, &gone);

    assert_eq!(
        delivered(&setup),
        [["cache.gone", "1", "t9 8f3c2a10", "answered", "wait"]]
    );
    assert_eq!(
        late,
        "The answer to ask cache.gone (revision 1) already reached this session as a message: act on it once."
    );
    assert_eq!(setup.answered(&env, &collected), text);
}

const NOT_ANSWERING: &str = "Priory is not answering. This session goes on following the ask, and gets the answer once the daemon is back.";

/// A session's server that stays up across requests, as Claude Code keeps it.
struct Server {
    child: Child,
    replies: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
}

impl Server {
    fn start(setup: &Setup, env: &[(&str, &str)]) -> Server {
        let mut child = setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .args(["mcp", "--outside"])
            .env_remove("PRIORY_SESSION")
            .env_remove("HC_TERMINAL_ID")
            .envs(env.iter().copied())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let replies = std::io::BufRead::lines(std::io::BufReader::new(stdout));
        Server { child, replies }
    }

    fn send(&mut self, request: serde_json::Value) -> serde_json::Value {
        let stdin = self.child.stdin.as_mut().unwrap();
        std::io::Write::write_all(stdin, format!("{request}\n").as_bytes()).unwrap();
        serde_json::from_str(&self.replies.next().unwrap().unwrap()).unwrap()
    }

    fn poll(&mut self, task: &serde_json::Value) -> serde_json::Value {
        let params = json!({ "taskId": task["taskId"] });
        self.send(modern("tasks/get", params, true))["result"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_poll_the_daemon_does_not_answer_keeps_the_task_working_until_it_is_back() {
    let mut setup = Setup::new("ask-task-outage");
    setup.start();
    listening(&setup);
    let mut server = Server::start(&setup, &SESSION);
    let params = json!({ "name": "ask", "arguments": mcp_ask("cache.ship", &["ship", "wait"]) });
    let task = server.send(modern("tools/call", params, true))["result"].clone();
    let mut guessed = task.clone();
    guessed["taskId"] = json!("ask-1-00000000000000000000000000000000");

    setup.crash();
    let followed = server.poll(&task);
    let restarted = setup.poll_task(&SESSION, &task)["result"].clone();

    assert_eq!(followed["status"], "working", "{followed}");
    assert_eq!(followed["statusMessage"], NOT_ANSWERING);
    assert_eq!(followed["createdAt"], task["createdAt"]);
    assert_eq!(restarted["status"], "working", "{restarted}");
    assert_eq!(restarted["statusMessage"], NOT_ANSWERING);
    assert_eq!(restarted["ttlMs"], serde_json::Value::Null);

    setup.start();
    setup.answer_ask(&["--expected", "1", "--", "cache.ship", "ship"]);
    let deadline = Instant::now() + Duration::from_secs(60);
    let woken = loop {
        let polled = server.poll(&task);
        if polled["status"] == "completed" {
            break polled;
        }
        assert!(Instant::now() < deadline, "{polled}");
        std::thread::sleep(Duration::from_millis(200));
    };

    assert_eq!(
        woken["result"]["content"][0]["text"],
        "A person answered ask cache.ship (revision 1): ship"
    );
    let params = json!({ "taskId": guessed["taskId"] });
    let unknown = server.send(modern("tasks/get", params, true));
    assert_eq!(unknown["error"]["code"], -32602, "{unknown}");
}

#[test]
fn a_running_delivery_keeps_the_task_working_and_a_failed_one_gives_the_answer() {
    let mut setup = delivering(
        "ask-task-typing",
        "case \"$1\" in cache.run) while [ -e \"$FAKE_DIR/hold\" ]; do sleep 0.1; done;; cache.fail) exit 1;; esac",
    );
    fs::write(setup.dir.join("fake/hold"), "").unwrap();
    setup.start();
    listening(&setup);
    let env = [
        ("HC_TERMINAL_ID", "t9"),
        ("CLAUDE_CODE_SESSION_ID", "8f3c2a10"),
    ];
    let running = setup.ask_task(&env, "cache.run", &["ship", "wait"]);
    let failing = setup.ask_task(&env, "cache.fail", &["ship", "wait"]);
    setup.answer_ask(&["--expected", "1", "--", "cache.run", "ship"]);
    setup.answer_ask(&["--expected", "1", "--", "cache.fail", "wait"]);

    let wait_for = |name: &str, state: &str| {
        let deadline = Instant::now() + Duration::from_secs(120);
        while delivery(&setup, name, |_| true)["state"] != state {
            assert!(Instant::now() < deadline, "{name} never {state}");
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    wait_for("cache.run", "running");
    let typing = setup.poll_task(&env, &running)["result"].clone();
    wait_for("cache.fail", "failed");
    let failed = setup.answered(&env, &failing);

    assert_eq!(typing["status"], "working", "{typing}");
    assert_eq!(
        typing["statusMessage"],
        "The answer to ask cache.run is being typed into this session as a message."
    );
    assert_eq!(
        failed,
        "A person answered ask cache.fail (revision 1): wait"
    );

    fs::remove_file(setup.dir.join("fake/hold")).unwrap();
    wait_for("cache.run", "delivered");

    assert_eq!(
        setup.answered(&env, &running),
        "The answer to ask cache.run (revision 1) already reached this session as a message: act on it once."
    );
}
