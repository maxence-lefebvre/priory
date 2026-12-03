//! A workflow's `wake_band`: a woken task takes the higher of its own band and that one until it
//! next sleeps or ends (docs/daemon/runs.md).

#[allow(dead_code)]
mod harness;

mod tmux_dir;

use herdr_bus::{Bus, Message, Output as BusOutput};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};
use tmux_dir::TmuxDir;

const STEPS: &str = r#"
[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

const AGENT: &str = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\nYou implement one issue.\n";

const OUTPUT: &str = "factory.intake";

struct Setup {
    dir: PathBuf,
    tmux: TmuxDir,
    daemon: Option<Child>,
}

impl Setup {
    /// A paused daemon, with no room for a run, on a factory whose workflow `review` wakes its tasks into `now`, and whose workflow
    /// `plain` sets no `wake_band`. `tasks` are `(workflow, band)`, numbered from 1.
    fn new(name: &str, tasks: &[(&str, &str)]) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("wake_band")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        for (path, content) in [
            ("factory/factory.toml", "name = \"demo\"".to_owned()),
            (
                "factory/workflows/review.toml",
                format!("start = \"implement\"\nwake_band = \"now\"\n{STEPS}"),
            ),
            (
                "factory/workflows/plain.toml",
                format!("start = \"implement\"\n{STEPS}"),
            ),
            ("factory/agents/implementer/agent.md", AGENT.to_owned()),
            // Too little memory for any run, so a ready task waits in the queue.
            (
                "proc/meminfo",
                "MemTotal: 67108864 kB\nMemFree: 1024 kB\nMemAvailable: 1024 kB\n".to_owned(),
            ),
            ("proc/loadavg", "0.00 0.00 0.00 1/100 12345\n".to_owned()),
            ("proc/sys/kernel/hostname", "runner\n".to_owned()),
        ] {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let mut setup = Setup {
            tmux: TmuxDir::new(&dir),
            dir,
            daemon: None,
        };
        setup.ok(&["pause"]);
        let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
        bus.declare(&BusOutput::new(OUTPUT)).unwrap();
        for (n, (workflow, band)) in tasks.iter().enumerate() {
            let key = format!("cli:task-{}", n + 1);
            let request = Message::new(
                "factory.task.requested",
                json!({ "workflow": workflow, "key": key, "band": band, "lane": null,
                        "trigger": "cli", "source": "source" }),
            )
            .subject(key);
            bus.publish(OUTPUT, &request).unwrap();
        }
        let factory = setup.dir.join("factory");
        setup.ok(&["daemon", factory.to_str().unwrap(), "--once"]);
        let log = fs::File::create(setup.dir.join("daemon.log")).unwrap();
        setup.daemon = Some(
            setup
                .command()
                .args(["daemon", factory.to_str().unwrap()])
                .current_dir(&setup.dir)
                .stderr(log)
                .spawn()
                .unwrap(),
        );
        let socket =
            priory_runtime::runtime::socket_in(Some(setup.tmux.path()), &setup.dir.join("home"));
        let deadline = Instant::now() + Duration::from_secs(30);
        while !socket.exists() {
            assert!(Instant::now() < deadline, "the daemon never listened");
            std::thread::sleep(Duration::from_millis(50));
        }
        setup
    }

    fn command(&self) -> Command {
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("XDG_RUNTIME_DIR", self.tmux.path())
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("PRIORY_PROC", self.dir.join("proc"))
            .env("PRIORY_CGROUP", self.dir.join("cgroup"));
        command
    }

    fn priory(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.priory(args);
        assert!(
            output.status.success(),
            "priory {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn sql(&self, sql: &str, task: i64) {
        rusqlite::Connection::open(self.dir.join("priory.db"))
            .unwrap()
            .execute(sql, [task])
            .unwrap();
    }

    /// Makes `task` sleep after a run, as a run that called `wait` leaves it.
    fn asleep(&self, task: i64) {
        self.sql(
            "INSERT INTO runs (task, step, tmux, session, ended, ended_as)
             SELECT ?1, 'implement', 't', 's', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), 'asleep'
             WHERE NOT EXISTS (SELECT 1 FROM runs WHERE task = ?1)",
            task,
        );
        self.sql("UPDATE tasks SET state = 'asleep' WHERE id = ?1", task);
    }

    /// Makes `task` sleep on an open question its run asked, as ask `task`.
    fn asked(&self, task: i64) {
        self.asleep(task);
        self.sql(
            "INSERT INTO asks (id, task, run, step, kind, question, options)
             SELECT ?1, ?1, (SELECT max(id) FROM runs WHERE task = ?1), 'implement', 'agent',
               'Which?', '[]'",
            task,
        );
    }

    /// `priory queue --json`'s waiting tasks, as `(id, band)` in start order.
    fn waiting(&self) -> Vec<(i64, String)> {
        let queue: Value = serde_json::from_str(&self.ok(&["queue", "--json"])).unwrap();
        queue["waiting"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| {
                (
                    task["id"].as_i64().unwrap(),
                    task["band"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    /// The band `priory tasks --all --json` shows for `task`.
    fn band(&self, task: i64) -> String {
        let tasks: Value = serde_json::from_str(&self.ok(&["tasks", "--all", "--json"])).unwrap();
        let tasks = tasks.get("tasks").unwrap_or(&tasks).as_array().unwrap();
        let task = tasks.iter().find(|row| row["id"] == task).unwrap();
        task["band"].as_str().unwrap().to_owned()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            daemon.kill().unwrap();
            daemon.wait().unwrap();
        }
    }
}

#[test]
fn wake_band_raises_a_woken_task_until_it_next_sleeps() {
    let setup = Setup::new(
        "raises",
        &[
            ("review", "later"),
            ("plain", "later"),
            ("review", "blocker"),
            ("plain", "today"),
        ],
    );
    for task in 1..=3 {
        setup.asleep(task);
    }

    for task in ["1", "2", "3"] {
        setup.ok(&["say", task, "The review asks for a change."]);
    }

    // Task 1 starts in `now`, ahead of the younger `today` task. Task 2's workflow sets no
    // `wake_band`, and task 3's own band is higher than `now`.
    assert_eq!(
        setup.waiting(),
        [
            (3, "blocker".into()),
            (1, "now".into()),
            (4, "today".into()),
            (2, "later".into())
        ]
    );

    setup.asleep(1);
    assert_eq!(setup.band(1), "later");

    setup.ok(&["say", "1", "Another comment."]);
    assert_eq!(setup.band(1), "now");
    setup.ok(&["cancel", "1"]);
    assert_eq!(setup.band(1), "later");
}

#[test]
fn a_person_who_moves_a_woken_task_keeps_it_where_they_put_it() {
    let setup = Setup::new("moved", &[("review", "later"), ("review", "later")]);
    setup.asleep(1);
    setup.asleep(2);
    setup.ok(&["say", "1", "The review asks for a change."]);
    setup.ok(&["say", "2", "The review asks for a change."]);
    assert_eq!(setup.band(1), "now");

    setup.ok(&["move", "1", "--band", "today"]);
    setup.ok(&["move", "2", "--top"]);
    setup.asleep(1);
    setup.asleep(2);

    assert_eq!(setup.band(1), "today");
    assert_eq!(setup.band(2), "now");
}

#[test]
fn a_woken_task_returns_to_its_band_behind_a_task_moved_to_the_top() {
    let setup = Setup::new("returns", &[("review", "later"), ("plain", "later")]);
    setup.asleep(1);
    setup.ok(&["say", "1", "The review asks for a change."]);
    assert_eq!(setup.band(1), "now");

    setup.ok(&["move", "2", "--top"]);
    setup.asleep(1);
    // An answer at a human step returns the task to the queue for its next model step, with no
    // wake to raise it.
    setup.sql("UPDATE tasks SET state = 'ready' WHERE id = ?1", 1);

    // Task 1 is older, so it would start first without the person's move.
    assert_eq!(setup.waiting(), [(2, "later".into()), (1, "later".into())]);
}

#[test]
fn an_answer_raises_a_woken_task_to_wake_band() {
    let setup = Setup::new("answer", &[("review", "later")]);
    setup.asked(1);

    setup.ok(&["answer", "--revision", "1", "1", "Use the first one."]);

    assert_eq!(setup.band(1), "now");
}

#[test]
fn an_answer_that_runs_a_command_raises_a_woken_task_to_wake_band() {
    let setup = Setup::new("command", &[("review", "later")]);
    setup.asked(1);
    let command =
        json!({ "argv": ["true"], "target": "ops", "dir": setup.dir, "runs": ["deploy"] });
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "UPDATE asks SET options = '[\"deploy\",\"wait\"]', command = ?1 WHERE id = 1",
            [command.to_string()],
        )
        .unwrap();

    setup.ok(&["answer", "--run", "--revision", "1", "1", "deploy"]);

    // The command runs after the answer, and its end wakes the task.
    let deadline = Instant::now() + Duration::from_secs(30);
    while setup.band(1) != "now" {
        assert!(
            Instant::now() < deadline,
            "the command's end never raised task 1"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_dismissal_raises_a_woken_task_to_wake_band() {
    let setup = Setup::new("dismiss", &[("review", "later")]);
    setup.asked(1);

    setup.ok(&["dismiss", "--revision", "1", "1"]);

    assert_eq!(setup.band(1), "now");
}

#[test]
fn a_say_raises_a_woken_task_to_wake_band() {
    let setup = Setup::new("say", &[("review", "later")]);
    setup.asleep(1);

    setup.ok(&["say", "1", "The review asks for a change."]);

    assert_eq!(setup.band(1), "now");
}
