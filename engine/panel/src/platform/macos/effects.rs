//! What an action asks of the system: open an address, copy, run a program.

use super::{editor, panel::is_offscreen, paste, process::cache_folder};
use gpui::{App, ClipboardItem};
use navgator_core::{plugin::Effect, problem::Problem, words::for_shell};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use std::{
    fs::{self, File},
    io::Write,
    os::unix::{
        fs::{DirBuilderExt, FileExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex,
    },
    time::Duration,
};

static PERFORMED: Mutex<Vec<Effect>> = Mutex::new(Vec::new());
static STAY_OPEN: AtomicBool = AtomicBool::new(false);

/// For tests: from now on the programs do not end, as an editor whose window
/// is open.
pub fn stay_open(open: bool) {
    STAY_OPEN.store(open, Ordering::SeqCst);
}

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
        let program = matches!(effect, Effect::Launch { .. } | Effect::Terminal { .. });
        PERFORMED.lock().expect("no thread panics with the lock").push(effect);
        if !program || !STAY_OPEN.load(Ordering::SeqCst) {
            done(Ok(String::new()));
        }
        return;
    }
    match effect {
        Effect::Copy(text) => {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            done(Ok(String::new()));
        }
        Effect::Hand { what, paste } => done(paste::hand(&what, paste)),
        // It can take an app many seconds to start, and the panel must not wait
        // for that. The plugin looked whether the app is there.
        Effect::OpenUrl(url) if url.starts_with("file://") && url.ends_with(".app/") => {
            done(Ok(String::new()));
            std::thread::spawn(move || {
                if let Err(problem) = open(&url) {
                    eprintln!("{problem}");
                }
            });
        }
        // macOS can hold up a start until the user allows it, and the program
        // may run as long as it likes. So it gets a thread of its own, and only
        // this thread waits for it: quitting the app leaves it alone.
        effect => {
            std::thread::spawn(move || done(run(&effect, terminal).map(|()| String::new())));
        }
    }
}

fn run(effect: &Effect, terminal: Option<Vec<String>>) -> Result<(), Problem> {
    match effect {
        Effect::Launch { program, args, folder } => launch(program, args, folder.as_deref()),
        Effect::Terminal { program, args, folder } => {
            let text = match program {
                Some(program) => script(program, args, folder.as_deref()),
                None => shell_script(folder.as_deref().unwrap_or("~")),
            };
            in_terminal(&text, terminal)
        }
        Effect::Edit { path, line } => {
            let (program, args) = editor::command(path, *line);
            launch(&program.to_string_lossy(), &args, None)
        }
        Effect::OpenUrl(url) => open(url),
        // `perform` and the shell did these.
        Effect::Copy(_)
        | Effect::Hand { .. }
        | Effect::Action(_)
        | Effect::Search(_)
        | Effect::Set { .. } => Ok(()),
    }
}

/// In the app that the user chose for such an address.
fn open(url: &str) -> Result<(), Problem> {
    let opened = autoreleasepool(|_| {
        let url = NSURL::URLWithString(&NSString::from_str(url));
        url.is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
    });
    opened.then_some(()).ok_or_else(|| {
        Problem::new("Cannot open the address").because(format!("No app on this Mac opens {url}"))
    })
}

/// Takes what a program says. A pipe would end the program when the app quits
/// first, and keep a thread when the program leaves a helper behind. Nobody
/// else sees the file, and it goes with the last one who has it open.
fn paper() -> std::io::Result<File> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = cache_folder().join("said");
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("{}-{number}", process::id()));
    fs::create_dir_all(&folder)?;
    let mut options = File::options();
    // Several programs can write into it, so each one adds to the end.
    let file = options.read(true).append(true).create(true).open(&path)?;
    fs::remove_file(&path)?;
    Ok(file)
}

/// The end of it, which is enough for the last lines.
fn read_end(paper: &File) -> String {
    const MOST: u64 = 16 * 1024;
    let size = paper.metadata().map_or(0, |about| about.len());
    let mut bytes = vec![0; size.min(MOST) as usize];
    // A message that cannot be read is no message.
    let count = paper.read_at(&mut bytes, size.saturating_sub(MOST));
    bytes.truncate(count.unwrap_or(0));
    String::from_utf8_lossy(&bytes).trim().to_string()
}

/// Run a program to its end, whenever that is. Its last words explain a
/// failure.
fn launch(program: &str, args: &[String], folder: Option<&str>) -> Result<(), Problem> {
    let cannot = || Problem::new(format!("Cannot run {program}"));
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    if let Some(folder) = folder {
        if !Path::new(folder).is_dir() {
            return Err(cannot().because(format!("The folder {folder} is gone.")));
        }
        command.current_dir(folder);
    }
    let papers = paper().and_then(|out| {
        let err = paper()?;
        // Not in the group of the app, which macOS can end as a whole.
        command.process_group(0).stdout(out.try_clone()?).stderr(err.try_clone()?);
        Ok([err, out])
    });
    let papers = papers.map_err(|error| cannot().because(error))?;
    let status = command.status().map_err(|error| {
        let missing = error.kind() == std::io::ErrorKind::NotFound;
        let problem =
            if missing { Problem::new(format!("{program} is not installed")) } else { cannot() };
        problem.because(error)
    })?;
    if status.success() {
        return Ok(());
    }
    let said = papers.iter().map(read_end).find(|text| !text.is_empty());
    let lines = said.unwrap_or_else(|| status.to_string());
    let lines = lines.lines().collect::<Vec<_>>();
    let last = lines[lines.len().saturating_sub(12)..].join("\n");
    Err(Problem::new(format!("{program} failed")).because(last).try_again())
}

fn in_terminal(text: &str, template: Option<Vec<String>>) -> Result<(), Problem> {
    let script = write_script(text)?;
    let template = template.unwrap_or_else(default_terminal);
    let mut parts = template.iter().map(|part| part.replace("{script}", &script.to_string_lossy()));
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

/// A terminal can need long to open its script: macOS asks the user, or the app
/// starts for the first time. After this, nobody opens it any more.
const OPENS: Duration = Duration::from_secs(10 * 60);

fn scripts() -> PathBuf {
    cache_folder().join("terminal")
}

/// A script that removes itself, then runs the command in a login shell, so
/// tools from the user's PATH work.
fn write_script(text: &str) -> Result<PathBuf, Problem> {
    let path = write_script_in(&scripts(), text)?;
    // The terminal may never open it.
    std::thread::spawn(|| {
        std::thread::sleep(OPENS + Duration::from_secs(1));
        forget_scripts();
    });
    Ok(path)
}

/// It can hold what is private, such as a command of the shell history.
fn write_script_in(folder: &Path, text: &str) -> Result<PathBuf, Problem> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!("{}-{number}.command", process::id()));
    let mut options = File::options();
    options.write(true).create(true).truncate(true).mode(0o700);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .and_then(|()| options.open(&path)?.write_all(text.as_bytes()))
        .map_err(|error| {
            Problem::new("Cannot prepare the terminal")
                .because(format!("{}: {error}", path.display()))
        })?;
    Ok(path)
}

/// Remove the scripts that no terminal opened.
pub(super) fn forget_scripts() {
    forget_scripts_in(&scripts());
}

fn forget_scripts_in(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let made = entry.metadata().and_then(|about| about.modified());
        // One from the future is new.
        let old = made.is_ok_and(|made| made.elapsed().is_ok_and(|age| age > OPENS));
        if old && path.extension().is_some_and(|end| end == "command") {
            // It can have removed itself just now.
            let _ = fs::remove_file(path);
        }
    }
}

fn shell_script(folder: &str) -> String {
    format!(
        "#!/bin/zsh -l\nrm -f -- \"$0\"\ncd -- {} || {{ read -r; exit 1; }}\nexec \"${{SHELL:-/bin/zsh}}\" -l\n",
        for_shell(folder)
    )
}

fn script(command: &str, args: &[String], dir: Option<&str>) -> String {
    let parts = std::iter::once(command).chain(args.iter().map(String::as_str));
    let line = parts.map(for_shell).collect::<Vec<_>>().join(" ");
    let cd = dir.map_or_else(String::new, |dir| {
        format!("cd -- {} || {{ read -r; exit 1; }}\n", for_shell(dir))
    });
    // Keep the window open after an error, so its text can be read.
    format!(
        "#!/bin/zsh -li\nrm -f -- \"$0\"\n{cd}{line}\ncode=$?\nif (( code )); then\n  print \"\\nExited with $code. Press Return to close.\"\n  read -r\nfi\nexit $code\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, time::SystemTime};

    // spec: docs/specs/user-data.md#11
    #[test]
    fn a_script_that_no_terminal_opened_goes_in_time() {
        let folder = std::env::temp_dir().join(format!("engine scripts {}", process::id()));
        let write = |text: &str| write_script_in(&folder, text).expect("written");
        let (old, new) = (write("echo lantern"), write("echo tide"));
        let other = folder.join("notes.txt");
        fs::write(&other, "not ours").expect("written");
        let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
        assert_eq!((mode(&folder), mode(&old)), (0o700, 0o700));
        let age = |path: &Path, age: Duration| {
            let file = File::options().write(true).open(path).expect("a file");
            file.set_modified(SystemTime::now() - age).expect("a date");
        };
        let minute = Duration::from_secs(60);
        age(&old, OPENS + minute);
        age(&other, OPENS + minute);
        age(&new, OPENS - minute);
        forget_scripts_in(&folder);
        assert!(!old.exists() && new.exists() && other.exists());
        fs::remove_dir_all(&folder).expect("clean up");
        forget_scripts_in(&folder);
    }

    // spec: docs/specs/strangers.md#7
    #[test]
    fn terminal_scripts_quote_every_part() {
        let text = script("claude", &["it's", "$(rm -rf x)"].map(str::to_string), Some("/tmp/a b"));
        assert!(text.contains("cd -- '/tmp/a b' || "));
        assert!(text.contains("\n'claude' 'it'\\''s' '$(rm -rf x)'\ncode=$?\n"), "{text}");
    }

    #[test]
    fn navigate_leaves_a_shell_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("engine it's {}", process::id()));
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
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), real.to_string_lossy());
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

    /// The program ends before the helper that it leaves behind, and the helper
    /// can still write when the app is gone.
    #[test]
    fn a_helper_that_stays_holds_up_nobody() {
        let folder = std::env::temp_dir().join(format!("engine helper {}", process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        let text = "(until test -f go; do sleep 0.05; done; echo tide; echo $? > new; \
                    mv new told) & exit 0";
        let args = ["-c".to_string(), text.to_string()];
        launch("/bin/sh", &args, folder.to_str()).expect("the program itself ended well");
        assert!(!folder.join("told").exists(), "the helper still waits");
        fs::write(folder.join("go"), "").expect("writable");
        let start = std::time::Instant::now();
        let told = loop {
            if let Ok(told) = fs::read_to_string(folder.join("told")) {
                break told;
            }
            assert!(start.elapsed().as_secs() < 60, "it ends");
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!(told.trim(), "0", "nothing breaks when it writes");
        fs::remove_dir_all(&folder).expect("clean up");
    }
}
