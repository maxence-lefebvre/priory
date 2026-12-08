use priory_core::bulk::{LaneAct, LaneLine, move_lane};
use priory_core::state;
use priory_factory::factory::Hold;
use std::process::ExitCode;

/// Whether a verb's arguments name a lane instead of a task.
pub(crate) fn names_lane(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--lane")
}

/// `priory move --lane LANE [--band BAND] [--top]`, `hold --lane LANE --reason TEXT [--until
/// TIME]` or `release --lane LANE`, each with `[--expected REVISION]`.
pub(crate) fn lane_verb(verb: &str, args: Vec<String>) -> ExitCode {
    let Some((expected, args)) = super::expected(args) else {
        return super::usage();
    };
    let [flag, lane, rest @ ..] = &args[..] else {
        return super::usage();
    };
    if flag != "--lane" {
        return super::usage();
    }
    let (mut band, mut top, mut reason, mut until) = (None, false, None, None);
    let mut rest = rest.iter();
    while let Some(flag) = rest.next() {
        let parsed = match (verb, flag.as_str()) {
            ("move", "--top") if !top => {
                top = true;
                true
            }
            ("move", "--band") if band.is_none() => {
                band = rest.next();
                band.is_some()
            }
            ("hold", "--reason") if reason.is_none() => {
                reason = rest.next().cloned();
                reason.is_some()
            }
            ("hold", "--until") if until.is_none() => {
                until = rest.next().cloned();
                until.is_some()
            }
            _ => false,
        };
        if !parsed {
            return super::usage();
        }
    }
    let hold = match (verb, reason) {
        ("move", _) if band.is_none() && !top => return super::usage(),
        ("move", _) => {
            let moved = state::open().and_then(|mut db| {
                move_lane(&mut db, lane, band.map(String::as_str), top, expected)
            });
            return super::exit("move", moved.map(|text| println!("{text}")));
        }
        ("hold", None) => return super::usage(),
        ("hold", Some(reason)) => Some(Hold {
            reason,
            until,
            ..Hold::default()
        }),
        _ => None,
    };
    let line = LaneLine {
        lane_act: LaneAct {
            act: verb.to_owned(),
            lane: lane.clone(),
            hold,
            expected,
        },
    };
    super::send(
        verb,
        &serde_json::to_string(&line).expect("a lane line serializes"),
    )
}
