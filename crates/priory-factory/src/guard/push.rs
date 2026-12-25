//! `git push` and the calls that move the head or hold for news.

use super::{Git, commands, help, positional, starts, takes_value};

/// Whether `command` also runs a git command that moves the branch's commit, so an approval given
/// at the commit before it does not cover what follows.
pub fn moves_head(command: &str) -> bool {
    const MOVES: &[&str] = &[
        "commit",
        "merge",
        "rebase",
        "cherry-pick",
        "am",
        "reset",
        "pull",
        "revert",
        "checkout",
        "switch",
        "stash",
        "update-ref",
    ];
    commands(command).iter().any(|words| {
        words[0] == "git"
            && positional(words)
                .first()
                .is_some_and(|sub| MOVES.contains(sub))
    })
}

/// Whether a call opens a pull request, pushes, or ends or sleeps the run: the calls Priory holds
/// once while news of the task is unread. A dry run or a help request is not held.
pub fn holds_for_news(tool: &str, command: Option<&str>) -> bool {
    if let Some(name) = tool.strip_prefix("mcp__") {
        return name.rsplit_once("__").is_some_and(|(server, short)| {
            if server == "priory" {
                return matches!(short, "result" | "ask" | "wait" | "consult" | "hand_over");
            }
            short == "create_pull_request"
        });
    }
    let Some(command) = command else {
        return false;
    };
    commands(command).iter().any(|words| {
        let pushes = words[0] == "git"
            && positional(words).first() == Some(&"push")
            && words
                .iter()
                .position(|word| word == "push")
                .is_some_and(|at| !dry_run(&words[at + 1..]));
        !help(words) && (pushes || starts(words, &["gh", "pr", "create"], &[]))
    })
}

/// Whether a `git push` with `args` sends nothing: its last `--dry-run` or `--no-dry-run` decides.
pub(crate) fn dry_run(args: &[String]) -> bool {
    let mut dry = false;
    let mut args = args.iter();
    while let Some(arg) = args.next().filter(|arg| *arg != "--") {
        match arg.as_str() {
            "--dry-run" => dry = true,
            // Git takes an unambiguous start of an option.
            _ if arg.starts_with("--no-dr") => dry = false,
            "--repo" | "--push-option" | "--receive-pack" | "--exec" | "--recurse-submodules" => {
                args.next();
            }
            _ if arg.starts_with("--") => {}
            _ if arg.starts_with('-') => {
                let flags = arg[1..].split('o').next().unwrap_or_default();
                dry |= flags.contains('n');
                if flags.len() + 2 == arg.len() && arg.ends_with('o') {
                    args.next();
                }
            }
            _ => {}
        }
    }
    dry
}

/// `git push` that forces, deletes, or updates the default branch. A push of every branch or of
/// a wildcard counts as one to the default branch.
pub(super) fn git_push(words: &[String], git: Git) -> Option<&'static str> {
    let mut dir = None;
    let mut configured = false;
    let mut mirrored = false;
    let mut args = words[1..].iter();
    loop {
        let arg = args.next()?;
        if arg == "-C" {
            dir = args.next().map(String::as_str);
        } else if arg == "-c" || arg == "--config-env" {
            let setting = args.next().map_or("", String::as_str);
            configured |= routes_push(setting);
            mirrored |= mirrors(setting);
        } else if let Some(setting) = arg.strip_prefix("--config-env=") {
            configured |= routes_push(setting);
            mirrored |= mirrors(setting);
        } else if takes_value("git", arg) {
            args.next();
        } else if !arg.starts_with('-') {
            if arg != "push" {
                return None;
            }
            break;
        }
    }
    if dry_run(args.as_slice()) {
        return None;
    }
    let mut refspecs = Vec::new();
    let mut remote_given = false;
    let mut every = false;
    while let Some(arg) = args.next() {
        let arg = arg.as_str();
        match arg {
            "--mirror" | "--delete" | "--prune" => return Some("git-push-force"),
            _ if arg.starts_with("--force") => return Some("git-push-force"),
            "--all" | "--branches" => every = true,
            "--repo" => {
                remote_given = true;
                args.next();
            }
            _ if arg.starts_with("--repo=") => remote_given = true,
            "--push-option" | "--receive-pack" | "--exec" => {
                args.next();
            }
            _ if arg.starts_with("--") => {}
            _ if arg.starts_with('-') && arg.len() > 1 => {
                for (index, flag) in arg[1..].char_indices() {
                    match flag {
                        'f' | 'd' => return Some("git-push-force"),
                        'o' => {
                            // `-o value` or `-ovalue`: the rest of the word is the value.
                            if index == arg.len() - 2 {
                                args.next();
                            }
                            break;
                        }
                        _ => {}
                    }
                }
            }
            _ => refspecs.push(arg),
        }
    }
    let configured_mirror = || {
        git(dir, &["config", "--get-regexp", r"^remote\..*\.mirror$"])
            .is_some_and(|lines| lines.lines().any(|line| line.ends_with(" true")))
    };
    if mirrored || configured_mirror() {
        return Some("git-push-force");
    }
    let refspecs = if remote_given {
        &refspecs[..]
    } else {
        refspecs.get(1..).unwrap_or_default()
    };
    if refspecs
        .iter()
        .any(|spec| spec.starts_with('+') || spec.starts_with(':'))
    {
        return Some("git-push-force");
    }
    if configured || every || refspecs.iter().any(|spec| spec.contains('*')) {
        return Some("git-push-default");
    }
    let current = || git(dir, &["symbolic-ref", "--short", "HEAD"]);
    let targets: Vec<String> = if refspecs.is_empty() {
        // Git's config, such as `push.default=upstream`, may send it elsewhere than the branch.
        let destination = git(dir, &["rev-parse", "--abbrev-ref", "@{push}"])
            .and_then(|push| push.split_once('/').map(|(_, branch)| branch.to_owned()));
        destination.into_iter().chain(current()).collect()
    } else {
        refspecs
            .iter()
            .filter_map(|spec| {
                let target = spec.rsplit(':').next().unwrap_or(spec);
                let target = target.strip_prefix("refs/heads/").unwrap_or(target);
                match target {
                    "HEAD" | "@" => current(),
                    _ => Some(target.to_owned()),
                }
            })
            .collect()
    };
    targets
        .iter()
        .any(|target| is_default(git, dir, target))
        .then_some("git-push-default")
}

/// Whether a `-c` or `--config-env` setting can change where a push goes.
/// Whether a `-c` or `--config-env` setting makes a push mirror its remote, which force-updates and
/// deletes its branches.
fn mirrors(setting: &str) -> bool {
    let key = setting.split('=').next().unwrap_or_default();
    key.to_ascii_lowercase().starts_with("remote.") && key.to_ascii_lowercase().ends_with(".mirror")
}

fn routes_push(setting: &str) -> bool {
    let key = setting
        .split('=')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    key.starts_with("push.")
        || key.starts_with("branch.")
        || (key.starts_with("remote.") && (key.ends_with(".push") || key.ends_with(".pushurl")))
        || key == "remote.pushdefault"
}

/// Whether `branch` is `main`, `master` or the branch `origin/HEAD` names.
pub(super) fn is_default(git: Git, dir: Option<&str>, branch: &str) -> bool {
    if ["main", "master"].contains(&branch) {
        return true;
    }
    let origin = git(
        dir,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    );
    origin
        .as_deref()
        .and_then(|head| head.strip_prefix("origin/"))
        == Some(branch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::Guards;
    use crate::guard::tests::hit;

    #[test]
    fn news_holds_a_pull_request_a_push_and_a_step_end_and_not_a_read() {
        let held = |command: &str| holds_for_news("Bash", Some(command));
        assert!(held("gh pr create --title T --body B"));
        assert!(held("bash -c 'gh -R o/r pr create -f'"));
        assert!(held("git push -u origin priory/7"));
        assert!(held("git -C repo push"));
        assert!(!held("git push --dry-run origin priory/7"));
        assert!(!held("git push -n origin priory/7"));
        assert!(held("git push --dry-run --no-dry-run origin priory/7"));
        assert!(!held("gh pr create --help"));
        assert!(!held("gh pr view 7"));
        assert!(!held("git status"));
        assert!(holds_for_news("mcp__priory__result", None));
        assert!(holds_for_news("mcp__github__create_pull_request", None));
        assert!(!holds_for_news("mcp__priory__progress", None));
        assert!(!holds_for_news("Read", None));
    }

    #[test]
    fn git_push_is_guarded_on_the_default_branch_force_and_delete() {
        assert_eq!(hit("git push origin priory/1"), None);
        assert_eq!(hit("git push -u origin HEAD"), None);
        assert_eq!(
            hit("git push origin HEAD:main").as_deref(),
            Some("git-push-default")
        );
        assert_eq!(
            hit("git -C ../x push origin master").as_deref(),
            Some("git-push-default")
        );
        assert_eq!(
            hit("git push -fu origin priory/1").as_deref(),
            Some("git-push-force")
        );
        assert_eq!(
            hit("git push --force-with-lease").as_deref(),
            Some("git-push-force")
        );
        assert_eq!(
            hit("git push origin +priory/1").as_deref(),
            Some("git-push-force")
        );
        assert_eq!(
            hit("git push origin :old").as_deref(),
            Some("git-push-force")
        );
    }

    #[test]
    fn a_call_that_commits_moves_the_head_and_a_merge_alone_does_not() {
        assert!(moves_head("git commit -am fix && gh pr merge 12"));
        assert!(moves_head("git -C repo pull && gh pr merge 12"));
        assert!(!moves_head("gh pr merge 12"));
        assert!(!moves_head("git status && gh pr merge 12"));
    }

    #[test]
    fn a_push_naming_its_remote_by_option_or_pushing_every_branch_is_read() {
        assert_eq!(
            hit("git push --repo=origin main").as_deref(),
            Some("git-push-default")
        );
        assert_eq!(
            hit("git push --repo origin main").as_deref(),
            Some("git-push-default")
        );
        assert_eq!(
            hit("git push --all origin").as_deref(),
            Some("git-push-default")
        );
        assert_eq!(
            hit("git push origin 'refs/heads/*'").as_deref(),
            Some("git-push-default")
        );
    }

    #[test]
    fn help_a_dry_run_and_an_attached_push_option_are_not_denied() {
        for command in [
            "gh pr merge --help",
            "git push --dry-run origin main",
            "git push -n origin main",
            "git push -ofoo origin feature",
            "git push -o ci.skip origin feature",
        ] {
            assert_eq!(hit(command), None, "{command}");
        }
    }

    #[test]
    fn a_push_goes_where_git_config_sends_it() {
        let git = |_: Option<&str>, args: &[&str]| match args {
            ["symbolic-ref", "--short", "HEAD"] => Some("priory/1".to_owned()),
            ["rev-parse", "--abbrev-ref", "@{push}"] => Some("origin/main".to_owned()),
            _ => None,
        };
        let hits = Guards::default().hits("Bash", Some("git push"), &git, &|_| None);
        assert_eq!(hits[0].guard, "git-push-default");
        for command in [
            "git -c push.default=upstream push",
            "git -c remote.origin.push=HEAD:main push origin",
            "git --config-env=remote.origin.push=REFSPEC push origin",
            "git -c branch.priory/1.merge=refs/heads/main push",
        ] {
            assert_eq!(
                hit(command).as_deref(),
                Some("git-push-default"),
                "{command}"
            );
        }
        assert_eq!(hit("git -c user.name=x push"), None);
    }

    #[test]
    fn a_mirror_push_set_on_the_command_line_or_in_config_is_a_force_push() {
        assert_eq!(
            hit("git -c remote.origin.mirror=true push origin").as_deref(),
            Some("git-push-force")
        );
        let git = |_: Option<&str>, args: &[&str]| match args {
            ["config", "--get-regexp", ..] => Some("remote.origin.mirror true".to_owned()),
            _ => None,
        };
        let hits = Guards::default().hits("Bash", Some("git push origin"), &git, &|_| None);
        assert_eq!(hits[0].guard, "git-push-force");
    }
}
