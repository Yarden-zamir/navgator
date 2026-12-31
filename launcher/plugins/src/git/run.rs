//! Runs git, or a program in its place, without ever waiting forever.

use crate::run::{End, Task};
use navgator_core::{plugin::Cancel, problem::Problem};
use std::{
    fmt::Display,
    path::Path,
    process::{Command, ExitStatus},
    time::Duration,
};

/// A look at a repo on this disk. A huge one can need some seconds.
const QUICK: Duration = Duration::from_secs(20);
/// The same with a low priority. A slower one is not worth its work.
const BEHIND: Duration = Duration::from_secs(30);
/// Anything that talks to a server or writes many files.
const LONG: Duration = Duration::from_secs(20 * 60);

/// Why there is no result. The text is for the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub cause: String,
    pub cancelled: bool,
}

impl<T: Display> From<T> for Failed {
    fn from(cause: T) -> Self {
        Self { cause: cause.to_string(), cancelled: false }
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
        let problem = Problem::new(title).because(&self.cause);
        if NETWORK.iter().any(|sign| self.cause.contains(sign)) {
            problem.try_again()
        } else {
            problem
        }
    }
}

/// `Err` when the user pressed Stop.
pub fn go_on(cancel: &Cancel) -> Result<(), Failed> {
    if cancel.is_cancelled() {
        return Err(Failed { cancelled: true, ..Failed::from("Stopped") });
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Git<'a> {
    folder: &'a Path,
    cancel: Option<&'a Cancel>,
    index: Option<&'a Path>,
    input: &'a str,
}

impl<'a> Git<'a> {
    /// `folder` is a checkout or a git folder.
    pub fn at(folder: &'a Path) -> Self {
        Self { folder, cancel: None, index: None, input: "" }
    }

    /// Stop the program when nobody waits any more.
    pub fn until(self, cancel: &'a Cancel) -> Self {
        Self { cancel: Some(cancel), ..self }
    }

    /// Use this index in place of the one of the checkout.
    pub fn with_index(self, index: &'a Path) -> Self {
        Self { index: Some(index), ..self }
    }

    /// What git reads. With `--stdin` there is no limit for the number of names,
    /// while macOS allows 1 MB in a command.
    pub fn given(self, input: &'a str) -> Self {
        Self { input, ..self }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(self.folder).args(args).env_remove("GIT_INDEX_FILE");
        if let Some(index) = self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        command
    }

    /// What git prints.
    pub fn read(&self, args: &[&str]) -> Result<String, Failed> {
        let task = task(self.command(args), QUICK, self.cancel, &|_| {});
        let out = run(Task { input: self.input.into(), ..task })?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// The only line that git prints.
    pub fn line(&self, args: &[&str]) -> Result<String, Failed> {
        self.read(args).map(|text| text.trim().to_string())
    }

    /// The names that git prints with `-z`.
    pub fn names(&self, args: &[&str]) -> Result<Vec<String>, Failed> {
        let text = self.read(args)?;
        Ok(text.split('\0').filter(|name| !name.is_empty()).map(str::to_string).collect())
    }

    /// The id of the commit that `name` leads to.
    pub fn commit(&self, name: &str) -> Result<String, Failed> {
        self.line(&["rev-parse", "--verify", &format!("{name}^{{commit}}")])
    }

    /// How many commits `which` means, in the words of `git rev-list`.
    pub fn count(&self, which: &[&str]) -> Result<usize, Failed> {
        let count = self.line(&[&["rev-list", "--count"], which].concat())?;
        count.parse().map_err(|_| format!("git counted {count:?} commits").into())
    }

    /// Whether git prints anything. It ends at the first output, and it lets
    /// others go first.
    pub fn says_anything(&self, args: &[&str]) -> Result<bool, Failed> {
        let task = Task {
            enough: &|out| !out.is_empty(),
            behind: true,
            ..task(self.command(args), BEHIND, self.cancel, &|_| {})
        };
        run(task).map(|out| !out.is_empty())
    }

    /// Change something small.
    pub fn set(&self, args: &[&str]) -> Result<(), Failed> {
        self.read(args).map(drop)
    }

    /// Do something that can take long, and tell each line of news.
    pub fn work(&self, args: &[&str], say: &dyn Fn(&str)) -> Result<(), Failed> {
        let task = task(self.command(args), LONG, self.cancel, say);
        run(Task { input: self.input.into(), ..task }).map(drop)
    }
}

/// Run a program that takes the place of git.
pub fn program(
    program: &Path,
    args: &[String],
    folder: &Path,
    say: &dyn Fn(&str),
) -> Result<(), Failed> {
    let mut command = Command::new(program);
    command.args(args).current_dir(folder).env_remove("GIT_INDEX_FILE");
    run(task(command, LONG, None, say)).map(drop)
}

fn task<'a>(
    command: Command,
    limit: Duration,
    cancel: Option<&'a Cancel>,
    say: &'a dyn Fn(&str),
) -> Task<'a> {
    Task { command, limit, cancel, say, enough: &|_| false, behind: false, input: Vec::new() }
}

fn run(mut task: Task) -> Result<Vec<u8>, Failed> {
    let program = task.command.get_program().to_string_lossy().into_owned();
    let limit = task.limit.as_secs();
    prepare(&mut task.command);
    task.run().map_err(|end| Failed {
        cancelled: matches!(end, End::Cancelled),
        cause: match end {
            End::Missing => format!("{program} is not installed, or not in a usual place"),
            End::NotStarted(error) => format!("Cannot start {program}: {error}"),
            End::Cancelled => "Stopped".to_string(),
            End::Slow => format!("{program} took longer than {limit} seconds"),
            End::Bad { status, said, .. } => cause(&program, status, &said),
        },
    })
}

fn prepare(command: &mut Command) {
    command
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
        command.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
    }
}

/// What the messages of a program say about its end.
fn cause(program: &str, status: ExitStatus, said: &[String]) -> String {
    let lines = said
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Mutex, time::Instant};

    fn shell(script: &str, limit: Duration, cancel: Option<&Cancel>) -> Result<String, Failed> {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let out = run(task(command, limit, cancel, &|_| {}))?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    // spec: docs/specs/checkouts.md#10
    #[test]
    fn a_program_cannot_hang_the_app() {
        let start = Instant::now();
        let limit = Duration::from_millis(200);
        for script in ["sleep 20", "exec >&- 2>&-; sleep 20", "sleep 20 | cat"] {
            let failed = shell(script, limit, None).expect_err(script);
            assert!(failed.cause.contains("longer"), "{failed:?}");
        }
        // It ended well, but left something behind that holds the output.
        assert_eq!(shell("sleep 20 & echo hi", QUICK, None).as_deref(), Ok("hi\n"));
        let cancel = Cancel::default();
        cancel.cancel();
        let failed = shell("sleep 20", QUICK, Some(&cancel)).expect_err("cancelled");
        assert!(failed.cancelled);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_cause_is_what_the_program_said() {
        let failed = shell("echo 'fatal: no' >&2; echo 'hint: x' >&2; exit 3", QUICK, None);
        assert_eq!(failed.expect_err("it failed").cause, "no");
        let silent = shell("exit 3", QUICK, None).expect_err("it failed");
        assert!(silent.cause.contains("said nothing"));
        let missing = run(task(Command::new("no-such-tool"), QUICK, None, &|_| {}));
        assert!(missing.expect_err("missing").cause.contains("not installed"));
    }

    /// Code of ours in the new process would copy the whole app at each start.
    #[test]
    fn git_starts_without_a_copy_of_the_app() {
        let mine = include_str!("run.rs").split("mod tests").next().expect("the code");
        assert!(!mine.contains(concat!("pre", "_exec")));
    }

    #[test]
    fn progress_comes_line_by_line() {
        let said = Mutex::new(Vec::new());
        let mut command = Command::new("sh");
        command.args(["-c", "printf '10%%\\r20%%\\rdone\\n' >&2"]);
        let say = |line: &str| said.lock().expect("no panic").push(line.to_string());
        run(task(command, QUICK, None, &say)).expect("it works");
        assert_eq!(*said.lock().expect("no panic"), ["10%", "20%", "done"]);
    }
}
