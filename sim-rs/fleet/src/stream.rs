//! Reuse an authenticated, non-PTY Boat SSH session for shard and checkpoint commands.
use crate::process::Result;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Streams {
    idle: Mutex<HashMap<String, Vec<Session>>>,
}

struct Session {
    child: Child,
    channel: BufReader<UnixStream>,
    sequence: u64,
}

impl Session {
    fn open(command: &mut Command) -> std::io::Result<Self> {
        let (host, remote) = UnixStream::pair()?;
        let input: OwnedFd = remote.try_clone()?.into();
        let output: OwnedFd = remote.into();
        let child = command
            .stdin(Stdio::from(input))
            .stdout(Stdio::from(output))
            .spawn()?;
        Ok(Self {
            child,
            channel: BufReader::new(host),
            sequence: 0,
        })
    }

    // A nonzero remote exit is a valid reply. A partial frame invalidates the session.
    fn request(&mut self, args: &[String], cwd: &str, timeout: Duration) -> Result<(i32, String)> {
        let deadline = Instant::now() + timeout;
        self.sequence += 1;
        let marker = format!("PAC-END-{}-{}", self.child.id(), self.sequence);
        let quote = |arg: &str| format!("'{}'", arg.replace('\'', "'\\''"));
        let command = args
            .iter()
            .map(|arg| quote(arg))
            .collect::<Vec<_>>()
            .join(" ");
        // Isolate the command's stdin so it cannot consume the next request.
        let request = format!(
            "(cd {} && {command}) </dev/null 2>&1; printf '\\n\\036{marker} %s\\n' \"$?\"\n",
            quote(cwd)
        );
        let socket = self.channel.get_mut();
        socket
            .set_write_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        socket
            .write_all(request.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut output = String::new();
        let prefix = format!("\x1e{marker} ");
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or("SSH shard command timed out")?;
            self.channel
                .get_ref()
                .set_read_timeout(Some(remaining))
                .map_err(|e| e.to_string())?;
            let offset = output.len();
            if self
                .channel
                .read_line(&mut output)
                .map_err(|e| e.to_string())?
                == 0
            {
                return Err("SSH session closed before its command completed".into());
            }
            if let Some(status) = output[offset..].strip_prefix(&prefix) {
                let code = status
                    .strip_suffix('\n')
                    .ok_or("truncated SSH completion frame")?
                    .parse()
                    .map_err(|_| "invalid SSH completion frame")?;
                output.truncate(offset);
                output.pop(); // newline inserted by the frame, outside command stdout
                return Ok((code, output));
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.channel.get_ref().shutdown(Shutdown::Both);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Streams {
    pub fn command(&self, cli: &Path, id: &str, args: &[String], seconds: u64) -> Result<String> {
        let available = self.idle.lock().unwrap().get_mut(id).and_then(Vec::pop);
        let mut session = match available {
            Some(session) => session,
            None => Session::open(Command::new(cli).args(["ssh", "--no-update", id, "sh"]))
                .map_err(|e| format!("opening Boat SSH session: {e}"))?,
        };
        let (code, output) =
            session.request(args, "/home/user/pac-fleet", Duration::from_secs(seconds))?;
        self.idle
            .lock()
            .unwrap()
            .entry(id.to_owned())
            .or_default()
            .push(session);
        if code != 0 {
            return Err(format!("SSH shard command exited {code}: {output}"));
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_reuses_shell_and_preserves_argument_and_output_boundaries() {
        let mut shell = Session::open(Command::new("sh").arg("-s")).unwrap();
        let args = |items: &[&str]| items.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        for argument in ["", "'; echo unexpected", "a\nb\n", "$(false) `false`"] {
            let result = shell
                .request(
                    &args(&["printf", "%s", argument]),
                    "/",
                    Duration::from_secs(3),
                )
                .unwrap();
            assert_eq!(result, (0, argument.to_owned()));
        }
        assert_ne!(
            shell
                .request(&args(&["false"]), "/", Duration::from_secs(3))
                .unwrap()
                .0,
            0
        );
        assert_eq!(
            shell
                .request(&args(&["pwd"]), "/", Duration::from_secs(3))
                .unwrap()
                .1,
            "/\n"
        );
    }
    #[test]
    fn truncated_response_is_an_error() {
        let mut process =
            Session::open(Command::new("sh").args(["-c", "read line; printf fragment"])).unwrap();
        assert!(
            process
                .request(&["true".into()], "/", Duration::from_secs(3))
                .is_err()
        );
    }
}
