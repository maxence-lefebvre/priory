//! What `priory abbot` publishes: a person's message to an abbot, and its retire or resume.

use crate::intake::{self, ABBOT_SET, JOURNAL_APPENDED};
use crate::request::{REQUESTED, open, open_log, publish};
use herdr_bus::{Message, Timestamp, Uuid};
use priory_factory::abbots::{message_key, messages};
use priory_factory::factory::{EventLog, Factory, Trigger};
use serde_json::json;

/// Publishes `text` from the person to the abbot `id` of `factory`, as `say_on` does.
pub fn say(factory: &Factory, id: &str, text: &str) -> Result<Said, String> {
    known(factory, id)?;
    let trigger = factory
        .triggers
        .get(&messages(id))
        .map(|trigger| &trigger.value);
    say_on(factory.log(), id, trigger, text, None)
}

/// Publishes `text` from the person to the abbot `id`, whose message trigger is `trigger`: a
/// `heard` entry in its journal, then a source event and a task request on that trigger, keyed
/// `abbot:<id>`. An active message wake on that key hears it; else it starts a wake. Without `key`,
/// each message gets fresh ids, so two equal texts are two messages. With `key`, the `heard` entry's
/// id is `key` and the others follow from it, so a repeat of one message is the same message.
/// Returns what it published.
pub fn say_on(
    log: &EventLog,
    id: &str,
    trigger: Option<&Trigger>,
    text: &str,
    key: Option<Uuid>,
) -> Result<Said, String> {
    if text.trim().is_empty() {
        return Err("the message is empty".to_owned());
    }
    let trigger = trigger.ok_or_else(|| {
        format!(
            "abbot {id} owns no trigger whose workflow starts with triage, so a message has no wake to start"
        )
    })?;
    let name = messages(id);
    let person = std::env::var("USER").ok();
    let time = intake::now().unwrap_or_else(|_| Timestamp::now());
    let heard = json!({
        "trigger": name,
        "kind": "heard",
        "body": text,
        "person": person.as_deref().unwrap_or("person"),
        "runner": null,
        "keep": trigger.keep().to_value(),
    });
    let mut heard = Message::new(JOURNAL_APPENDED, heard)
        .subject(name.clone())
        .time(time);
    let task_key = message_key(id);
    let source = json!({ "text": text, "person": person, "time": time.to_string(), "abbot": id });
    let mut source = Message::new(REQUESTED, source)
        .subject(task_key.clone())
        .time(time);
    if let Some(key) = key {
        heard = heard.id(key);
        source = source.id(intake::id(&format!("{REQUESTED}:abbot:{key}")));
    }
    let key = task_key;
    let heard_id = heard.id.to_string();
    let task = intake::task_requested(&name, trigger, &source, key.clone());
    let bus = open_log(log)?;
    for message in [heard, source, task] {
        publish(&*bus, &message)?;
    }
    Ok(Said {
        line: format!("said to abbot {id}, on task key {key}"),
        heard: heard_id,
    })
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
