//! The text of `priory runners`, from the JSON its `--json` prints.

use serde_json::Value;

/// One line of column names, then one tab-separated row per runner.
pub(crate) fn text(listed: &Value) -> String {
    let mut out = String::from("runner\talive\tfeatures\troom\tfull\n");
    for runner in listed["runners"].as_array().into_iter().flatten() {
        let alive = match runner["alive_age_seconds"].as_i64() {
            Some(age) => format!("{} ago", age_text(age)),
            None => "never".to_owned(),
        };
        let features = names(&runner["features"]);
        let want = &runner["want"];
        let room = match want["age_seconds"].as_i64() {
            _ if listed["unknown"].is_string() => {
                format!(
                    "unknown: {}",
                    listed["unknown"].as_str().unwrap_or_default()
                )
            }
            None => "no room: no want".to_owned(),
            Some(age) if want["live"] != true => {
                format!("no room: its want is {} old", age_text(age))
            }
            Some(age) => {
                let room = &want["room"];
                format!(
                    "{} GB memory, {} GB disk, load {} under {}; want {} old",
                    room["memory_gb"],
                    room["disk_gb"],
                    room["load"],
                    room["ceiling"],
                    age_text(age)
                )
            }
        };
        let full = match want["live"] == true {
            true => full(&want["full"]),
            false => "-".to_owned(),
        };
        let cell = priory_core::listing::visible;
        out.push_str(&format!(
            "{}\t{alive}\t{}\t{}\t{}\n",
            cell(runner["runner"].as_str().unwrap_or_default()),
            cell(&features),
            cell(&room),
            cell(&full)
        ));
    }
    out
}

/// Such as `45s`, `3m` or `2h`.
fn age_text(seconds: i64) -> String {
    if seconds < 120 {
        format!("{seconds}s")
    } else if seconds < 7200 {
        format!("{}m", seconds / 60)
    } else {
        format!("{}h", seconds / 3600)
    }
}

/// A JSON list of strings or numbers, comma-separated, or `-` when empty.
fn names(list: &Value) -> String {
    let names: Vec<String> = list
        .as_array()
        .into_iter()
        .flatten()
        .map(|name| name.as_str().map_or(name.to_string(), str::to_owned))
        .collect();
    match names.is_empty() {
        true => "-".to_owned(),
        false => names.join(", "),
    }
}

/// What a want says its runner cannot start, such as `lanes a/x; review batches 3`.
fn full(full: &Value) -> String {
    let mut parts: Vec<String> = [
        ("lanes", "lanes"),
        ("triggers", "triggers"),
        ("review_lanes", "review lanes"),
        ("review_batches", "review batches"),
        ("spend_lanes", "spend lanes"),
        ("spend_triggers", "spend triggers"),
    ]
    .into_iter()
    .filter(|(field, _)| full[field].as_array().is_some_and(|list| !list.is_empty()))
    .map(|(field, label)| format!("{label} {}", names(&full[field])))
    .collect();
    if full["review_no_lane"] == true {
        parts.push("review: the tasks with no lane".to_owned());
    }
    match parts.is_empty() {
        true => "-".to_owned(),
        false => parts.join("; "),
    }
}
