//! Runs a program and gives back what it printed.

use crate::files::paths::home;
use navgator_core::{plugin::Cancel, problem::Problem};
use std::{
    collections::VecDeque,
    env,
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, ErrorKind, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{fs::PermissionsExt, process::CommandExt},
    },
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

/// A preview that takes longer is no preview.
const PATIENCE: Duration = Duration::from_secs(20);
/// More than anyone reads.
const LARGEST: usize = 1 << 20;
/// Of one line of messages. A person reads the start of it.
const LONGEST: usize = 4 << 10;
/// Only nice. The background class of macOS slows the disk down so much that a
/// `git status` of half a second needs more than 40 on a busy Mac.
const NICE: i32 = 10;

pub fn output(
    program: &str,
    args: &[String],
    folder: Option<&str>,
    cancel: &Cancel,
) -> Result<String, Problem> {
    output_for(program, args, folder, cancel, PATIENCE)
}

/// All of the output, for a program that no person reads. One with more than
/// `most` bytes fails: a part of it would pass for all.
pub fn whole(command: Command, most: usize, cancel: &Cancel) -> Result<Vec<u8>, Problem> {
    let name = command.get_program().to_string_lossy().into_owned();
    let problem = |why: String| Problem::new(format!("{name} did not work")).because(why);
    let task = Task {
        cancel: Some(cancel),
        enough: &|out| out.len() > most,
        ..Task::new(command, PATIENCE)
    };
    match task.run() {
        Ok(out) if out.len() > most => Err(problem(format!("It said more than {most} bytes"))),
        Ok(out) => Ok(out),
        Err(End::Bad { said, status, .. }) if said.is_empty() => Err(problem(status.to_string())),
        Err(End::Bad { said, .. }) => Err(problem(said.join("\n"))),
        Err(end) => Err(problem(format!("{end:?}"))),
    }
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
        cancel: Some(cancel),
        enough: &|out| out.len() >= LARGEST,
        ..Task::new(command, patience)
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
            let said = [said.join("\n"), text(out), status.to_string()];
            let said = said.iter().map(|text| text.trim()).find(|text| !text.is_empty());
            let lines = said.unwrap_or_default().lines().collect::<Vec<_>>();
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
    /// Others go first.
    pub behind: bool,
    /// What the program can read. It may leave it.
    pub input: Vec<u8>,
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
        /// The last lines of its messages, 1 MiB at most.
        said: Vec<String>,
    },
}

impl Task<'_> {
    /// One that nobody listens to and that gets no input.
    pub fn new(command: Command, limit: Duration) -> Self {
        Self {
            command,
            limit,
            cancel: None,
            say: &|_| {},
            enough: &|_| false,
            behind: false,
            input: Vec::new(),
        }
    }

    /// macOS starts a program directly when we ask for nothing that needs code
    /// of ours in the new process. With such code, each start copies the whole
    /// app first and makes its window wait.
    pub fn run(self) -> Result<Vec<u8>, End> {
        let path = path();
        let mut command = found(&self.command, &path).ok_or(End::Missing)?;
        command
            .stdin(if self.input.is_empty() { Stdio::null() } else { Stdio::piped() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // So `stop` reaches everything that the program starts.
            .process_group(0)
            .env("PATH", path)
            // Without a window for it, ssh fails and does not wait for a
            // password in a terminal.
            .env("SSH_ASKPASS_REQUIRE", "force");
        if env::var_os("SSH_ASKPASS").is_none() {
            command.env("SSH_ASKPASS", "/usr/bin/false");
        }

        let child = command.spawn();
        let mut child = child.map_err(|error| match error.kind() {
            ErrorKind::NotFound => End::Missing,
            _ => End::NotStarted(error),
        })?;
        if self.behind {
            // SAFETY: a plain system call about our own child.
            unsafe { libc::setpriority(libc::PRIO_PROCESS, child.id(), NICE) };
        }
        let mut pipes = Pipes::of(&mut child, self.input).map_err(|error| {
            stop(&mut child);
            End::NotStarted(error)
        })?;

        let end = Instant::now() + self.limit;
        let (mut out, mut err) = (Vec::new(), Lines::default());
        // Something that the program left behind can hold its output open. Then
        // the end of the program itself counts, after a short grace.
        let mut ended: Option<Instant> = None;
        loop {
            // Without output, usually the end is there, but a program can close
            // it early.
            let open = pipes.are_open();
            pipes.wait(if open { 20 } else { 1 });
            pipes.write();
            if pipes.read(|bytes| out.extend_from_slice(bytes), |bytes| err.add(bytes, self.say))
                && (self.enough)(&out)
            {
                if ended.is_none() {
                    stop(&mut child);
                }
                return Ok(out);
            }
            if ended.is_none() && matches!(child.try_wait(), Ok(Some(_))) {
                ended = Some(Instant::now());
                // What it wrote last can still be on its way.
                continue;
            }
            if let Some(ended) = ended {
                if !pipes.are_open() || ended.elapsed() > Duration::from_millis(300) {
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
        // The last line can miss its end.
        err.add(b"\n", self.say);
        if status.success() {
            return Ok(out);
        }
        let said = err.all.into();
        Err(End::Bad { status, out, said })
    }
}

/// The same command with the full path of its program.
fn found(command: &Command, path: &OsStr) -> Option<Command> {
    let program = Path::new(command.get_program());
    let full = if program.components().count() > 1 {
        program.to_path_buf()
    } else {
        let mut all = env::split_paths(path).map(|folder| folder.join(program));
        all.find(|file| {
            let info = file.metadata();
            info.is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
        })?
    };
    let mut same = Command::new(full);
    same.args(command.get_args());
    for (key, value) in command.get_envs() {
        match value {
            Some(value) => same.env(key, value),
            None => same.env_remove(key),
        };
    }
    if let Some(folder) = command.get_current_dir() {
        same.current_dir(folder);
    }
    Some(same)
}

/// Where a program of the user is.
pub fn find(program: &str) -> Option<std::path::PathBuf> {
    let full = found(&Command::new(program), &path())?;
    Some(std::path::PathBuf::from(full.get_program()))
}

/// An app from the Dock has a short `PATH` without the tools of the user.
fn path() -> OsString {
    let mut folders =
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    let home = home();
    for usual in [
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        home.join(".local/bin"),
        home.join(".nix-profile/bin"),
        "/usr/bin".into(),
        "/bin".into(),
    ] {
        if !folders.contains(&usual) {
            folders.push(usual);
        }
    }
    env::join_paths(folders).unwrap_or_default()
}

/// The ends of a program that are ours. One thread serves all of them, so
/// nothing waits for a helper that keeps them open after the program ended.
struct Pipes {
    input: Option<File>,
    /// What the program has yet to read.
    rest: Vec<u8>,
    out: Option<File>,
    err: Option<File>,
}

impl Pipes {
    fn of(child: &mut Child, rest: Vec<u8>) -> io::Result<Self> {
        Ok(Self {
            input: child.stdin.take().map(without_waiting).transpose()?,
            rest,
            out: child.stdout.take().map(without_waiting).transpose()?,
            err: child.stderr.take().map(without_waiting).transpose()?,
        })
    }

    /// The program can still say something.
    fn are_open(&self) -> bool {
        self.out.is_some() || self.err.is_some()
    }

    /// Until one of them has something to do, or for so many milliseconds.
    fn wait(&self, most: i32) {
        let ask = |pipe: &Option<File>, events| libc::pollfd {
            // The system leaves out what is below zero.
            fd: pipe.as_ref().map_or(-1, AsRawFd::as_raw_fd),
            events,
            revents: 0,
        };
        let mut all = [
            ask(&self.input, libc::POLLOUT),
            ask(&self.out, libc::POLLIN),
            ask(&self.err, libc::POLLIN),
        ];
        // SAFETY: the list has this many entries. An error only means that we
        // look earlier.
        unsafe { libc::poll(all.as_mut_ptr(), all.len() as libc::nfds_t, most) };
    }

    fn write(&mut self) {
        let Some(input) = &mut self.input else {
            return;
        };
        match input.write(&self.rest) {
            Ok(count) => drop(self.rest.drain(..count)),
            Err(error) if waits(&error) => return,
            // The program does not want more.
            Err(_) => self.rest.clear(),
        }
        if self.rest.is_empty() {
            // It sees the end of its input.
            self.input = None;
        }
    }

    /// Some of what is there, so that nothing keeps us from the time limit.
    /// Whether there was output.
    fn read(&mut self, out: impl FnOnce(&[u8]), err: impl FnOnce(&[u8])) -> bool {
        let said = next(&mut self.out, out);
        next(&mut self.err, err);
        said
    }
}

/// The same pipe, but reading and writing never wait.
fn without_waiting(pipe: impl Into<OwnedFd>) -> io::Result<File> {
    let pipe = File::from(pipe.into());
    // SAFETY: plain system calls about a pipe that we own.
    let done = unsafe {
        let flags = libc::fcntl(pipe.as_raw_fd(), libc::F_GETFL);
        libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK)
    };
    if done == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(pipe)
}

fn next(from: &mut Option<File>, to: impl FnOnce(&[u8])) -> bool {
    let mut buffer = [0; 64 * 1024];
    match from.as_mut().map(|from| from.read(&mut buffer)) {
        Some(Ok(count @ 1..)) => {
            to(&buffer[..count]);
            return true;
        }
        Some(Err(error)) if waits(&error) => {}
        // The end.
        _ => *from = None,
    }
    false
}

fn waits(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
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

/// The messages of a program, line by line. A program can write without an
/// end, so only the last ones stay.
#[derive(Default)]
struct Lines {
    all: VecDeque<String>,
    /// Of `all`.
    bytes: usize,
    rest: Vec<u8>,
}

impl Lines {
    fn add(&mut self, bytes: &[u8], say: &dyn Fn(&str)) {
        for &byte in bytes {
            // Progress goes back to the start of the same line.
            if byte != b'\n' && byte != b'\r' {
                if self.rest.len() < LONGEST {
                    self.rest.push(byte);
                }
                continue;
            }
            let line = String::from_utf8_lossy(&self.rest).trim().to_string();
            self.rest.clear();
            if line.is_empty() {
                continue;
            }
            say(&line);
            if byte == b'\n' {
                self.bytes += line.len();
                self.all.push_back(line);
            }
            while self.bytes > LARGEST {
                let first = self.all.pop_front();
                self.bytes -= first.map_or(self.bytes, |line| line.len());
            }
        }
    }
}

/// An error card has no colors.
fn strip(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let start = parts.next().unwrap_or_default().to_string();
    let texts = parts.filter_map(|part| part.split_once(|ch: char| ch.is_ascii_alphabetic()));
    start + &texts.map(|(_, text)| text).collect::<String>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, folder: Option<&str>, patience: Duration) -> Result<String, Problem> {
        let args = ["-c".to_string(), script.to_string()];
        output_for("/bin/sh", &args, folder, &Cancel::default(), patience)
    }

    // spec: docs/specs/clipboard.md#9
    #[test]
    fn the_whole_output_or_none() {
        let print = |bytes: usize, most: usize| {
            let mut command = Command::new("/usr/bin/head");
            command.args(["-c", &bytes.to_string(), "/dev/zero"]);
            whole(command, most, &Cancel::default()).map(|out| out.len())
        };
        let large = LARGEST * 3;
        assert_eq!(print(large, large), Ok(large));
        assert!(print(large + 1, large).is_err());
        assert!(whole(Command::new("/usr/bin/false"), 9, &Cancel::default()).is_err());
    }

    /// Code of ours in the new process would copy the whole app at each start.
    #[test]
    fn a_program_starts_without_a_copy_of_the_app() {
        let mine = include_str!("run.rs").split("mod tests").next();
        let git = include_str!("git/run.rs");
        let copies = concat!("pre", "_exec");
        assert!(!mine.expect("the code").contains(copies) && !git.contains(copies));

        let mut bare = Command::new("sh");
        bare.arg("-c").env("A", "1").env_remove("B").current_dir("/");
        let same = found(&bare, OsStr::new("/nowhere:/bin")).expect("it is there");
        assert_eq!(same.get_program(), "/bin/sh");
        assert_eq!(same.get_envs().count(), 2);
        assert_eq!(same.get_current_dir(), Some(Path::new("/")));
        assert!(found(&Command::new("sh"), OsStr::new("/nowhere")).is_none());
    }

    // spec: docs/specs/checkouts.md#10
    /// In a terminal of the command line, ssh must not wait for a password.
    #[test]
    fn nothing_asks_for_a_password() {
        let said = sh("echo $SSH_ASKPASS_REQUIRE $SSH_ASKPASS", None, PATIENCE);
        assert!(said.expect("it works").starts_with("force /"));
    }

    #[test]
    fn it_prints_in_the_folder_and_fails_with_a_reason() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = folder.path().canonicalize().expect("a path");
        let place = place.to_string_lossy();
        let said = sh("pwd -P", Some(&place), PATIENCE).expect("it works");
        assert_eq!(said.trim(), place);
        let failed = sh("echo no; printf '\\033[31mbad\\033[0m tide' >&2; exit 3", None, PATIENCE);
        let problem = failed.expect_err("it fails");
        assert_eq!(problem.cause.as_deref(), Some("bad tide"));
        let gone = sh("true", Some("/no/such/folder"), PATIENCE);
        assert!(gone.expect_err("no folder").to_string().contains("gone"));
        let missing = output("no-such-tool", &[], None, &Cancel::default());
        assert!(missing.expect_err("no tool").to_string().contains("not installed"));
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

    /// Someone who listens on would need a thread for as long as the helper
    /// lives.
    #[test]
    fn nobody_listens_to_a_helper_that_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = folder.path().to_str().expect("a path");
        let helper = "trap '' PIPE; until test -f go; do sleep 0.05; done; \
                      echo tide; echo $? > new; mv new told";
        sh(&format!("({helper}) &"), Some(place), PATIENCE).expect("it works");
        std::fs::write(folder.path().join("go"), "").expect("writable");
        let start = Instant::now();
        let told = loop {
            if let Ok(told) = std::fs::read_to_string(folder.path().join("told")) {
                break told;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "it ends");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_ne!(told.trim(), "0", "someone still reads its output");
    }

    #[test]
    fn a_program_gets_all_of_a_long_input() {
        let task = |program: &str, input: Vec<u8>| Task {
            input,
            ..Task::new(Command::new(program), PATIENCE)
        };
        let long = (0..1 << 20).map(|n| (n % 251) as u8).collect::<Vec<_>>();
        assert!(task("cat", long.clone()).run().expect("it reads") == long);
        assert!(task("true", long).run().expect("it reads nothing").is_empty());
    }

    #[test]
    fn endless_messages_do_not_fill_the_memory() {
        let mut lines = Lines::default();
        let line = [&[b'a'; 99][..], b"\n"].concat();
        for _ in 0..3 * LARGEST / line.len() {
            lines.add(&line, &|_| {});
        }
        lines.add(b"last\n", &|_| {});
        let kept = lines.all.iter().map(String::len).sum::<usize>();
        assert!(kept <= LARGEST && kept > LARGEST / 2, "{kept}");
        assert_eq!(lines.all.back().map(String::as_str), Some("last"));
        lines.add(&vec![b'a'; 3 * LARGEST], &|_| {});
        assert_eq!(lines.rest.len(), LONGEST);
    }
}
