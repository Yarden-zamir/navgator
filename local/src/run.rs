//! Runs a program and gives back what it printed.

use navgator_core::{plugin::Cancel, problem::Problem};
use std::{
    env,
    io::{self, ErrorKind, Read},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

/// A preview that takes longer is no preview.
const PATIENCE: Duration = Duration::from_secs(20);
/// More than anyone reads.
const LARGEST: usize = 1 << 20;

pub fn output(
    program: &str,
    args: &[String],
    folder: Option<&str>,
    cancel: &Cancel,
) -> Result<String, Problem> {
    output_for(program, args, folder, cancel, PATIENCE)
}

fn output_for(
    program: &str,
    args: &[String],
    folder: Option<&str>,
    cancel: &Cancel,
    patience: Duration,
) -> Result<String, Problem> {
    let problem = || Problem::new(format!("{program} did not work"));
    let mut command = Command::new(program);
    command
        .args(args)
        // It writes into a pipe, but the preview can show colors.
        .envs([
            ("CLICOLOR_FORCE", "1"),
            ("FORCE_COLOR", "1"),
            ("TERM", "xterm-256color"),
            ("PAGER", "cat"),
            ("GIT_PAGER", "cat"),
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "color.ui"),
            ("GIT_CONFIG_VALUE_0", "always"),
        ]);
    if let Some(folder) = folder {
        if !Path::new(folder).is_dir() {
            return Err(problem().because(format!("The folder {folder} is gone")));
        }
        command.current_dir(folder);
    }
    let task = Task {
        command,
        limit: patience,
        cancel: Some(cancel),
        say: &|_| {},
        enough: &|out| out.len() >= LARGEST,
    };
    let text = |mut out: Vec<u8>| {
        out.truncate(LARGEST);
        String::from_utf8_lossy(&out).into_owned()
    };
    task.run().map(text).map_err(|end| match end {
        End::Missing => Problem::new(format!("{program} is not installed")),
        End::NotStarted(error) => problem().because(error),
        End::Cancelled => problem().because("Stopped").try_again(),
        End::Slow => {
            let why = format!("No end after {} seconds", patience.as_secs());
            problem().because(why).try_again()
        }
        End::Bad { status, out, said } => {
            let said = [said.join("\n"), text(out)].into_iter();
            let mut said = said.map(|text| text.trim().to_string());
            let said = said.find(|text| !text.is_empty());
            let said = said.unwrap_or_else(|| status.to_string());
            let lines = said.lines().collect::<Vec<_>>();
            let last = lines[lines.len().saturating_sub(8)..].join("\n");
            problem().because(strip(&last)).try_again()
        }
    })
}

/// A program that cannot outlive its time, whatever it does with its output
/// or leaves behind.
pub struct Task<'a> {
    pub command: Command,
    pub limit: Duration,
    pub cancel: Option<&'a Cancel>,
    /// Hears each line of messages at once.
    pub say: &'a dyn Fn(&str),
    /// The program may stop when it printed this.
    pub enough: &'a dyn Fn(&[u8]) -> bool,
}

/// Why there is no result.
#[derive(Debug)]
pub enum End {
    Missing,
    NotStarted(io::Error),
    Cancelled,
    Slow,
    /// It ended by itself and said that it failed.
    Bad {
        status: ExitStatus,
        out: Vec<u8>,
        /// The lines of its messages.
        said: Vec<String>,
    },
}

enum News {
    Out(Vec<u8>),
    Err(Vec<u8>),
}

impl Task<'_> {
    pub fn run(mut self) -> Result<Vec<u8>, End> {
        self.command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PATH", path());
        // SAFETY: `setsid` is a plain system call that is safe after a fork. The
        // program gets its own group, so `stop` reaches all of it, and no
        // terminal, so ssh cannot wait for a password there.
        unsafe {
            self.command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }

        let child = self.command.spawn();
        let mut child = child.map_err(|error| match error.kind() {
            ErrorKind::NotFound => End::Missing,
            _ => End::NotStarted(error),
        })?;
        let (send, news) = mpsc::channel();
        let out = child.stdout.take().expect("stdout is piped");
        let err = child.stderr.take().expect("stderr is piped");
        listen(out, send.clone(), News::Out);
        listen(err, send, News::Err);

        let end = Instant::now() + self.limit;
        let (mut out, mut err) = (Vec::new(), Lines::default());
        // Something that the program left behind can hold its output open. Then
        // the end of the program itself counts, after a short grace.
        let mut ended: Option<Instant> = None;
        loop {
            match news.recv_timeout(Duration::from_millis(20)) {
                Ok(News::Out(bytes)) => {
                    out.extend(bytes);
                    if (self.enough)(&out) {
                        if ended.is_none() {
                            stop(&mut child);
                        }
                        return Ok(out);
                    }
                }
                Ok(News::Err(bytes)) => err.add(&bytes, self.say),
                Err(RecvTimeoutError::Disconnected) => {
                    // Usually the end, but a program can close its output early.
                    if ended.is_some() || matches!(child.try_wait(), Ok(Some(_))) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if ended.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
                ended = Some(Instant::now());
            }
            if let Some(ended) = ended {
                if ended.elapsed() > Duration::from_millis(300) {
                    break;
                }
                // Its number can belong to another program now: never stop it.
                continue;
            }
            if self.cancel.is_some_and(Cancel::is_cancelled) {
                stop(&mut child);
                return Err(End::Cancelled);
            }
            if Instant::now() > end {
                stop(&mut child);
                return Err(End::Slow);
            }
        }
        let status = child.wait().map_err(End::NotStarted)?;
        if status.success() {
            return Ok(out);
        }
        err.add(b"\n", &|_| {});
        let said = err.all;
        Err(End::Bad { status, out, said })
    }
}

/// An app from the Dock has a short `PATH` without the tools of the user.
fn path() -> std::ffi::OsString {
    let mut folders =
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
    for usual in [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ] {
        if !folders.contains(&usual) {
            folders.push(usual);
        }
    }
    env::join_paths(folders).unwrap_or_default()
}

fn listen(mut from: impl Read + Send + 'static, to: mpsc::Sender<News>, wrap: fn(Vec<u8>) -> News) {
    thread::spawn(move || {
        let mut buffer = [0; 16 * 1024];
        while let Ok(count @ 1..) = from.read(&mut buffer) {
            if to.send(wrap(buffer[..count].to_vec())).is_err() {
                // Nobody listens any more.
                return;
            }
        }
    });
}

fn stop(child: &mut Child) {
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: a plain system call. The child leads its own group and is
        // not collected yet, so the number still belongs to it.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
    // The kill just ended it; this only collects the process.
    let _ = child.wait();
}

/// The messages of a program, line by line.
#[derive(Default)]
struct Lines {
    all: Vec<String>,
    rest: Vec<u8>,
}

impl Lines {
    fn add(&mut self, bytes: &[u8], say: &dyn Fn(&str)) {
        for &byte in bytes {
            // Progress goes back to the start of the same line.
            if byte != b'\n' && byte != b'\r' {
                self.rest.push(byte);
                continue;
            }
            let line = String::from_utf8_lossy(&self.rest).trim().to_string();
            self.rest.clear();
            if !line.is_empty() {
                say(&line);
                if byte == b'\n' {
                    self.all.push(line);
                }
            }
        }
    }
}

/// An error card has no colors.
fn strip(text: &str) -> String {
    let mut out = String::new();
    let mut parts = text.split("\u{1b}[");
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let end = part.find(|ch: char| ch.is_ascii_alphabetic());
        out.push_str(end.map_or("", |end| &part[end + 1..]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, folder: Option<&str>, patience: Duration) -> Result<String, Problem> {
        let args = ["-c".to_string(), script.to_string()];
        output_for("/bin/sh", &args, folder, &Cancel::default(), patience)
    }

    #[test]
    fn it_prints_in_the_folder_and_fails_with_a_reason() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = folder.path().canonicalize().expect("a path");
        let place = place.to_string_lossy();
        let said = sh("pwd -P", Some(&place), PATIENCE).expect("it works");
        assert_eq!(said.trim(), place);
        let failed = sh(
            "echo no; printf '\\033[31mbad\\033[0m tide' >&2; exit 3",
            None,
            PATIENCE,
        );
        let problem = failed.expect_err("it fails");
        assert_eq!(problem.cause.as_deref(), Some("bad tide"));
        let gone = sh("true", Some("/no/such/folder"), PATIENCE);
        assert!(gone.expect_err("no folder").to_string().contains("gone"));
        let missing = output("no-such-tool", &[], None, &Cancel::default());
        assert!(missing
            .expect_err("no tool")
            .to_string()
            .contains("not installed"));
    }

    #[test]
    fn nothing_runs_for_ever() {
        let start = Instant::now();
        let slow = sh("sleep 30 & sleep 30", None, Duration::from_millis(100));
        assert!(slow.expect_err("too slow").again);
        // Without its output, only the program itself says when it ends.
        for script in ["exec >&- 2>&-; sleep 30", "exec >/dev/null 2>&1; sleep 30"] {
            let slow = sh(script, None, Duration::from_millis(100));
            assert!(slow.expect_err(script).again);
        }
        let cancel = Cancel::default();
        cancel.cancel();
        assert!(output("/bin/sleep", &["30".to_string()], None, &cancel).is_err());
        let endless = sh("yes", None, PATIENCE).expect("enough to read");
        assert_eq!(endless.len(), LARGEST);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
