//! Every human listing shows the control characters of stored text in a visible form, so a title
//! from an issue, an agent or another runner cannot recolor the terminal, retitle it or reorder
//! its text. `--json` keeps the text as it was written.

#[allow(dead_code)]
mod harness;

use std::path::{Path, PathBuf};
use std::process::Output;

/// A color code, an OSC title ended by BEL, and a right-to-left override.
const HOSTILE: &str = "\x1b[31mred \x1b]0;pwn\x07 \u{202e}txet";
const SHOWN: &str = r"\u{1b}[31mred \u{1b}]0;pwn\u{7} \u{202e}txet";

struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("listing-controls")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let setup = Setup { dir };
        setup.priory(&["tasks"]);
        setup
    }

    fn priory(&self, args: &[&str]) -> Output {
        let output = harness::priory()
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("TZ", "UTC")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output
    }

    fn seed(&self, sql: &str) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute_batch(&sql.replace("HOSTILE", &HOSTILE.replace('\'', "''")))
            .unwrap();
    }

    /// Asserts that `args` shows the hostile text escaped, and that `--json` keeps it raw.
    fn shows_it_visibly(&self, args: &[&str]) {
        let text = String::from_utf8(self.priory(args).stdout).unwrap();
        for raw in ['\x1b', '\x07', '\u{202e}'] {
            assert!(
                !text.contains(raw),
                "{raw:?} reached the terminal: {text:?}"
            );
        }
        assert!(text.contains(SHOWN), "{text}");
        let mut json = args.to_vec();
        json.push("--json");
        let json = String::from_utf8(self.priory(&json).stdout).unwrap();
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(contains(&json, HOSTILE), "{json}");
    }
}

/// Whether some string inside `value` holds `text`.
fn contains(value: &serde_json::Value, text: &str) -> bool {
    match value {
        serde_json::Value::String(found) => found.contains(text),
        serde_json::Value::Array(items) => items.iter().any(|item| contains(item, text)),
        serde_json::Value::Object(map) => map.values().any(|item| contains(item, text)),
        _ => false,
    }
}

const TASK: &str = "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
  VALUES (1, 'HOSTILE', 'implement', 'work', 'asleep', 't', 'cli-1');";

#[test]
fn runbook_show_escapes_a_step_title() {
    let setup = Setup::new("runbook");
    setup.seed(
        "INSERT INTO runbook_steps (batch, id, kind, title, by, written)
           VALUES ('batch:2026-12-23-1', 's1', 'deploy', 'HOSTILE', 'ana', '2026-12-23T10:00:00Z');",
    );
    setup.shows_it_visibly(&["runbook", "show", "batch:2026-12-23-1"]);
}

#[test]
fn tasks_escapes_a_task_key() {
    let setup = Setup::new("tasks");
    setup.seed(TASK);
    setup.shows_it_visibly(&["tasks"]);
}

#[test]
fn asks_escapes_a_question() {
    let setup = Setup::new("asks");
    setup.seed(&format!(
        "{TASK} INSERT INTO asks (task, step, kind, question, options)
           VALUES (1, 'work', 'agent', 'HOSTILE', '[]');"
    ));
    setup.shows_it_visibly(&["asks"]);
}

#[test]
fn task_escapes_its_key_and_an_inbox_subject() {
    let setup = Setup::new("task");
    setup.seed(&format!(
        "{TASK} INSERT INTO inbox (id, type, subject, time, data, links, task, outcome)
           VALUES ('e1', 'github.issues.comment', 'HOSTILE', '2026-12-23T10:00:00Z', '{{}}', '[]',
             1, 'kept');"
    ));
    setup.shows_it_visibly(&["task", "1"]);
}

#[test]
fn inbox_unrouted_escapes_an_event_subject_and_line() {
    let setup = Setup::new("unrouted");
    setup.seed(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'github:owner/repo#7', 'implement', 'work', 'done', 't', 'cli-1');
         INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#7');
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           VALUES ('e1', 'github.issue.labeled', 'HOSTILE', '2026-12-23T10:00:00Z',
             json_object('repo', 'owner/repo', 'issue', 7, 'title', 'HOSTILE'), '[]', 'ignored');",
    );
    setup.shows_it_visibly(&["inbox", "--unrouted"]);
}

const REPORT: &str = "INSERT INTO reports (task, revision, report, put)
  VALUES (1, 1, json_object('date', '2026-12-23', 'greeting', 'HOSTILE',
    'sections', json_array(json_object('title', 'HOSTILE',
      'rows', json_array(json_object('id', 'r1', 'text', 'HOSTILE'))))),
    '2026-12-23T10:00:00Z');";

#[test]
fn report_show_escapes_its_greeting_sections_and_rows() {
    let setup = Setup::new("report-show");
    setup.seed(&format!("{TASK} {REPORT}"));
    setup.shows_it_visibly(&["report", "show", "1"]);
}

#[test]
fn report_list_escapes_a_greeting() {
    let setup = Setup::new("report-list");
    setup.seed(&format!("{TASK} {REPORT}"));
    setup.shows_it_visibly(&["report", "list"]);
}
