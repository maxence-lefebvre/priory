use super::*;

/// Runs `phase` of a worktree's start, and times it for the metrics by how it ended.
pub(super) fn phased<T>(
    phase: &'static str,
    step: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let started = std::time::Instant::now();
    let done = step();
    let outcome = match &done {
        Ok(_) => "ok",
        Err(error) if timed_out(error) => "timeout",
        Err(_) => "error",
    };
    crate::ticks::timed_as(
        PHASE,
        &[("priory.phase", phase), ("outcome", outcome)],
        started.elapsed(),
    );
    done
}

/// The metric that times each phase of a worktree's start.
pub const PHASE: &str = "priory.worktree.phase.duration";

/// The commit `branch` points to, read from Priory's clone under `home` when `worktree` is gone, as
/// after a retirement or a sweep.
pub fn kept_head(home: &Path, worktree: &Path, branch: &str) -> Option<String> {
    if worktree.exists() {
        return head(worktree, branch);
    }
    let repo = worktree
        .parent()?
        .strip_prefix(home.join("worktrees"))
        .ok()?;
    head(&home.join("repos").join(repo), branch)
}

/// The commit `branch` points to, as `kept_head` reads it, else the commit Priory's clone last
/// pushed origin's `branch` to or fetched it at. A task's adopted pull request may come from a
/// branch it pushed to from its own, with no local branch of that name.
pub fn kept_tip(home: &Path, worktree: &Path, branch: &str) -> Option<String> {
    kept_head(home, worktree, branch).or_else(|| {
        let dir = if worktree.exists() {
            worktree.to_owned()
        } else {
            let repo = worktree
                .parent()?
                .strip_prefix(home.join("worktrees"))
                .ok()?;
            home.join("repos").join(repo)
        };
        tracked(&dir, branch)
    })
}

/// The commit of origin's `branch` in the clone of `dir`, as it last pushed or fetched it.
pub(crate) fn tracked(dir: &Path, branch: &str) -> Option<String> {
    let commit = format!("refs/remotes/origin/{branch}^{{commit}}");
    run(git(dir).args(["rev-parse", "--verify", "--quiet", &commit]))
        .ok()
        .map(|head| head.trim().to_owned())
}

/// The commit Priory's clone under `home` last pushed `branch` to, or fetched it at, on origin:
/// its remote-tracking branch, as the worktree `worktree` of that clone shares it. A git that runs
/// past `loop_timeout` is an error.
pub fn pushed_head(home: &Path, worktree: &Path, branch: &str) -> Result<Option<String>, String> {
    let Some(repo) = worktree
        .parent()
        .and_then(|parent| parent.strip_prefix(home.join("worktrees")).ok())
    else {
        return Ok(None);
    };
    let commit = format!("refs/remotes/origin/{branch}^{{commit}}");
    match soon(git(&home.join("repos").join(repo)).args([
        "rev-parse",
        "--verify",
        "--quiet",
        &commit,
    ])) {
        Ok(head) => Ok(Some(head.trim().to_owned())),
        Err(error) if timed_out(&error) => Err(error),
        Err(_) => Ok(None),
    }
}

/// `worktree`, or Priory's clone of its repository under `home` when it is gone.
fn repository(home: &Path, worktree: &Path) -> Result<PathBuf, String> {
    if worktree.exists() {
        return Ok(worktree.to_path_buf());
    }
    worktree
        .parent()
        .and_then(|parent| parent.strip_prefix(home.join("worktrees")).ok())
        .map(|repo| home.join("repos").join(repo))
        .ok_or_else(|| format!("{} is gone", worktree.display()))
}

/// The branches a task stacks on its own, `own`, named after it: `priory/7-api` for `priory/7`.
pub fn stacked(home: &Path, worktree: &Path, own: &str) -> Result<Vec<String>, String> {
    let dir = repository(home, worktree)?;
    let named = format!("refs/heads/{own}-*");
    let found = run(git(&dir).args(["for-each-ref", "--format=%(refname:strip=2)", &named]))?;
    Ok(found.lines().map(str::to_owned).collect())
}

/// The ones of `branches` that origin has, or why another task could not take over all the work of
/// `worktree` from origin: a changed or untracked file, a commit of the checkout or of a branch that
/// no branch of origin reaches, or a branch that is gone. Read from Priory's clone under `home` when
/// the worktree is gone.
pub fn unpushed(home: &Path, worktree: &Path, branches: &[String]) -> Result<Vec<String>, String> {
    let live = worktree.exists();
    let dir = repository(home, worktree)?;
    let mut heads = Vec::new();
    if live {
        let status = run(git(&dir).args(["status", "--porcelain=v1", "--untracked-files=all"]))?;
        let changed = changes(&status);
        if !changed.is_empty() {
            return Err(format!(
                "the worktree has {changed}: commit and push them first, since the other task takes over only what is pushed"
            ));
        }
    }
    let mut pushed = Vec::new();
    for branch in branches {
        let reference = format!("refs/remotes/origin/{branch}^{{commit}}");
        let on_origin =
            run(git(&dir).args(["rev-parse", "--verify", "--quiet", &reference])).is_ok();
        if on_origin {
            pushed.push(branch.clone());
        }
        match head(&dir, branch) {
            Some(head) => heads.push((format!("branch {branch}"), head)),
            None if !on_origin => {
                return Err(format!(
                    "branch {branch} is gone, here and on origin: push its work first, since the other task takes over only what is pushed"
                ));
            }
            None => {}
        }
    }
    if live {
        heads.extend(checked_out(&dir).map(|head| ("the checkout".to_owned(), head)));
    }
    for (name, head) in heads {
        let missing = run(git(&dir).args([
            "rev-list",
            "--max-count=1",
            &head,
            "--not",
            "--remotes=origin",
        ]))?;
        if !missing.trim().is_empty() {
            return Err(format!(
                "{name} has commits origin lacks: push it first, or delete what you abandoned, since the other task takes over only what is pushed"
            ));
        }
    }
    Ok(pushed)
}

/// The files `branch` changes against the default branch, read as `kept_head` reads, or `None`
/// when git cannot say.
pub fn changed_files(home: &Path, worktree: &Path, branch: &str) -> Option<Vec<String>> {
    let dir = if worktree.exists() {
        worktree.to_path_buf()
    } else {
        let repo = worktree
            .parent()?
            .strip_prefix(home.join("worktrees"))
            .ok()?;
        home.join("repos").join(repo)
    };
    let range = format!("origin/HEAD...refs/heads/{branch}");
    run(git(&dir).args(["diff", "--name-only", "-z", &range]))
        .ok()
        .map(|names| {
            names
                .split('\0')
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect()
        })
}

/// The commit `branch` points to in the repository of `worktree`.
pub fn head(worktree: &Path, branch: &str) -> Option<String> {
    let commit = format!("refs/heads/{branch}^{{commit}}");
    run(git(worktree).args(["rev-parse", "--verify", "--quiet", &commit]))
        .ok()
        .map(|head| head.trim().to_owned())
}

/// The commit checked out in `dir`, or `None` outside git or before any commit.
pub fn checked_out(dir: &Path) -> Option<String> {
    run(git(dir).args(["rev-parse", "--verify", "--quiet", "HEAD"]))
        .ok()
        .map(|head| head.trim().to_owned())
}

/// The last commit that changed the files under `dir`, or `None` outside git or before any commit.
pub fn revision(dir: &Path) -> Option<String> {
    run(git(dir).args(["log", "-1", "--format=%H", "--", "."]))
        .ok()
        .map(|commit| commit.trim().to_owned())
        .filter(|commit| !commit.is_empty())
}

/// The URL of an open pull request of `repo` that covers issue `term` as `covers` reads it, if one
/// does. GitHub's search for the quoted term finds the candidates by
/// title and body, since it splits a bare `ENG-6` into `ENG` and `6`; the branches come from the
/// 200 newest open ones. Both reads share the daemon loop's timeout.
pub fn pull_request_naming(repo: &str, term: &str) -> Result<Option<String>, String> {
    as_one(|| naming(repo, term))
}

fn naming(repo: &str, term: &str) -> Result<Option<String>, String> {
    let list = |extra: &[&str]| -> Result<Vec<serde_json::Value>, String> {
        let open = soon(
            Command::new("gh")
                .args(["pr", "list", "-R", repo, "--state", "open"])
                .args(extra),
        )?;
        serde_json::from_str(&open).map_err(|error| format!("gh pr list printed {open:?}: {error}"))
    };
    let url = |pull: &serde_json::Value| match pull["url"].as_str() {
        Some(url) => url.to_owned(),
        None => format!("{repo}#{}", pull["number"]),
    };
    let named = |pull: &&serde_json::Value| {
        let field = |name: &str| pull[name].as_str().unwrap_or_default();
        covers(field("title"), field("body"), field("headRefName"), term)
    };
    let fields = "number,url,title,body,headRefName";
    let phrase = format!("\"{term}\"");
    let searched = list(&["--search", &phrase, "--json", fields, "--limit", "20"])?;
    if let Some(pull) = searched.iter().find(named) {
        return Ok(Some(url(pull)));
    }
    let branches = list(&["--json", "number,url,headRefName", "--limit", "200"])?;
    Ok(branches.iter().find(named).map(url))
}

/// The closing keywords of GitHub and of Linear's GitHub integration, which adds the `-ing` forms,
/// `complete`, `implement` and `linear issue`.
const CLOSING: [&str; 20] = [
    "close",
    "closes",
    "closed",
    "closing",
    "fix",
    "fixes",
    "fixed",
    "fixing",
    "resolve",
    "resolves",
    "resolved",
    "resolving",
    "complete",
    "completes",
    "completed",
    "completing",
    "implement",
    "implements",
    "implemented",
    "implementing",
];

/// Whether a pull request with `title`, `body` and head `branch` covers issue `id`: its title or
/// branch names it, or its body closes it. A body that only mentions it does not.
pub(super) fn covers(title: &str, body: &str, branch: &str, id: &str) -> bool {
    names_id(title, id) || names_id(branch, id) || closes(&tokens(&unlink(body)), id)
}

#[derive(PartialEq)]
enum Token {
    Word(String),
    Colon,
    Stop,
    Line,
}

/// Whether `tokens` close `id`: a closing keyword, or a `Linear:` or `Issue:` label that starts a
/// line, then a list of ids that holds it, as in `Fixes ENG-5, ENG-6 and ENG-7`. The list ends at
/// another word or a sentence's end, and at the line's end unless a colon starts it.
fn closes(tokens: &[Token], id: &str) -> bool {
    let word = |at: usize| match tokens.get(at) {
        Some(Token::Word(word)) => word.as_str(),
        _ => "",
    };
    (0..tokens.len()).any(|at| {
        let line_starts = at == 0 || tokens[at - 1] == Token::Line;
        let mut first = match word(at) {
            "linear" | "issue" if line_starts && tokens.get(at + 1) == Some(&Token::Colon) => {
                at + 1
            }
            "linear" if word(at + 1) == "issue" => at + 2,
            keyword if CLOSING.contains(&keyword) && word(at + 1) == "issue" => at + 2,
            keyword if CLOSING.contains(&keyword) => at + 1,
            _ => return false,
        };
        let colon = tokens.get(first) == Some(&Token::Colon);
        first += usize::from(colon);
        for token in &tokens[first..] {
            match token {
                Token::Line if colon => {}
                Token::Colon => {}
                Token::Word(word) if word == "and" || is_id(word) => {
                    if word.eq_ignore_ascii_case(id) {
                        return true;
                    }
                }
                _ => return false,
            }
        }
        false
    })
}

/// `text` as lowercase words of letters, digits and inner `-`, with the colons, sentence ends and
/// line breaks between them. Any other character only separates words.
fn tokens(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    let end = |word: &mut String, tokens: &mut Vec<Token>| {
        let trimmed = word.trim_matches('-');
        if !trimmed.is_empty() {
            tokens.push(Token::Word(trimmed.to_lowercase()));
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_alphanumeric() || c == '-' {
            word.push(c);
            continue;
        }
        end(&mut word, &mut tokens);
        match c {
            ':' => tokens.push(Token::Colon),
            '.' | '!' | '?' | ';' => tokens.push(Token::Stop),
            '\n' => tokens.push(Token::Line),
            _ => {}
        }
    }
    end(&mut word, &mut tokens);
    tokens
}

/// `text` with each markdown link as its Linear issue id, or else its text, and each bare link as
/// its Linear issue id, or else `link`. A link's slug after the id does not count.
fn unlink(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let link = rest[open + 1..]
            .split_once("](")
            .and_then(|(label, after)| {
                let (url, after) = after.split_once(')')?;
                (!label.contains(['[', ']', '\n'])).then_some((label, url, after))
            });
        let Some((label, url, after)) = link else {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
            continue;
        };
        out.push_str(&rest[..open]);
        out.push_str(linear_id(url).unwrap_or(label));
        rest = after;
    }
    out.push_str(rest);
    out.split_inclusive(char::is_whitespace)
        .map(unlink_bare)
        .collect()
}

/// `word` with the link in it, if any, as its Linear issue id, or else `link`.
fn unlink_bare(word: &str) -> String {
    let Some(start) = word.find("http").filter(|_| word.contains("://")) else {
        return word.to_owned();
    };
    let length = word[start..]
        .find(|c: char| c.is_whitespace() || "<>()[]\"'`".contains(c))
        .unwrap_or(word.len() - start);
    let url = word[start..start + length].trim_end_matches(['.', ',', ';', ':', '!', '?']);
    let id = linear_id(url).unwrap_or("link");
    format!("{}{id}{}", &word[..start], &word[start + url.len()..])
}

/// Whether `word` is an issue id such as `ENG-6`.
fn is_id(word: &str) -> bool {
    word.split_once('-').is_some_and(|(team, number)| {
        team.starts_with(|c: char| c.is_alphabetic())
            && team.chars().all(char::is_alphanumeric)
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
    })
}

/// The id of a Linear issue link: `https://linear.app/team/issue/ENG-6/login` gives `ENG-6`.
fn linear_id(url: &str) -> Option<&str> {
    let path = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?
        .strip_prefix("linear.app/")?;
    let mut segments = path.split(['/', '?', '#']);
    segments.find(|segment| *segment == "issue")?;
    segments.next().filter(|id| is_id(id))
}

/// Whether `text` names `id`, ignoring case: an occurrence with the start, the end or a character
/// other than a letter or digit on each side. `abc-1` names `max/abc-1-fix`, not `abc-12`.
pub(super) fn names_id(text: &str, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    let (text, id) = (text.to_lowercase(), id.to_lowercase());
    let apart = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    text.match_indices(&id).any(|(at, _)| {
        apart(text[..at].chars().next_back()) && apart(text[at + id.len()..].chars().next())
    })
}

/// Pushes `commit` to `branch` on the origin of `worktree`, then returns the open pull request from
/// `branch` and its base: the one `gh pr list` finds, which must be on `base` when given, else one
/// it creates on `base`, or on the default branch with no `base`.
pub fn open_pull_request(
    worktree: &Path,
    repo: &str,
    branch: &str,
    commit: &str,
    base: Option<&str>,
    title: &str,
    body: &str,
) -> Result<(u64, String), String> {
    let target = format!("{commit}:refs/heads/{branch}");
    run(git(worktree).args(["push", "--quiet", "origin", &target]))?;
    let open = run(Command::new("gh").args([
        "pr",
        "list",
        "-R",
        repo,
        "--head",
        branch,
        "--state",
        "open",
        "--json",
        "number,baseRefName",
    ]))?;
    let open: Vec<serde_json::Value> = serde_json::from_str(&open)
        .map_err(|error| format!("gh pr list printed {open:?}: {error}"))?;
    if let Some(pull) = open.first()
        && let (Some(number), Some(found)) = (pull["number"].as_u64(), pull["baseRefName"].as_str())
    {
        if let Some(base) = base.filter(|base| *base != found) {
            return Err(format!(
                "pull request #{number} from {branch} is based on {found}, not {base}"
            ));
        }
        return Ok((number, found.to_owned()));
    }
    let base = match base {
        Some(base) => base.to_owned(),
        None => default_branch(worktree)?,
    };
    let url = run(Command::new("gh").args([
        "pr", "create", "-R", repo, "--base", &base, "--head", branch, "--title", title, "--body",
        body,
    ]))?;
    url.trim()
        .rsplit('/')
        .next()
        .and_then(|number| number.parse().ok())
        .map(|number| (number, base))
        .ok_or_else(|| format!("gh pr create printed {url:?}, not a pull request URL"))
}

/// The default branch of `origin`, in the repository of `worktree`.
pub fn default_branch(worktree: &Path) -> Result<String, String> {
    Ok(
        run(git(worktree).args(["rev-parse", "--abbrev-ref", "origin/HEAD"]))?
            .trim()
            .trim_start_matches("origin/")
            .to_owned(),
    )
}

/// Whether commit `below` is `commit` or one of its ancestors, in the repository of `worktree`. A
/// git that runs past `loop_timeout` is an error, which is not a no.
pub fn is_ancestor(worktree: &Path, below: &str, commit: &str) -> Result<bool, String> {
    match soon(git(worktree).args(["merge-base", "--is-ancestor", below, commit])) {
        Ok(_) => Ok(true),
        Err(error) if timed_out(&error) => Err(error),
        Err(_) => Ok(false),
    }
}

/// As `is_ancestor`, with an error when git could not tell.
pub(crate) fn descends(worktree: &Path, below: &str, commit: &str) -> Result<bool, String> {
    let mut command = git(worktree);
    command.args(["merge-base", "--is-ancestor", below, commit]);
    let output = fed_within(&mut command, None, command_timeout())
        .map_err(|error| format!("{command:?}: {error}"))?
        .ok_or_else(|| format!("{command:?}: timed out"))?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// The origin branches, as last pushed or fetched, that hold every commit of the local branch
/// `branch` of `worktree`'s clone, or the other way round. A branch already in the trunk has none.
/// `None` when git cannot say.
pub fn in_line(home: &Path, worktree: &Path, branch: &str) -> Option<Vec<String>> {
    let repo = worktree
        .parent()?
        .strip_prefix(home.join("worktrees"))
        .ok()?;
    let clone = home.join("repos").join(repo);
    let head = kept_head(home, worktree, branch)?;
    if is_ancestor(&clone, &head, "origin/HEAD").ok()? {
        return Some(Vec::new());
    }
    let refs = |filter: &[&str]| {
        run(git(&clone)
            .args(["for-each-ref", "--format=%(refname:lstrip=3)"])
            .args(filter)
            .arg("refs/remotes/origin"))
        .ok()
    };
    let ahead = refs(&["--contains", &head])?;
    let behind = refs(&["--merged", &head, "--no-merged", "origin/HEAD"])?;
    Some(
        ahead
            .lines()
            .chain(behind.lines())
            .map(str::to_owned)
            .collect(),
    )
}

/// The open pull requests of `repo` that `author` opened, or every open one without an author,
/// each with its `number`, `title`, `url`, `headRefName` and `isCrossRepository`.
pub fn open_pull_requests(
    repo: &str,
    author: Option<&str>,
) -> Result<Vec<serde_json::Value>, String> {
    let mut command = Command::new("gh");
    command.args([
        "pr",
        "list",
        "-R",
        repo,
        "--state",
        "open",
        "--limit",
        "1000",
        "--json",
        "number,title,url,headRefName,isCrossRepository",
    ]);
    if let Some(author) = author {
        command.args(["--author", author]);
    }
    let open = run(&mut command)?;
    serde_json::from_str(&open).map_err(|error| format!("gh pr list printed {open:?}: {error}"))
}

/// The state of pull request `number` on `repo`: OPEN, CLOSED or MERGED.
pub fn pull_request_state(repo: &str, number: u64) -> Result<String, String> {
    let number = number.to_string();
    run(Command::new("gh").args([
        "pr", "view", &number, "-R", repo, "--json", "state", "--jq", ".state",
    ]))
    .map(|state| state.trim().to_owned())
}

/// The head of pull request `number` on `repo`, how many of its check runs have not completed,
/// and their names, giving up after `timeout`. One `gh` call.
pub fn pull_request_head(
    repo: &str,
    number: u64,
    timeout: Duration,
) -> Result<(String, u64, Vec<String>), String> {
    let number = number.to_string();
    let mut command = Command::new("gh");
    command.args([
        "pr",
        "view",
        &number,
        "-R",
        repo,
        "--json",
        "headRefOid,statusCheckRollup",
        "--jq",
        r#". as $pr | [($pr.statusCheckRollup // [])[] | select((.status // "COMPLETED") != "COMPLETED") | (.name // .context // "")] as $running | [$pr.headRefOid + " " + ($running | length | tostring)] + $running | join("\n")"#,
    ]);
    let out = fed_raw_within(&mut command, None, timeout)?;
    head_and_running(&String::from_utf8_lossy(&out))
        .map_err(|error| format!("gh pr view {number} -R {repo} {error}"))
}

/// The head, the count of running checks and their names, from what `pull_request_head`'s query
/// prints: `<sha> <count>` on the first line, then one name per line.
fn head_and_running(out: &str) -> Result<(String, u64, Vec<String>), String> {
    let mut lines = out.lines();
    let mut words = lines.next().unwrap_or_default().split_whitespace();
    let head = words.next().unwrap_or_default().to_owned();
    if head.len() != 40 || !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("printed no head: {head:?}"));
    }
    let running = match words.next() {
        None => 0,
        Some(count) => count
            .parse()
            .map_err(|_| format!("printed no count of running checks: {count:?}"))?,
    };
    let names = lines
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    Ok((head, running, names))
}

/// The workflows of the Actions runs at `sha` on `repo` that have not completed, as
/// `workflow:<id>:<event>`, giving up after `timeout`. One `gh` call, of the first 100 runs.
pub fn running_workflows(repo: &str, sha: &str, timeout: Duration) -> Result<Vec<String>, String> {
    let path = format!("repos/{repo}/actions/runs?head_sha={sha}&per_page=100");
    let mut command = Command::new("gh");
    command.args([
        "api",
        &path,
        "--jq",
        r#".workflow_runs[] | select(.status != "completed") | "workflow:\(.workflow_id):\(.event)""#,
    ]);
    let out = fed_raw_within(&mut command, None, timeout)
        .map_err(|error| format!("gh api {path} {error}"))?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The base branch of pull request `number` on `repo`, giving up after `timeout`.
pub fn pull_request_base(repo: &str, number: u64, timeout: Duration) -> Result<String, String> {
    let number = number.to_string();
    let mut command = Command::new("gh");
    command.args([
        "pr",
        "view",
        &number,
        "-R",
        repo,
        "--json",
        "baseRefName",
        "--jq",
        ".baseRefName",
    ]);
    let out = fed_raw_within(&mut command, None, timeout)?;
    let base = String::from_utf8_lossy(&out).trim().to_owned();
    if base.is_empty() {
        return Err(format!("gh pr view {number} -R {repo} printed no base"));
    }
    Ok(base)
}

/// The line that marks a comment an agent wrote, since agents post as the person's `gh` login.
pub const AGENT_COMMENT: &str = "<!-- agent-comment -->";

/// Writes `body` as a new comment on pull request `number` of `repo`, marked as an agent's, and
/// returns its URL.
pub fn comment_on_pull_request(repo: &str, number: u64, body: &str) -> Result<String, String> {
    let number = number.to_string();
    let body = format!("{body}\n\n{AGENT_COMMENT}\n");
    fed(
        Command::new("gh").args(["pr", "comment", &number, "-R", repo, "--body-file", "-"]),
        Some(body.into_bytes()),
    )
    .map(|url| url.trim().to_owned())
}

/// The start of the line that marks a review Priory copied to GitHub, which ends with its call id.
pub const REVIEW_MARK: &str = "<!-- priory-review:";

/// Why posting a review did not end in a review.
#[derive(Debug)]
pub enum PostFailed {
    /// GitHub may have taken it: the post ran past its time, or its answer says nothing sure.
    Unsure(String),
    /// GitHub refused it. `lines` is true when it refused a comment's line, as `422` does.
    Refused { why: String, lines: bool },
}

/// Posts `review`, the JSON body of GitHub's "create a review" call, on pull request `number` of
/// `repo`, giving up after `loop_timeout`, and returns GitHub's reply. The body goes on stdin.
pub fn post_review(repo: &str, number: u64, review: &[u8]) -> Result<String, PostFailed> {
    let mut command = Command::new("gh");
    command.args([
        "api",
        &format!("repos/{repo}/pulls/{number}/reviews"),
        "--method",
        "POST",
        "--input",
        "-",
    ]);
    ends_with_its_thread(&mut command);
    let posted = fed_raw_within(&mut command, Some(review.to_vec()), loop_timeout());
    posted
        .map(|out| String::from_utf8_lossy(&out).into_owned())
        .map_err(|why| match why.find("(HTTP 4") {
            Some(at) => PostFailed::Refused {
                lines: why[at..].starts_with("(HTTP 422"),
                why,
            },
            None => PostFailed::Unsure(why),
        })
}

/// Makes `command` end when the thread that starts it ends, as when the daemon crashes: it runs in
/// a process group of its own, so nothing else would end it, and a post that GitHub took after the
/// daemon that started it stopped would be posted again by the next. Linux only: elsewhere, the
/// next try waits past the post's limit.
fn ends_with_its_thread(command: &mut Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        let parent = std::process::id() as libc::pid_t;
        // SAFETY: between fork and exec, the closure calls only `prctl`, `getppid` and `_exit`,
        // which are async-signal-safe, and allocates nothing.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // The daemon died between the fork and the `prctl`.
                if libc::getppid() != parent {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = command;
}

/// Sets the commit status `context` of commit `sha` of `repo` to `state`, with `description`.
pub fn set_commit_status(
    repo: &str,
    sha: &str,
    state: &str,
    context: &str,
    description: &str,
) -> Result<(), String> {
    run(Command::new("gh").args([
        "api",
        &format!("repos/{repo}/statuses/{sha}"),
        "--method",
        "POST",
        "-f",
        &format!("state={state}"),
        "-f",
        &format!("context={context}"),
        "-f",
        &format!("description={description}"),
    ]))
    .map(drop)
}

/// Opens an issue on `repo` and returns its number. `mark`, a unique line the body ends with, finds
/// the issue that an earlier attempt opened before a crash, in any state, so none opens twice.
pub fn open_issue(repo: &str, title: &str, body: &str, mark: &str) -> Result<u64, String> {
    let found = run(Command::new("gh").args([
        "issue",
        "list",
        "-R",
        repo,
        "--state",
        "all",
        "--search",
        &format!("\"{mark}\" in:body"),
        "--json",
        "number,body",
    ]))?;
    let found: Vec<serde_json::Value> = serde_json::from_str(&found)
        .map_err(|error| format!("gh issue list printed {found:?}: {error}"))?;
    if let Some(number) = found
        .iter()
        .find(|issue| {
            issue["body"]
                .as_str()
                .is_some_and(|text| text.contains(mark))
        })
        .and_then(|issue| issue["number"].as_u64())
    {
        return Ok(number);
    }
    let body = format!("{body}\n\n{mark}");
    let url = run(Command::new("gh").args([
        "issue", "create", "-R", repo, "--title", title, "--body", &body,
    ]))?;
    url.trim()
        .rsplit('/')
        .next()
        .and_then(|number| number.parse().ok())
        .ok_or_else(|| format!("gh issue create printed {url:?}, not an issue URL"))
}

#[cfg(test)]
mod tests {
    use super::head_and_running;

    #[test]
    fn a_head_read_names_the_checks_that_still_run() {
        let sha = "abc0000000000000000000000000000000000000";
        assert_eq!(
            head_and_running(&format!("{sha} 2\ntest (ubuntu)\nlint\n")),
            Ok((
                sha.to_owned(),
                2,
                vec!["test (ubuntu)".to_owned(), "lint".to_owned()]
            ))
        );
        assert_eq!(head_and_running(sha), Ok((sha.to_owned(), 0, Vec::new())));
        assert!(head_and_running("gh: HTTP 502").is_err());
    }
}
