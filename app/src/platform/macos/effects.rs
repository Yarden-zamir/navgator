//! What an action asks of the system: open an address, copy, run a program.

use super::{panel::is_offscreen, process::cache_folder};
use gpui::{App, ClipboardItem};
use navgator_core::{plugin::Effect, problem::Problem};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

static PERFORMED: Mutex<Vec<Effect>> = Mutex::new(Vec::new());

/// The effects that a test would have caused, since the last call.
pub fn performed() -> Vec<Effect> {
    std::mem::take(&mut PERFORMED.lock().expect("no thread panics with the lock"))
}

/// Do it, and say how it went. `done` comes from any thread.
pub fn perform(
    effect: Effect,
    terminal: Option<Vec<String>>,
    cx: &mut App,
    done: impl FnOnce(Result<String, Problem>) + Send + 'static,
) {
    if is_offscreen() {
        PERFORMED
            .lock()
            .expect("no thread panics with the lock")
            .push(effect);
        return done(Ok(String::new()));
    }
    match effect {
        Effect::OpenUrl(url) => {
            cx.open_url(&url);
            done(Ok(String::new()));
        }
        Effect::Copy(text) => {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            done(Ok(String::new()));
        }
        // A program may take its time, so it gets a thread of its own.
        effect => {
            std::thread::spawn(move || done(run(&effect, terminal).map(|()| String::new())));
        }
    }
}

fn run(effect: &Effect, terminal: Option<Vec<String>>) -> Result<(), Problem> {
    match effect {
        Effect::Launch {
            program,
            args,
            folder,
        } => launch(program, args, folder.as_deref()),
        Effect::Terminal {
            program,
            args,
            folder,
        } => {
            let text = match program {
                Some(program) => script(program, args, folder.as_deref()),
                None => shell_script(folder.as_deref().unwrap_or("~")),
            };
            in_terminal(&text, terminal)
        }
        // `perform` and the shell did these.
        Effect::OpenUrl(_) | Effect::Copy(_) | Effect::Action(_) => Ok(()),
    }
}

/// Run a program to its end. Its last words explain a failure.
fn launch(program: &str, args: &[String], folder: Option<&str>) -> Result<(), Problem> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    if let Some(folder) = folder {
        if !Path::new(folder).is_dir() {
            return Err(Problem::new(format!("Cannot run {program}"))
                .because(format!("The folder {folder} is gone.")));
        }
        command.current_dir(folder);
    }
    let output = command.output().map_err(|error| {
        let title = if error.kind() == std::io::ErrorKind::NotFound {
            format!("{program} is not installed")
        } else {
            format!("Cannot run {program}")
        };
        Problem::new(title).because(error)
    })?;
    if output.status.success() {
        return Ok(());
    }
    let said = [&output.stderr, &output.stdout]
        .into_iter()
        .map(|text| String::from_utf8_lossy(text).trim().to_string())
        .find(|text| !text.is_empty());
    let lines = said.unwrap_or_else(|| output.status.to_string());
    let last = lines.lines().rev().take(12).collect::<Vec<_>>();
    let last = last.into_iter().rev().collect::<Vec<_>>().join("\n");
    Err(Problem::new(format!("{program} failed"))
        .because(last)
        .try_again())
}

fn in_terminal(text: &str, template: Option<Vec<String>>) -> Result<(), Problem> {
    let script = write_script(text)?;
    let template = template.unwrap_or_else(default_terminal);
    let mut parts = template
        .iter()
        .map(|part| part.replace("{script}", &script.to_string_lossy()));
    let program = parts.next().ok_or_else(|| {
        Problem::new("There is no terminal to open").because("app.terminal in the config is empty")
    })?;
    launch(&program, &parts.collect::<Vec<_>>(), None)
}

fn default_terminal() -> Vec<String> {
    let parts: &[&str] = if Path::new("/Applications/Ghostty.app").exists() {
        &["open", "-na", "Ghostty", "--args", "-e", "{script}"]
    } else {
        &["open", "-a", "Terminal", "{script}"]
    };
    parts.iter().map(ToString::to_string).collect()
}

/// A script that removes itself, then runs the command in a login shell, so
/// tools from the user's PATH work.
fn write_script(text: &str) -> Result<PathBuf, Problem> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = cache_folder().join("terminal");
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("{}-{number}.command", process::id()));
    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&path, text))
        .and_then(|()| fs::set_permissions(&path, fs::Permissions::from_mode(0o700)))
        .map_err(|error| {
            Problem::new("Cannot prepare the terminal")
                .because(format!("{}: {error}", path.display()))
        })?;
    Ok(path)
}

fn shell_script(folder: &str) -> String {
    format!(
        "#!/bin/zsh -l\nrm -f -- \"$0\"\ncd -- {} || {{ read -r; exit 1; }}\nexec \"${{SHELL:-/bin/zsh}}\" -l\n",
        shell_quote(folder)
    )
}

fn script(command: &str, args: &[String], dir: Option<&str>) -> String {
    let line = std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" ");
    let cd = dir.map_or_else(String::new, |dir| {
        format!("cd -- {} || {{ read -r; exit 1; }}\n", shell_quote(dir))
    });
    // Keep the window open after an error, so its text can be read.
    format!(
        "#!/bin/zsh -li\nrm -f -- \"$0\"\n{cd}{line}\ncode=$?\nif (( code )); then\n  print \"\\nExited with $code. Press Return to close.\"\n  read -r\nfi\nexit $code\n"
    )
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_scripts_quote_every_part() {
        let text = script(
            "claude",
            &["it's", "$(rm -rf x)"].map(str::to_string),
            Some("/tmp/a b"),
        );
        assert!(text.contains("cd -- '/tmp/a b' || "));
        assert!(
            text.contains("\n'claude' 'it'\\''s' '$(rm -rf x)'\ncode=$?\n"),
            "{text}"
        );
    }

    #[test]
    fn navigate_leaves_a_shell_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("navgator it's {}", process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        let script = folder.join("go.command");
        fs::write(&script, shell_script(&folder.to_string_lossy())).expect("the script");
        // A shell that only says where it is.
        let shell = folder.join("shell");
        fs::write(&shell, "#!/bin/sh\npwd -P\n").expect("the shell");
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).expect("runnable");
        let output = process::Command::new("/bin/zsh")
            .arg("-f")
            .arg(&script)
            .env("SHELL", &shell)
            .output()
            .expect("zsh runs");
        let real = fs::canonicalize(&folder).expect("the folder");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            real.to_string_lossy()
        );
        assert!(!script.exists(), "the script removes itself");
        fs::remove_dir_all(&folder).expect("clean up");
    }

    #[test]
    fn a_failure_says_what_the_program_said() {
        let sh = |text: &str| launch("/bin/sh", &["-c".to_string(), text.to_string()], None);
        assert!(sh("exit 0").is_ok());
        let problem = sh("echo no such tool >&2; exit 3").expect_err("it fails");
        assert_eq!(problem.cause.as_deref(), Some("no such tool"));
        let problem = launch("no-such-program", &[], None).expect_err("it is missing");
        assert!(problem.title.contains("not installed"), "{problem}");
        let problem = launch("/bin/ls", &[], Some("/no/such/folder")).expect_err("no folder");
        assert!(problem.to_string().contains("gone"), "{problem}");
    }
}
