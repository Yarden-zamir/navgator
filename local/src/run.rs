//! Runs a program and gives back what it printed.

use navgator_core::{plugin::Cancel, problem::Problem};
use std::{
    io::{ErrorKind, Read},
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// A preview that takes longer is no preview.
const PATIENCE: Duration = Duration::from_secs(20);
/// More than anyone reads.
const LARGEST: u64 = 1 << 20;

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
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // What it starts ends with it.
        .process_group(0)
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
    let mut child = command.spawn().map_err(|error| match error.kind() {
        ErrorKind::NotFound => Problem::new(format!("{program} is not installed")),
        _ => problem().because(error),
    })?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            // What came before an error of the pipe still counts.
            if let Some(pipe) = pipe {
                let _ = pipe.take(LARGEST).read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let err = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let start = Instant::now();
    // The pipes close when it ends, or when it wrote more than we read.
    let stopped = loop {
        if cancel.is_cancelled() {
            break Some("Stopped".to_string());
        }
        if start.elapsed() > patience {
            break Some(format!("No end after {} seconds", patience.as_secs()));
        }
        if out.is_finished() && err.is_finished() {
            break None;
        }
        thread::sleep(Duration::from_millis(5));
    };
    if stopped.is_some() {
        end(&child);
    }
    let status = child.wait().map_err(|error| problem().because(error))?;
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    if let Some(why) = stopped {
        return Err(problem().because(why).try_again());
    }
    // With a full pipe, the end of the program is ours.
    if status.success() || out.len() as u64 >= LARGEST {
        return Ok(out);
    }
    let said = [err, out].into_iter().find(|text| !text.trim().is_empty());
    let said = said.unwrap_or_else(|| status.to_string());
    let last = said.trim().lines().rev().take(8).collect::<Vec<_>>();
    let last = last.into_iter().rev().collect::<Vec<_>>().join("\n");
    Err(problem().because(strip(&last)).try_again())
}

fn end(child: &std::process::Child) {
    // SAFETY: the child leads a group of its own, and nobody waited for it yet,
    // so its number cannot belong to someone else.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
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
        let cancel = Cancel::default();
        cancel.cancel();
        assert!(output("/bin/sleep", &["30".to_string()], None, &cancel).is_err());
        let endless = sh("yes", None, PATIENCE).expect("enough to read");
        assert_eq!(endless.len() as u64, LARGEST);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
