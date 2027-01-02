//! The bubblewrap jail a sandboxed workflow's run starts its harness in. Every path is bound at the
//! same path inside as outside, so a path a hook sends, a path a person trusted and a path the sweep
//! reads in `/proc` mean the same file on both sides.

use crate::runtime::{Harness, Launch, Own, fed_within, git, one_line, run, socket_path};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// A sandbox of `factory.toml`, with its paths as written.
#[derive(Debug, Clone, Default)]
pub struct Jail {
    /// Paths bound read-only, each absolute or under `~/`.
    pub read: Vec<String>,
    /// Paths bound read-write, each absolute or under `~/`.
    pub write: Vec<String>,
    /// The daemon's variables the run keeps, by name.
    pub env: Vec<String>,
    /// The hosts the run reaches through the proxy, as `priory check` read them. None shares the
    /// host's network.
    pub network: Option<Vec<String>>,
}

/// The file name of the proxy's socket in a run's own socket folder.
pub const PROXY_SOCKET: &str = "proxy.sock";

/// Folders the jail replaces with empty ones: the person's homes and the shared temporary folders.
const HIDDEN: [&str; 4] = ["/home", "/root", "/tmp", "/run/user"];

/// Folders where the host's services keep their sockets, which a jail with a network list replaces
/// with empty ones: a read-only bind does not stop a connect, and a network namespace isolates only
/// abstract sockets.
const SERVICES: [&str; 4] = ["/run", "/var/run", "/var/tmp", "/nix/var/nix/daemon-socket"];

/// What a NixOS host runs its programs from under `/run`, bound back read-only after `SERVICES`.
const SYSTEM: [&str; 2] = ["/run/current-system", "/run/wrappers"];

/// The container engines' folders and sockets, hidden in every jail: an engine starts a container
/// with the host's network and its files.
const ENGINE_FOLDERS: [&str; 6] = [
    "/run/docker",
    "/run/containerd",
    "/run/podman",
    "/var/run/docker",
    "/var/run/containerd",
    "/var/run/podman",
];
const ENGINE_SOCKETS: [&str; 2] = ["/run/docker.sock", "/var/run/docker.sock"];

/// What a path is on the host, for the walls the jail puts over the services' sockets.
#[derive(Debug, PartialEq)]
enum Found {
    Folder,
    /// A file or a socket.
    File,
    /// A link, to the path it holds.
    Link(PathBuf),
    /// A path a link in a parent folder leads to, which the walls reach by its real path.
    Through,
    Missing,
}

fn found(path: &Path) -> Found {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Found::Missing;
    };
    if meta.is_symlink() {
        return std::fs::read_link(path).map_or(Found::Missing, Found::Link);
    }
    let parent = path.parent().unwrap_or(Path::new("/"));
    if real(parent) != parent {
        return Found::Through;
    }
    if meta.is_dir() {
        Found::Folder
    } else {
        Found::File
    }
}

/// The arguments that hide the host's services from the jail, before its binds. Every jail hides
/// the container engines. A jail with a network list empties `SERVICES` too, then binds `SYSTEM`
/// back read-only.
fn walls(network: bool, found: impl Fn(&Path) -> Found) -> Vec<String> {
    let mut args = Vec::new();
    let mut emptied = Vec::new();
    if network {
        for dir in SERVICES {
            if found(Path::new(dir)) == Found::Folder {
                args.extend(["--tmpfs".to_owned(), dir.to_owned()]);
                emptied.push(dir);
            }
        }
        if emptied.contains(&"/run") {
            for path in SYSTEM {
                match found(Path::new(path)) {
                    Found::Link(target) => args.extend([
                        "--symlink".to_owned(),
                        target.display().to_string(),
                        path.to_owned(),
                    ]),
                    Found::Folder => args.extend(["--ro-bind", path, path].map(str::to_owned)),
                    _ => {}
                }
            }
        }
    }
    let hidden = |path: &str| emptied.iter().any(|dir| Path::new(path).starts_with(dir));
    for dir in ENGINE_FOLDERS.into_iter().filter(|dir| !hidden(dir)) {
        if found(Path::new(dir)) == Found::Folder {
            args.extend(["--tmpfs".to_owned(), dir.to_owned()]);
        }
    }
    for socket in ENGINE_SOCKETS.into_iter().filter(|socket| !hidden(socket)) {
        if found(Path::new(socket)) == Found::File {
            args.extend(["--ro-bind", "/dev/null", socket].map(str::to_owned));
        }
    }
    args
}

/// Whether this host can start a jail: `bwrap --ro-bind / / true` exits 0, with
/// `--unshare-net` when `network` holds, as a sandbox with a network list starts. The error is the
/// reason a jailed task blocks with.
pub fn probe(network: bool) -> Result<(), String> {
    if !cfg!(target_os = "linux") {
        return Err("bubblewrap needs Linux".to_owned());
    }
    let words: &[&str] = if network {
        &["--unshare-net", "--ro-bind", "/", "/", "true"]
    } else {
        &["--ro-bind", "/", "/", "true"]
    };
    let shown = format!("bwrap {}", words.join(" "));
    let mut command = Command::new("bwrap");
    command.args(words);
    let output = fed_within(&mut command, None, Duration::from_secs(30))
        .map_err(|error| format!("bwrap could not run: {error}"))?
        .ok_or_else(|| format!("{shown} timed out after 30s"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = one_line(&String::from_utf8_lossy(&output.stderr));
    Err(if stderr.is_empty() {
        format!("{shown} exited with {}", output.status)
    } else {
        stderr
    })
}

/// Whether `program` is an executable file in a folder of `PATH`.
pub fn on_path(program: &str) -> bool {
    find(program).is_some()
}

fn find(program: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|file| {
            file.metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

/// `~/x` under `home`, or the path as written.
fn expand(path: &str, home: Option<&Path>) -> Option<PathBuf> {
    match path.strip_prefix("~/") {
        Some(rest) => home.map(|home| home.join(rest)),
        None => Some(PathBuf::from(path)),
    }
}

/// The path with its links resolved, or as given when it does not exist.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Whether `path` lies in a folder the jail replaces with an empty one.
fn hidden(path: &Path, home: Option<&Path>) -> bool {
    HIDDEN.iter().any(|dir| path.starts_with(dir))
        || home.is_some_and(|home| path.starts_with(home))
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Read,
    Write,
    /// A new empty folder in memory, gone when the run ends.
    Empty,
}

struct Binds(Vec<(PathBuf, Mode, bool)>);

impl Binds {
    /// Binds `path` at its own path, and at its resolved path when a link leads elsewhere.
    fn add(&mut self, path: &Path, mode: Mode, required: bool) {
        let resolved = real(path);
        if resolved != path {
            self.0.push((resolved, mode, required));
        }
        self.0.push((path.to_owned(), mode, required));
    }

    /// The arguments, parents first, so a folder's bind never hides one inside it. An empty folder
    /// goes after a bind of the same path, so nothing binds the state file's folder back.
    fn args(mut self) -> Vec<String> {
        self.0
            .sort_by_key(|(path, mode, _)| (path.components().count(), *mode == Mode::Empty));
        let mut args = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (path, mode, required) in self.0 {
            let flag = match (mode, required) {
                (Mode::Read, true) => "--ro-bind",
                (Mode::Read, false) => "--ro-bind-try",
                (Mode::Write, true) => "--bind",
                (Mode::Write, false) => "--bind-try",
                (Mode::Empty, _) => "--tmpfs",
            };
            if !seen.insert((path.clone(), flag)) {
                continue;
            }
            let shown = path.display().to_string();
            args.extend([flag.to_owned(), shown.clone()]);
            if mode != Mode::Empty {
                args.push(shown);
            }
        }
        args
    }
}

/// The run's own spool, which its hooks append to while no daemon listens.
pub fn spool_dir(home: &Path, session: &str) -> PathBuf {
    home.join("spools").join(session)
}

/// The file that hands a jailed run's secrets to its wrapper, inside the jail.
pub fn secrets_file(home: &Path, session: &str) -> PathBuf {
    spool_dir(home, session).join("secrets")
}

/// The folder that holds the marker of `session`'s news. Only the daemon writes it: a jail binds it
/// read-only.
pub fn news_dir(home: &Path, session: &str) -> PathBuf {
    home.join("news").join(session)
}

impl Jail {
    /// The command that starts `launch`'s harness in the jail: `bwrap`, its binds and a shell that
    /// clears every variable the run does not keep, before the harness's own command. `files` are
    /// the files the harness reads at start.
    pub(crate) fn command(
        &self,
        harness: &dyn Harness,
        exe: &Path,
        launch: &Launch,
        files: &[PathBuf],
    ) -> Result<Vec<String>, String> {
        let user = std::env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from);
        let user = user.as_deref();
        let home = real(launch.home);
        let mut args: Vec<String> = [
            "bwrap",
            "--die-with-parent",
            "--new-session",
            "--unshare-pid",
            "--ro-bind",
            "/",
            "/",
            "--dev-bind",
            "/dev",
            "/dev",
            "--proc",
            "/proc",
        ]
        .map(str::to_owned)
        .into();
        if self.network.is_some() {
            args.insert(4, "--unshare-net".to_owned());
        }
        args.extend(walls(self.network.is_some(), found));
        for dir in HIDDEN.iter().filter(|dir| Path::new(dir).is_dir()) {
            args.extend(["--tmpfs".to_owned(), (*dir).to_owned()]);
        }
        if let Some(user) = user.filter(|user| !HIDDEN.iter().any(|dir| user.starts_with(dir))) {
            args.extend(["--tmpfs".to_owned(), user.display().to_string()]);
        }
        let mut binds = Binds(Vec::new());
        binds.add(launch.dir, Mode::Write, true);
        // An investigator's folder holds no repository.
        if launch.dir.join(".git").exists() {
            git_folders(&mut binds, launch.dir)?;
        }
        for (path, own) in harness.own_home(user, launch.account) {
            if own != Own::File {
                std::fs::create_dir_all(&path)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
            }
            let mode = match own {
                Own::Read | Own::File => Mode::Read,
                Own::Write => Mode::Write,
                Own::Scratch => Mode::Empty,
            };
            binds.add(&path, mode, false);
        }
        if let Some(folder) = state_folder()? {
            binds.add(&folder, Mode::Empty, true);
        }
        for file in files {
            binds.add(file, Mode::Read, true);
        }
        binds.add(exe, Mode::Read, true);
        for dir in launch.plugin.iter().chain(&launch.memories) {
            binds.add(dir, Mode::Read, true);
        }
        for variable in launch.env {
            if let Some(file) = variable.strip_prefix("PRIORY_PATHS=") {
                binds.add(Path::new(file), Mode::Read, true);
            }
        }
        if let Some(folder) = launch.direnv {
            binds.add(folder, Mode::Read, true);
            // Its links lead to the person's, which the jail empties with their home.
            for name in [crate::trust::PERSONS_DIRENVRC, "lib"] {
                if let Ok(target) = std::fs::canonicalize(folder.join(name)) {
                    binds.add(&target, Mode::Read, true);
                }
            }
        }
        let programs = std::iter::once(harness.program())
            .chain(launch.direnv.map(|_| "direnv"))
            .filter_map(find);
        // A program, when it lives in a folder the jail empties, such as ~/.local/bin.
        let mut link = Vec::new();
        for program in programs {
            let resolved = real(&program);
            if hidden(&resolved, user) {
                let dir = resolved.parent().expect("a program has a folder");
                binds.add(dir, Mode::Read, true);
            }
            if resolved != program && hidden(&program, user) {
                let folder = program.parent().expect("a program has a folder");
                link.extend([
                    "--dir".to_owned(),
                    folder.display().to_string(),
                    "--symlink".to_owned(),
                    resolved.display().to_string(),
                    program.display().to_string(),
                ]);
            }
        }
        let socket = socket_path(launch.home);
        let socket_folder = socket.parent().expect("the socket has a folder");
        // A run with a network list has a socket of its own, bound last and read-only in place of
        // the daemon's folder, so its clients find it at the daemon's socket path.
        let own = match &self.network {
            Some(network) => {
                let own = crate::runtime::bind_run(launch.home, launch.session)?;
                crate::runtime::started_with(&own, network)?;
                Some(own)
            }
            None => {
                binds.add(socket_folder, Mode::Write, true);
                None
            }
        };
        // A file in it becomes the daemon's binary.
        crate::upgrade::private(&home)?;
        binds.add(&crate::upgrade::dir(&home), Mode::Empty, true);
        // The diffs a person reviews come from it, so no sandbox path may make it writable.
        let diffs = home.join("diffs");
        std::fs::create_dir_all(&diffs).map_err(|error| format!("{}: {error}", diffs.display()))?;
        binds.add(&diffs, Mode::Empty, true);
        let spool = spool_dir(&home, launch.session);
        std::fs::create_dir_all(&spool).map_err(|error| format!("{}: {error}", spool.display()))?;
        binds.add(&spool, Mode::Write, true);
        let news = news_dir(&home, launch.session);
        std::fs::create_dir_all(&news).map_err(|error| format!("{}: {error}", news.display()))?;
        binds.add(&news, Mode::Read, true);
        for (paths, mode) in [(&self.read, Mode::Read), (&self.write, Mode::Write)] {
            for path in paths.iter().filter_map(|path| expand(path, user)) {
                binds.add(&path, mode, false);
            }
        }
        args.extend(binds.args());
        args.extend(link);
        if let Some(own) = &own {
            let (own, folder) = (
                own.display().to_string(),
                socket_folder.display().to_string(),
            );
            args.extend(["--ro-bind".to_owned(), own, folder]);
        }
        args.extend(["--chdir".to_owned(), launch.dir.display().to_string()]);
        // The shell runs in the jail, so the variables it keeps are the pane's own.
        let mut kept = self.env.clone();
        if self.network.is_some() {
            kept.extend(crate::net::relay::VARIABLES.map(str::to_owned));
        }
        let script = crate::runtime::short_list(harness, launch, &kept);
        args.push("--".to_owned());
        if self.network.is_some() {
            let relayed = socket_folder.join(PROXY_SOCKET);
            args.extend([
                exe.display().to_string(),
                "sandbox".to_owned(),
                "relay".to_owned(),
                relayed.display().to_string(),
                "--".to_owned(),
            ]);
        }
        args.extend([
            "sh".to_owned(),
            "-c".to_owned(),
            script,
            "sh".to_owned(),
            format!("PRIORY_HOME={}", home.display()),
            format!("PRIORY_SPOOL={}", spool.join("signals.spool").display()),
        ]);
        // A value on `env`'s command line would show in `/proc`, so the secrets cross `env -i`
        // through their file, which the spool's bind lets the wrapper remove.
        // A confined run's wrapper comes after its `.envrc`, in the pane's command.
        if !launch.secrets.is_empty() && !launch.confined {
            args.extend(["sh", "-c", crate::secrets::WRAPPER].map(str::to_owned));
            args.push(secrets_file(&home, launch.session).display().to_string());
        }
        let Some((own, network)) = own.zip(self.network.as_ref()) else {
            return Ok(args);
        };
        // The proxy runs on the host, outside the jail, and the jail ends with it.
        let mut proxy = vec![
            exe.display().to_string(),
            "sandbox".to_owned(),
            "proxy".to_owned(),
            own.join(PROXY_SOCKET).display().to_string(),
        ];
        for host in network {
            proxy.extend(["--allow".to_owned(), host.clone()]);
        }
        proxy.push("--".to_owned());
        proxy.extend(args);
        Ok(proxy)
    }
}

/// Binds the git folders of the worktree `dir`. The run commits, so the clone's common folder is
/// writable. Its config, its hooks, the other worktrees' folders and the links that lead git from
/// the worktree to them are read-only, since the daemon's git on the host reads them.
fn git_folders(binds: &mut Binds, dir: &Path) -> Result<(), String> {
    let found = run(git(dir).args([
        "rev-parse",
        "--path-format=absolute",
        "--git-common-dir",
        "--absolute-git-dir",
    ]))?;
    let mut lines = found.lines().map(PathBuf::from);
    let (Some(common), Some(own)) = (lines.next(), lines.next()) else {
        return Err(format!(
            "git rev-parse in {} printed {found:?}",
            dir.display()
        ));
    };
    let hooks = common.join("hooks");
    std::fs::create_dir_all(&hooks).map_err(|error| format!("{}: {error}", hooks.display()))?;
    // Git reads a `commondir` in any git folder as the folder that holds its config, so the run
    // must not write one. A bind needs the file, and git refuses an empty one, so it names itself.
    pin(&common.join("commondir"), ".\n")?;
    pin(&common.join("config.worktree"), "")?;
    binds.add(&common, Mode::Write, true);
    for name in ["config", "hooks", "commondir", "config.worktree"] {
        binds.add(&common.join(name), Mode::Read, true);
    }
    // A detached checkout borrows the objects of Priory's clone, which it must not write.
    let alternates = std::fs::read_to_string(common.join("objects/info/alternates"));
    for objects in alternates.iter().flat_map(|text| text.lines()) {
        binds.add(Path::new(objects), Mode::Read, true);
    }
    if own != common {
        pin(&own.join("config.worktree"), "")?;
        binds.add(&common.join("worktrees"), Mode::Read, true);
        binds.add(&own, Mode::Write, true);
        for name in ["commondir", "gitdir", "config.worktree"] {
            binds.add(&own.join(name), Mode::Read, true);
        }
        binds.add(&dir.join(".git"), Mode::Read, true);
    }
    Ok(())
}

/// Writes `text` to `file` when it is missing, so the jail can bind it read-only. A file that
/// exists keeps its content: the bind keeps every jail from writing it.
fn pin(file: &Path, text: &str) -> Result<(), String> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
    {
        Ok(mut created) => std::io::Write::write_all(&mut created, text.as_bytes()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
    .map_err(|error| format!("{}: {error}", file.display()))
}

/// The folder of the state file `PRIORY_DB` names, which the jail empties: the run's MCP
/// configuration names the file, and its folder also holds its `-wal` file.
fn state_folder() -> Result<Option<PathBuf>, String> {
    let Some(db) = std::env::var_os("PRIORY_DB").filter(|db| {
        let name = db.to_string_lossy();
        !name.is_empty() && name != ":memory:" && !name.starts_with("file:")
    }) else {
        return Ok(None);
    };
    let db = std::path::absolute(&db).map_err(|error| format!("PRIORY_DB: {error}"))?;
    let db = std::fs::canonicalize(&db).unwrap_or(db);
    match db.parent() {
        Some(folder) if folder.parent().is_some() => Ok(Some(folder.to_owned())),
        _ => Err(format!(
            "the state file {} sits in /, which a jail cannot hide: move it to a folder of its own",
            db.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_home_path_expands_under_the_home_and_an_absolute_one_stays() {
        let home = Path::new("/home/a");
        assert_eq!(
            expand("~/.cargo", Some(home)),
            Some(PathBuf::from("/home/a/.cargo"))
        );
        assert_eq!(expand("/opt/x", Some(home)), Some(PathBuf::from("/opt/x")));
        assert_eq!(expand("~/.cargo", None), None);
    }

    #[test]
    fn a_codex_run_reads_priorys_trust_profile_but_cannot_replace_it() {
        let mut binds = Binds(Vec::new());
        // CODEX_HOME may move the folder, so the test reads it back from `own_home`.
        let home = Path::new("/nonexistent/h");
        let own = crate::runtime::Codex.own_home(Some(home), None);
        let dir = own[0].0.clone();
        assert_eq!(own[1], (dir.join("priory-trust.config.toml"), Own::File));
        for (path, own) in own {
            let mode = if own == Own::Write {
                Mode::Write
            } else {
                Mode::Read
            };
            binds.add(&path, mode, false);
        }
        let shown = |path: &Path| path.display().to_string();
        let profile = shown(&dir.join("priory-trust.config.toml"));
        let dir = shown(&dir);
        assert_eq!(
            binds.args(),
            [
                "--bind-try",
                &dir,
                &dir,
                "--ro-bind-try",
                &profile,
                &profile
            ]
        );
    }

    /// A NixOS-like host: `/var/run` links to `/run`, a docker socket and a Nix daemon.
    fn host(path: &Path) -> Found {
        match path.to_str().unwrap() {
            "/run"
            | "/var/tmp"
            | "/nix/var/nix/daemon-socket"
            | "/run/wrappers"
            | "/run/containerd" => Found::Folder,
            "/run/docker.sock" => Found::File,
            "/var/run" => Found::Link(PathBuf::from("/run")),
            "/run/current-system" => Found::Link(PathBuf::from("/nix/store/s")),
            path if path.starts_with("/var/run/") => Found::Through,
            _ => Found::Missing,
        }
    }

    #[test]
    fn a_jail_with_a_network_list_empties_the_folders_of_the_hosts_sockets() {
        assert_eq!(
            walls(true, host),
            [
                "--tmpfs",
                "/run",
                "--tmpfs",
                "/var/tmp",
                "--tmpfs",
                "/nix/var/nix/daemon-socket",
                "--symlink",
                "/nix/store/s",
                "/run/current-system",
                "--ro-bind",
                "/run/wrappers",
                "/run/wrappers"
            ]
        );
    }

    #[test]
    fn every_jail_hides_the_container_engines_and_nothing_else_without_a_network_list() {
        assert_eq!(
            walls(false, host),
            [
                "--tmpfs",
                "/run/containerd",
                "--ro-bind",
                "/dev/null",
                "/run/docker.sock"
            ]
        );
        assert!(walls(false, |_| Found::Missing).is_empty());
    }

    #[test]
    fn binds_go_parents_first_so_none_hides_another() {
        let mut binds = Binds(Vec::new());
        binds.add(Path::new("/nonexistent/a/b/worktree"), Mode::Write, true);
        binds.add(Path::new("/nonexistent/a"), Mode::Read, false);
        assert_eq!(
            binds.args(),
            [
                "--ro-bind-try",
                "/nonexistent/a",
                "/nonexistent/a",
                "--bind",
                "/nonexistent/a/b/worktree",
                "/nonexistent/a/b/worktree"
            ]
        );
    }
}
