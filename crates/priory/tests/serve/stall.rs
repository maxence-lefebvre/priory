//! What a silent server waits on, for a test that timed out: each thread's kernel wait, its open
//! files, the file locks of the machine and, where gdb may attach, each thread's stack.

use super::harness;
use std::fs;

/// Everything this module can read about process `pid` without stopping it for long.
pub fn dump(pid: u32) -> String {
    let mut out = String::new();
    let tasks = fs::read_dir(format!("/proc/{pid}/task"))
        .into_iter()
        .flatten();
    for task in tasks.flatten() {
        let read = |name| fs::read_to_string(task.path().join(name)).unwrap_or_default();
        let (comm, wchan, call) = (read("comm"), read("wchan"), read("syscall"));
        out.push_str(&format!(
            "{} wchan={wchan} syscall={}\n",
            comm.trim(),
            call.trim()
        ));
    }
    out.push_str("files:\n");
    let files = fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten();
    for file in files.flatten() {
        let target = fs::read_link(file.path()).unwrap_or_default();
        let name = file.file_name();
        out.push_str(&format!(
            "{} {}\n",
            name.to_string_lossy(),
            target.display()
        ));
    }
    out.push_str("locks:\n");
    out.push_str(&fs::read_to_string("/proc/locks").unwrap_or_default());
    out.push_str("stacks:\n");
    out.push_str(&stacks(pid));
    out
}

/// Each thread's stack from gdb, or why there is none: gdb is missing or may not attach.
fn stacks(pid: u32) -> String {
    let output = harness::command("gdb")
        .args([
            "-p",
            &pid.to_string(),
            "-batch",
            "-nx",
            "-ex",
            "thread apply all bt",
        ])
        .output();
    match output {
        Ok(output) => format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        Err(error) => format!("gdb: {error}\n"),
    }
}
