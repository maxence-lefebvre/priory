use super::*;

#[test]
fn base_checks_map_trunk_checks_and_an_empty_list_names_its_line() {
    let text = |list: &str| {
        format!(
            "name = \"demo\"\n\n[repos.\"owner/repo\"]\nbase_checks = {{ install = [{list}] }}\n"
        )
    };
    let ok = check(&factory(
        "base-checks-ok",
        &with("factory.toml", &text("\"ci\", \"web-e2e / build-apps\"")),
    ));
    let empty = check(&factory(
        "base-checks-empty",
        &with("factory.toml", &text("")),
    ));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (empty.code, empty.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[repos.\"owner/repo\"] base_checks` key `install` needs at least one pull request check\n"
        )
    );
}
