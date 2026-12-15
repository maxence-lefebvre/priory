use super::*;

/// Pushes each branch of the task's stack, bottom first, and opens or reuses its pull request on
/// the one below, titled and described by its latest result. The top branch is the task's own, at
/// `commit`, which its approval covers; each lower one must be below it.
pub(super) fn open_pr(
    db: &Connection,
    factory: &Factory,
    due: &state::Due,
    commit: Option<&str>,
) -> Result<Done, Error> {
    let described = state::last_result(db, due.task)?;
    let repo = repo_of(factory, &due.trigger, due.repo.as_deref());
    let opened = match (repo, due.worktree.as_deref().zip(commit), described) {
        (None, ..) => Err(format!("task {} names no repo", due.task)),
        (_, None, _) => Err("the task's branch has no commit yet".to_owned()),
        (.., None) => Err("no result describes the pull request".to_owned()),
        (
            Some(repo),
            Some((worktree, commit)),
            Some(state::Described {
                summary,
                evidence,
                branches,
            }),
        ) => {
            let own = due
                .branch
                .as_deref()
                .expect("a commit comes from the branch");
            if let Some((merged, opened_at)) = merged_pull_request(db, due.task, own)? {
                return Ok(match opened_at.as_deref() == Some(commit) {
                    true => Done {
                        status: "opened",
                        pull_request: None,
                        commit: Some(commit.to_owned()),
                        error: None,
                        stdout: None,
                        stack: Vec::new(),
                    },
                    false => failed(format!(
                        "{merged} from {own} merged: make the change in a new pull request from the default branch"
                    )),
                });
            }
            let branches = branches.unwrap_or_else(|| vec![own.to_owned()]);
            let cap = factory.workflows[&due.workflow].value.max_prs;
            if let Some(cap) = cap.filter(|cap| branches.len() > cap.get()) {
                return Ok(failed(format!(
                    "the stack has {} branches, past max_prs = {cap} of workflow {}",
                    branches.len(),
                    due.workflow
                )));
            }
            let (title, body) = titled(&summary, evidence.as_deref());
            let body = with_evidence(db, factory, due.task, body)?;
            let base = base_branch(db, due.task)?;
            let stack = Stack {
                branches: &branches,
                base: base.as_deref(),
            };
            let worktree = Path::new(worktree);
            factory
                .private()
                .map_or(Ok(()), |private| {
                    crate::private::screen_stack(
                        private, worktree, repo, commit, stack.base, title, &body,
                    )
                })
                .and_then(|()| open_stack(worktree, repo, &stack, commit, title, &body))
        }
    };
    Ok(match opened {
        Ok(stack) => Done {
            status: "opened",
            pull_request: stack.last().map(|pull| pull.resource.clone()),
            commit: commit.map(str::to_owned),
            error: None,
            stdout: None,
            stack,
        },
        Err(error) => failed(error),
    })
}

/// The merged pull request of `task` from `branch`, and the commit `open-pr` opened it at: a reopen
/// after its merge may reply on it, but never push to its branch or open it again.
fn merged_pull_request(
    db: &Connection,
    task: i64,
    branch: &str,
) -> rusqlite::Result<Option<(String, Option<String>)>> {
    db.query_row(
        "SELECT resource, (SELECT commit_sha FROM actions WHERE task = ?1
           AND pull_request = pull_requests.resource AND status = 'opened' ORDER BY id DESC LIMIT 1)
         FROM pull_requests WHERE task = ?1 AND branch = ?2 AND state = 'merged'
         ORDER BY rowid DESC LIMIT 1",
        rusqlite::params![task, branch],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// The title and body of the pull request or issue a result describes: the first line of its
/// summary, then the summary and its evidence.
fn titled<'s>(summary: &'s str, evidence: Option<&str>) -> (&'s str, String) {
    let title = summary.lines().next().unwrap_or_default();
    let body = match evidence {
        Some(evidence) => format!("{summary}\n\n{evidence}"),
        None => summary.to_owned(),
    };
    (title, body)
}

/// `body` with the task's Evidence section after it, when the task has items to list.
fn with_evidence(
    db: &Connection,
    factory: &Factory,
    task: i64,
    body: String,
) -> Result<String, Error> {
    let url = factory.serve().and_then(|serve| serve.url.as_deref());
    Ok(match crate::evidence::section(db, task, url)? {
        Some(section) => format!("{body}\n\n{section}"),
        None => body,
    })
}

/// What the irreversible code step `step` of a staged task would do, without doing it: the pull
/// requests or issue it would open with their title and body, or the command it would run.
pub(super) fn preview(
    db: &Connection,
    factory: &Factory,
    due: &state::Due,
    step: &factory::Step,
    commit: Option<&str>,
) -> Result<String, Error> {
    let action = step.action.as_deref().unwrap_or_default();
    let repo = repo_of(factory, &due.trigger, due.repo.as_deref());
    let described = state::last_result(db, due.task)?;
    let text = match (action, repo, described) {
        ("run", ..) => format!("would run: {}", step.run.as_deref().unwrap_or_default()),
        ("open-pr" | "open-issue", None, _) => {
            format!("would fail: task {} names no repo", due.task)
        }
        ("open-pr" | "open-issue", _, None) => {
            "would fail: no result describes what it opens".to_owned()
        }
        ("open-pr" | "open-issue", Some(repo), Some(described)) => {
            let (title, body) = titled(&described.summary, described.evidence.as_deref());
            let body = match action {
                "open-pr" => with_evidence(db, factory, due.task, body)?,
                _ => body,
            };
            let mut lines = Vec::new();
            if action == "open-issue" {
                lines.push(format!("would open an issue on {repo}"));
            } else {
                let own = due.branch.clone().unwrap_or_default();
                let branches = described.branches.unwrap_or_else(|| vec![own]);
                let mut below = match base_branch(db, due.task)? {
                    Some(base) => base,
                    None => due
                        .worktree
                        .as_deref()
                        .and_then(|worktree| runtime::default_branch(Path::new(worktree)).ok())
                        .unwrap_or_else(|| "the default branch".to_owned()),
                };
                for branch in branches {
                    lines.push(format!(
                        "would open a pull request on {repo} from {branch} into {below}"
                    ));
                    below = branch;
                }
                lines.push(format!("at: {}", commit.unwrap_or("no commit yet")));
            }
            lines.push(format!("title: {title}"));
            lines.push(format!("body:\n{body}"));
            lines.join("\n")
        }
        (other, ..) => format!("would run the {other} action"),
    };
    Ok(text)
}

pub(crate) fn failed(error: String) -> Done {
    Done {
        status: "failed",
        pull_request: None,
        commit: None,
        error: Some(error),
        stdout: None,
        stack: Vec::new(),
    }
}

/// The branches of a task's stack, bottom first, and the branch its bottom one is based on, when
/// not the default one.
struct Stack<'a> {
    branches: &'a [String],
    base: Option<&'a str>,
}

/// Opens the pull request of each of the stack's branches, bottom first, each on the one below.
fn open_stack(
    worktree: &Path,
    repo: &str,
    stack: &Stack,
    commit: &str,
    title: &str,
    body: &str,
) -> Result<Vec<tools::Stacked>, String> {
    let branches = stack.branches;
    let mut opened: Vec<tools::Stacked> = Vec::new();
    for (at, branch) in branches.iter().enumerate() {
        let head = match at + 1 == branches.len() {
            true => commit.to_owned(),
            false => {
                let above = || format!("branch {branch} is not below the approved commit {commit}");
                let head = runtime::head(worktree, branch).ok_or_else(above)?;
                if !runtime::is_ancestor(worktree, &head, commit)? {
                    return Err(above());
                }
                head
            }
        };
        let title = match branches.len() {
            1 => title.to_owned(),
            count => format!("{title} ({} of {count})", at + 1),
        };
        let below = opened
            .last()
            .map(|pull| pull.branch.as_str())
            .or(stack.base);
        let (number, base) =
            runtime::open_pull_request(worktree, repo, branch, &head, below, &title, body)?;
        opened.push(tools::Stacked {
            resource: route::pull_request(repo, number),
            branch: branch.clone(),
            base,
        });
    }
    Ok(opened)
}

/// Opens an issue on the task's repository, titled and described by its latest result.
pub(super) fn open_issue(
    db: &Connection,
    factory: &Factory,
    due: &state::Due,
) -> Result<Done, Error> {
    let opened = match (
        repo_of(factory, &due.trigger, due.repo.as_deref()),
        state::last_result(db, due.task)?,
    ) {
        (None, _) => Err(format!("task {} names no repo", due.task)),
        (_, None) => Err("no result describes the issue".to_owned()),
        (
            Some(repo),
            Some(state::Described {
                summary, evidence, ..
            }),
        ) => {
            let (title, body) = titled(&summary, evidence.as_deref());
            let source: String = db.query_row(
                "SELECT source FROM tasks WHERE id = ?1",
                [due.task],
                |row| row.get(0),
            )?;
            let mark = format!("Filed by Priory for event {source}.");
            runtime::open_issue(repo, title, &body, &mark)
        }
    };
    Ok(match opened {
        Ok(_) => Done {
            status: "opened",
            pull_request: None,
            commit: None,
            error: None,
            stdout: None,
            stack: Vec::new(),
        },
        Err(error) => failed(error),
    })
}
