use std::io::{self, Write};
use std::process::{Child, Output};

/// Writes `input` to `child`'s piped stdin, then waits for its output. When the write fails, it
/// kills and reaps the child before it returns the error, so the intake keeps no zombie.
pub(super) fn fed(mut child: Child, input: &[u8]) -> io::Result<Output> {
    let written = child.stdin.take().expect("a piped stdin").write_all(input);
    if let Err(error) = written {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    child.wait_with_output()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    #[test]
    fn a_child_that_closed_its_stdin_is_reaped_when_the_write_fails() {
        let mut child = Command::new("sh")
            .args(["-c", "exec <&-; echo closed; exec sleep 30"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id().to_string();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut said = String::new();
        stdout.read_line(&mut said).unwrap();
        assert_eq!(said, "closed\n");
        let fed = fed(child, &[b'x'; 1 << 16]);
        assert_eq!(fed.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        let ps = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid])
            .output();
        let stat = String::from_utf8_lossy(&ps.unwrap().stdout)
            .trim()
            .to_owned();
        assert_eq!(stat, "", "no process, not even a zombie, is left");
    }
}
