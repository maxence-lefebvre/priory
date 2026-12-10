//! The issue description an issue event carries, which the web view shows on the task's Issue tab.

use serde_json::Value;

/// The most characters of an issue description an event carries.
pub(super) const LIMIT: usize = 20_000;

/// Sets `issue_description` in `data` to `description`, trimmed and cut at `LIMIT` characters with
/// a note. Leaves `data` without it when the description is missing or blank.
pub(super) fn set(data: &mut Value, description: &Value) {
    let Some(description) = description.as_str().map(str::trim) else {
        return;
    };
    if description.is_empty() {
        return;
    }
    let kept = match description.char_indices().nth(LIMIT) {
        Some((end, _)) => format!(
            "{}\n\n(Cut at 20,000 characters.)",
            description[..end].trim_end()
        ),
        None => description.to_owned(),
    };
    data["issue_description"] = Value::String(kept);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::fuzz::json_value;
    use proptest::prelude::*;
    use serde_json::json;

    fn kept(description: Value) -> Value {
        let mut data = json!({});
        set(&mut data, &description);
        data["issue_description"].clone()
    }

    #[test]
    fn a_long_description_is_cut_at_the_limit_with_a_note() {
        let cut = kept(json!("é".repeat(25_000)));

        let cut = cut.as_str().unwrap();
        assert_eq!(
            cut,
            format!("{}\n\n(Cut at 20,000 characters.)", "é".repeat(LIMIT))
        );
    }

    #[test]
    fn a_description_at_the_limit_is_kept_whole_and_a_blank_one_is_left_out() {
        assert_eq!(kept(json!(" a\n")), json!("a"));
        assert_eq!(kept(json!("x".repeat(LIMIT))), json!("x".repeat(LIMIT)));
        assert_eq!(kept(json!("  ")), Value::Null);
        assert_eq!(kept(Value::Null), Value::Null);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn a_description_of_any_shape_is_set_without_panicking(description in json_value()) {
            kept(description);
        }
    }
}
