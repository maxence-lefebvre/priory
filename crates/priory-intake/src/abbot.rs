//! What `priory abbot` publishes: a person's message to an abbot, and its retire or resume.

use crate::intake::{self, ABBOT_SET, JOURNAL_APPENDED};
use crate::request::{REQUESTED, open, open_log, publish};
use herdr_bus::{Message, Timestamp, Uuid};
use priory_factory::abbots::{message_key, messages};
use priory_factory::factory::{EventLog, Factory, Trigger};
use serde_json::json;

/// Publishes `text` from the person to the abbot `id` of `factory`, about the report `about` names
/// when it names one, as `say_on` does.
pub fn say(factory: &Factory, id: &str, text: &str, about: Option<&About>) -> Result<Said, String> {
    known(factory, id)?;
    let trigger = factory
        .triggers
        .get(&messages(id))
        .map(|trigger| &trigger.value);
    say_on(factory.log(), id, trigger, text, None, about)
}

/// The report a person's message to an abbot is about, as every runner can name it: task `task` of
/// runner `runner`, or of the machine that sent it when that machine has no runner name.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct About {
    /// The report's task, by its number on `runner`.
    pub task: i64,
    /// The runner that holds the report, or null for a machine with no runner name.
    pub runner: Option<String>,
    /// The report's series, such as `trigger/nightly`.
    pub series: Option<String>,
    /// The day the report is for, `YYYY-MM-DD`.
    pub date: Option<String>,
    /// The report's headline when the person sent it: the agent's text, which the journal leaves out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headline: Option<String>,
}

/// Publishes `text` from the person to the abbot `id`, whose message trigger is `trigger`: a
/// `heard` entry in its journal, then a source event and a task request on that trigger, keyed
/// `abbot:<id>`. An active message wake on that key hears it; else it starts a wake. Without `key`,
/// each message gets fresh ids, so two equal texts are two messages. With `key`, the `heard` entry's
/// id is `key` and the others follow from it, so a repeat of one message is the same message. With
/// `about`, the `heard` entry names the report and the source event also carries its headline.
/// Returns what it published.
pub fn say_on(
    log: &EventLog,
    id: &str,
    trigger: Option<&Trigger>,
    text: &str,
    key: Option<Uuid>,
    about: Option<&About>,
) -> Result<Said, String> {
    if text.trim().is_empty() {
        return Err("the message is empty".to_owned());
    }
    let trigger = trigger.ok_or_else(|| {
        format!(
            "abbot {id} owns no trigger whose workflow starts with triage, so a message has no wake to start"
        )
    })?;
    let person = std::env::var("USER").ok();
    let time = intake::now().unwrap_or_else(|_| Timestamp::now());
    let [heard, source, task] = published(id, trigger, text, key, about, person.as_deref(), time);
    let heard_id = heard.id.to_string();
    let bus = open_log(log)?;
    for message in [heard, source, task] {
        publish(&*bus, &message)?;
    }
    Ok(Said {
        line: format!("said to abbot {id}, on task key {}", message_key(id)),
        heard: heard_id,
    })
}

/// The `heard` entry, the source event and the task request that `say_on` publishes.
fn published(
    id: &str,
    trigger: &Trigger,
    text: &str,
    key: Option<Uuid>,
    about: Option<&About>,
    person: Option<&str>,
    time: Timestamp,
) -> [Message; 3] {
    let name = messages(id);
    let mut heard = json!({
        "trigger": name,
        "kind": "heard",
        "body": text,
        "person": person.unwrap_or("person"),
        "runner": null,
        "keep": trigger.keep().to_value(),
    });
    let task_key = message_key(id);
    let mut source =
        json!({ "text": text, "person": person, "time": time.to_string(), "abbot": id });
    if let Some(about) = about {
        source["about"] = json!(about);
        heard["about"] = json!(About {
            headline: None,
            ..about.clone()
        });
    }
    let mut heard = Message::new(JOURNAL_APPENDED, heard)
        .subject(name.clone())
        .time(time);
    let mut source = Message::new(REQUESTED, source)
        .subject(task_key.clone())
        .time(time);
    if let Some(key) = key {
        heard = heard.id(key);
        source = source.id(intake::id(&format!("{REQUESTED}:abbot:{key}")));
    }
    let task = intake::task_requested(&name, trigger, &source, task_key);
    [heard, source, task]
}

/// What `say_on` published: its line for the CLI, and the id of the `heard` entry, which the
/// abbot's journal carries once a runner applies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub line: String,
    pub heard: String,
}

/// Publishes the abbot `id`'s retire, or with `retired` false its resume, for every runner to
/// apply in log order.
pub fn set(factory: &Factory, id: &str, retired: bool) -> Result<String, String> {
    known(factory, id)?;
    let time = intake::now().unwrap_or_else(|_| Timestamp::now());
    let data = json!({ "abbot": id, "retired": retired, "person": std::env::var("USER").ok() });
    let message = Message::new(ABBOT_SET, data)
        .subject(format!("abbot:{id}"))
        .time(time);
    publish(&*open(factory)?, &message)?;
    let verb = if retired { "retired" } else { "resumed" };
    Ok(format!(
        "abbot {id} {verb}: it applies when each runner reads the log"
    ))
}

fn known(factory: &Factory, id: &str) -> Result<(), String> {
    match factory.abbots.contains_key(id) {
        true => Ok(()),
        false => Err(format!("no abbot {id}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trigger() -> Trigger {
        serde_json::from_value(json!({ "source": "cli", "repo": "o/r", "workflow": "triage" }))
            .unwrap()
    }

    fn sent(about: Option<&About>) -> [Message; 3] {
        let key = Uuid::new_v4();
        let time: Timestamp = "2026-12-29T07:20:00Z".parse().unwrap();
        published(
            "lark",
            &trigger(),
            "why?",
            Some(key),
            about,
            Some("sam"),
            time,
        )
    }

    #[test]
    fn a_message_with_no_report_carries_the_fields_it_carried_before() {
        let [heard, source, _] = sent(None);
        let keep = trigger().keep().to_value();
        assert_eq!(
            heard.data,
            json!({ "trigger": "abbot-lark", "kind": "heard", "body": "why?", "person": "sam",
                "runner": null, "keep": keep })
        );
        assert_eq!(
            source.data,
            json!({ "text": "why?", "person": "sam", "time": "2026-12-29T07:20:00Z", "abbot": "lark" })
        );
    }

    #[test]
    fn a_message_about_a_report_keeps_its_headline_out_of_the_journal() {
        let about = About {
            task: 7,
            runner: Some("desk".into()),
            series: Some("trigger/nightly".into()),
            date: Some("2026-12-29".into()),
            headline: Some("A calm night".into()),
        };
        let [heard, source, _] = sent(Some(&about));
        assert_eq!(
            heard.data["about"],
            json!({ "task": 7, "runner": "desk", "series": "trigger/nightly", "date": "2026-12-29" })
        );
        assert_eq!(source.data["about"]["headline"], "A calm night");
        assert_eq!(heard.data["body"], "why?");
        assert_eq!(source.data["text"], "why?");
    }
}
