use super::*;
use std::fs;

/// A workflow of human steps, each one going to the next.
pub(super) fn workflow(steps: &[&str]) -> String {
    let mut text = format!("start = \"{}\"\n", steps[0]);
    for (at, step) in steps.iter().enumerate() {
        let next = steps.get(at + 1).unwrap_or(&"done");
        text.push_str(&format!(
            "\n[[steps]]\nid = \"{step}\"\ndecides = \"human\"\neffect = \"none\"\n\
             options = [\"go\"]\nnext = {{ go = \"{next}\" }}\n"
        ));
    }
    text
}

/// A log of `count` messages the consumer `c` has yet to read, in the folder `name`.
pub(super) fn backlog(name: &str, count: usize) -> herdr_bus::Bus {
    let home = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let bus = herdr_bus::Bus::open(&home.join("bus.db")).unwrap();
    Log::declare(&bus, &herdr_bus::Output::new(OUTPUT)).unwrap();
    for at in 0..count {
        let message = herdr_bus::Message::new("t.event", serde_json::json!({ "at": at }));
        Log::publish(&bus, OUTPUT, &message).unwrap();
    }
    bus
}
