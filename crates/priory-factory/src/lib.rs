pub mod abbots;
pub mod case;
pub mod debounce;
pub mod draw;
pub mod explain;
pub mod factory;
pub mod filters;
pub mod guard;
mod guard_input;
pub mod keep_busy;
pub mod labels;
pub mod lanes;
pub mod lines;
pub mod outside;
pub mod paths;
pub mod private;
pub mod publish;
pub mod readiness;
pub mod review_tokens;
pub mod rules;
pub mod secrets;
pub mod skills;
pub mod stage;
pub mod staged;
pub mod usage;
pub mod warning;

/// A count and its noun, such as `1 task` or `2 tasks`; `many` covers irregular plurals.
pub fn plural(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}
