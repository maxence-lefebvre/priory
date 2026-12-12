//! A consult is a span under the step that asked, in the asking task's exported trace
//! (docs/daemon/trace.md#opentelemetry-export).

use super::*;

#[test]
fn a_consult_is_exported_as_a_span_under_the_span_of_the_step_that_asked() {
    let mut setup = consulting("consult-span", "");
    let factory = factory_toml("") + "\n[telemetry]\notlp = \"http://127.0.0.1:4318\"\n";
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.calls(&[
        consult("sentry"),
        reported("Release 4.2 introduced WEB-41."),
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.memory(60);
    setup.until("tasks", |rows| with(rows, 4, "done") == 2);

    let asked = traced(&setup, "factory.consult.asked");
    let step = asked[0]["data"]["step"].clone();
    let deadline = Instant::now() + Duration::from_secs(60);
    let (consult, parent) = loop {
        let spans = spans(&setup.complete_posts());
        let consult = spans.iter().find(|span| span["name"] == "consult sentry");
        let parent = consult.and_then(|consult| {
            spans
                .iter()
                .find(|span| span["spanId"] == consult["parentSpanId"])
        });
        if let (Some(consult), Some(parent)) = (consult, parent) {
            break (consult.clone(), parent.clone());
        }
        assert!(Instant::now() < deadline, "no consult span: {spans:?}");
        std::thread::sleep(Duration::from_millis(50));
    };

    assert_eq!(parent["name"], step, "{parent}");
    assert_eq!(attribute(&parent["attributes"], "priory.task.id"), "1");
    assert_eq!(consult["traceId"], parent["traceId"]);
    let attributes = &consult["attributes"];
    assert_eq!(attribute(attributes, "priory.task.id"), "1");
    assert_eq!(attribute(attributes, "priory.consult.id"), "1");
    assert_eq!(
        attribute(attributes, "priory.consult.investigator"),
        "sentry"
    );
    assert_eq!(attribute(attributes, "priory.consult.outcome"), "reported");
    assert_eq!(attribute(attributes, "priory.consult.investigation"), "2");
    assert_eq!(
        attribute(attributes, "priory.consult.reused"),
        json!({"boolValue": false})
    );
    let time = |span: &serde_json::Value, key: &str| -> u64 {
        span[key].as_str().unwrap().parse().unwrap()
    };
    assert!(time(&parent, "startTimeUnixNano") <= time(&consult, "startTimeUnixNano"));
    assert!(time(&consult, "startTimeUnixNano") < time(&consult, "endTimeUnixNano"));
    assert!(time(&consult, "endTimeUnixNano") <= time(&parent, "endTimeUnixNano"));
}
