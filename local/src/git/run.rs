//! Runs git, or a program in its place, without ever waiting forever.

use navgator_core::{plugin::Cancel, problem::Problem};
use std::{
    env, fmt,
    io::Read,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

/// A look at a repo on this disk. A huge one can need some seconds.
const QUICK: Duration = Duration::from_secs(20);
/// The same with a low priority. A slower one is not worth its work.
const BEHIND: Duration = Duration::from_secs(30);
/// Anything that talks to a server or writes many files.
const LONG: Duration = Duration::from_secs(20 * 60);

/// Why a program gave no result. The text is for the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub cause: String,
    pub cancelled: bool,
}

impl fmt::Display for Failed {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.cause)
    }
}

impl Failed {
    /// A [`Problem`] with this as the reason.
    pub fn so(self, title: impl Into<String>) -> Problem {
        const NETWORK: [&str; 6] = [
            "Could not resolve host",
            "Could not connect",
            "Failed to connect",
            "Connection",
            "timed out",
            "took longer",
        ];
        let again = NETWORK.iter().any(|sign| self.cause.contains(sign));
        let problem = Problem::new(title).because(&self.cause);
        if again {
            problem.try_again()
        } else {
            problem
        }
    }
}

pub struct Git<'a> {
    folder: &'a Path,
    cancel: Option<&'a Cancel>,
    index: Option<&'a Path>,
}

impl<'a> Git<'a> {
    /// `folder` is a checkout or a git folder.
    pub fn at(folder: &'a Path) -> Self {
        Self {
            folder,
            cancel: None,
            index: None,
        }
    }

    /// Stop the program when nobody waits any more.
    pub fn until(mut self, cancel: &'a Cancel) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// Use this index in place of the one of the checkout.
    pub fn with_index(mut self, index: &'a Path) -> Self {
        self.index = Some(index);
        self
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.env_remove("GIT_INDEX_FILE");
        if let Some(index) = self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        command.arg("-C").arg(self.folder).args(args);
        command
    }

    /// What git prints.
    pub fn read(&self, args: &[&str]) -> Result<String, Failed> {
        run(self.command(args), QUICK, self.cancel, &|_| {})
    }

    /// Whether git prints anything. It ends at the first output, and it runs
    /// behind everything else on this Mac.
    pub fn says_anything(&self, args: &[&str]) -> Result<bool, Failed> {
        let mut command = self.command(args);
        // SAFETY: `setpriority` is a plain system call that is safe after a
        // fork. It only changes the new process.
        unsafe {
            command.pre_exec(|| {
                libc::setpriority(libc::PRIO_DARWIN_PROCESS, 0, libc::PRIO_DARWIN_BG);
                Ok(())
            });
        }
        let first = |out: &[u8]| !out.is_empty();
        drive(command, BEHIND, self.cancel, &|_| {}, &first).map(|out| !out.is_empty())
    }

    /// Do something that can take long, and tell each line of news.
    pub fn work(&self, args: &[&str], say: &dyn Fn(&str)) -> Result<String, Failed> {
        run(self.command(args), LONG, self.cancel, say)
    }
}

/// Run a program that takes the place of git.
pub fn program(
    program: &Path,
    args: &[String],
    folder: &Path,
    say: &dyn Fn(&str),
) -> Result<String, Failed> {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(folder)
        .env_remove("GIT_INDEX_FILE");
    run(command, LONG, None, say)
}

enum News {
    Out(Vec<u8>),
    Err(Vec<u8>),
}

fn run(
    command: Command,
    limit: Duration,
    cancel: Option<&Cancel>,
    say: &dyn Fn(&str),
) -> Result<String, Failed> {
    let out = drive(command, limit, cancel, say, &|_| false)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Until the program ends, or until it printed `enough`.
fn drive(
    mut command: Command,
    limit: Duration,
    cancel: Option<&Cancel>,
    say: &dyn Fn(&str),
    enough: &dyn Fn(&[u8]) -> bool,
) -> Result<Vec<u8>, Failed> {
    let program = command.get_program().to_string_lossy().into_owned();
    let failed = |cause: String| Failed {
        cause,
        cancelled: false,
    };
    prepare(&mut command);
    let mut child = command.spawn().map_err(|error| {
        failed(if error.kind() == std::io::ErrorKind::NotFound {
            format!("{program} is not installed, or not in a usual place")
        } else {
            format!("Cannot start {program}: {error}")
        })
    })?;
    let (send, news) = mpsc::channel();
    let out = child.stdout.take().expect("stdout is piped");
    let err = child.stderr.take().expect("stderr is piped");
    listen(out, send.clone(), News::Out);
    listen(err, send, News::Err);

    let end = Instant::now() + limit;
    let (mut out, mut err) = (Vec::new(), Lines::default());
    // Something that the program left behind can hold its output open. Then
    // the end of the program itself counts, after a short grace.
    let mut ended: Option<Instant> = None;
    loop {
        match news.recv_timeout(Duration::from_millis(20)) {
            Ok(News::Out(bytes)) => {
                out.extend(bytes);
                if enough(&out) {
                    if ended.is_none() {
                        stop(&mut child);
                    }
                    return Ok(out);
                }
            }
            Ok(News::Err(bytes)) => err.add(&bytes, say),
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
        if cancel.is_some_and(Cancel::is_cancelled) {
            stop(&mut child);
            return Err(Failed {
                cause: "Stopped".to_string(),
                cancelled: true,
            });
        }
        if Instant::now() > end {
            stop(&mut child);
            let seconds = limit.as_secs();
            return Err(failed(format!(
                "{program} took longer than {seconds} seconds"
            )));
        }
    }
    let status = child.wait().map_err(|error| failed(error.to_string()))?;
    if status.success() {
        return Ok(out);
    }
    Err(failed(err.cause(&program, status)))
}

fn prepare(command: &mut Command) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PATH", path())
        .env("NO_COLOR", "1")
        // Never ask in a terminal that the user does not see.
        .env("GIT_TERMINAL_PROMPT", "0")
        // Looking must not lock the repo for someone who works there.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR");
    if cfg!(test) {
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
    }
    // SAFETY: `setsid` is a plain system call that is safe after a fork. The
    // program gets its own group, so `stop` reaches all of it, and no
    // terminal, so ssh cannot wait for a password there.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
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

    fn cause(mut self, program: &str, status: ExitStatus) -> String {
        self.add(b"\n", &|_| {});
        let lines = self
            .all
            .iter()
            .filter(|line| !line.starts_with("hint:"))
            .map(|line| {
                let line = line.strip_prefix("fatal: ").unwrap_or(line);
                line.strip_prefix("error: ").unwrap_or(line)
            })
            .collect::<Vec<_>>();
        if lines.is_empty() {
            return format!("{program} ended with {status} and said nothing");
        }
        // The end says what went wrong; the start can be a long progress.
        lines[lines.len().saturating_sub(12)..].join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn shell(script: &str, limit: Duration, cancel: Option<&Cancel>) -> Result<String, Failed> {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        run(command, limit, cancel, &|_| {})
    }

    #[test]
    fn a_program_cannot_hang_the_app() {
        let start = Instant::now();
        let limit = Duration::from_millis(200);
        for script in ["sleep 20", "exec >&- 2>&-; sleep 20", "sleep 20 | cat"] {
            let failed = shell(script, limit, None).expect_err(script);
            assert!(failed.cause.contains("longer"), "{failed}");
        }
        // It ended well, but left something behind that holds the output.
        assert_eq!(
            shell("sleep 20 & echo hi", QUICK, None).as_deref(),
            Ok("hi\n")
        );
        let cancel = Cancel::default();
        cancel.cancel();
        let failed = shell("sleep 20", QUICK, Some(&cancel)).expect_err("cancelled");
        assert!(failed.cancelled);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_cause_is_what_the_program_said() {
        let failed = shell(
            "echo 'fatal: no' >&2; echo 'hint: x' >&2; exit 3",
            QUICK,
            None,
        );
        assert_eq!(failed.expect_err("it failed").cause, "no");
        let silent = shell("exit 3", QUICK, None).expect_err("it failed");
        assert!(silent.cause.contains("said nothing"));
        let missing = run(Command::new("no-such-tool"), QUICK, None, &|_| {});
        assert!(missing
            .expect_err("missing")
            .cause
            .contains("not installed"));
    }

    #[test]
    fn progress_comes_line_by_line() {
        let said = Mutex::new(Vec::new());
        let mut command = Command::new("sh");
        command.args(["-c", "printf '10%%\\r20%%\\rdone\\n' >&2"]);
        let say = |line: &str| said.lock().expect("no panic").push(line.to_string());
        run(command, QUICK, None, &say).expect("it works");
        assert_eq!(*said.lock().expect("no panic"), ["10%", "20%", "done"]);
    }
}
