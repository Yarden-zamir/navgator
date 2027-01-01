//! One app process, and the socket on which the shell talks to it.

// spec: docs/specs/panel.md

use crate::shell::Request;
use navgator_core::{
    problem::Problem,
    remote::{self, Reply},
};
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::mpsc::channel,
    time::Duration,
};
use tokio::sync::mpsc::UnboundedSender;

const LIMIT: u64 = 16 * 1024;

/// The right to be the one app. The system takes it back when the process
/// ends, also after a crash.
pub struct Ownership(#[allow(dead_code)] fs::File);

fn problem(title: &str, path: &Path, error: impl std::fmt::Display) -> Problem {
    Problem::new(title).because(format!("{}: {error}", path.display()))
}

/// `None` when another process is the app.
pub fn own(path: &Path) -> Result<Option<Ownership>, Problem> {
    let failed = |error: std::io::Error| problem("Cannot start the app", path, error);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(failed)?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Ownership(file))),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(failed(error)),
    }
}

/// Ask the running app. `None` when no app runs.
pub fn send(path: &Path, request: &remote::Request) -> Result<Option<Reply>, Problem> {
    let stream = match UnixStream::connect(path) {
        Ok(stream) => stream,
        Err(error) => match error.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => return Ok(None),
            _ => return Err(navgator_mac::remote::silent(path, error)),
        },
    };
    navgator_mac::remote::ask(stream, path, request, Some(Duration::from_secs(5))).map(Some)
}

/// Take requests from other processes.
pub fn listen(path: &Path, requests: UnboundedSender<Request>) -> Result<(), Problem> {
    let failed = |error: std::io::Error| problem("The shell cannot reach the app", path, error);
    // This process owns the app, so an old socket file is a leftover.
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(failed(error)),
        _ => {}
    }
    let listener = UnixListener::bind(path).map_err(failed)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(failed)?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let requests = requests.clone();
            // A pick waits for the user and must not stop the others.
            std::thread::spawn(move || serve(stream, &requests));
        }
    });
    Ok(())
}

fn serve(mut stream: UnixStream, requests: &UnboundedSender<Request>) {
    // macOS refuses a timeout on a stream that the sender already closed. Its
    // text is complete then, so the read cannot wait.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let reply = read(&stream).map_or_else(Reply::Failed, |request| {
        let (answer, wait) = channel();
        // The sender may be gone by now.
        let answer = Box::new(move |reply| drop(answer.send(reply)));
        match requests.send(Request::from_remote(request, answer)) {
            // Without an answer, the user did not choose.
            Ok(()) => wait.recv().unwrap_or(Reply::Cancelled),
            Err(_) => Reply::Failed(Problem::new("The app is closing")),
        }
    });
    let text = serde_json::to_string(&reply).expect("a reply is JSON");
    // A sender that is gone needs no answer.
    let _ = writeln!(stream, "{text}");
}

fn read(stream: &UnixStream) -> Result<remote::Request, Problem> {
    let mut line = String::new();
    BufReader::new(stream.take(LIMIT))
        .read_line(&mut line)
        .map_err(|error| Problem::new("Cannot read the request").because(error))?;
    serde_json::from_str(&line)
        .map_err(|error| Problem::new("The app does not know this request").because(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{until, Desk};

    // spec: docs/specs/panel.md#6,7
    #[test]
    fn one_process_is_the_app_and_answers_the_others() {
        use remote::Request::*;
        let desk = Desk::new();
        let (path, lock) = (desk.path("s"), desk.path("lock"));
        let owner = own(&lock).unwrap().expect("it is free");
        assert!(own(&lock).unwrap().is_none());
        assert_eq!(send(&path, &Show), Ok(None), "no app runs");
        let (requests, mut incoming) = tokio::sync::mpsc::unbounded_channel();
        listen(&path, requests).unwrap();
        let app = std::thread::spawn(move || {
            for seen in 1.. {
                match incoming.blocking_recv().unwrap() {
                    // Dropping the answer is what a dismissed panel does.
                    Request::Pick { text, answer } if text == "tide" => {
                        answer(Reply::Picked("/tide".to_string()));
                    }
                    Request::Make { near, answer, .. } => answer(Reply::Made(near.unwrap())),
                    Request::Quit => return seen,
                    _ => {}
                }
            }
            0
        });
        let hang_up = |text: &[u8], read: bool| {
            let mut stream = UnixStream::connect(&path).unwrap();
            stream.write_all(text).unwrap();
            let mut answer = String::new();
            read.then(|| stream.read_to_string(&mut answer).unwrap());
            answer
        };
        // One that hangs up without waiting still arrives.
        hang_up(b"\"toggle\"\n", false);
        assert!(hang_up(b"\"dance\"\n", true).contains("does not know"));
        let text = "reef".to_string();
        for (request, reply) in [
            (Pick { query: "tide".to_string() }, Reply::Picked("/tide".to_string())),
            (Pick { query: text.clone() }, Reply::Cancelled),
            (Make { text, path: Some("/code".to_string()) }, Reply::Made("/code".to_string())),
            (Show, Reply::Opened),
        ] {
            assert_eq!(send(&path, &request), Ok(Some(reply)));
        }
        // Give the rude one time to arrive before the end.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(send(&path, &Quit), Ok(Some(Reply::Opened)));
        assert_eq!(app.join().unwrap(), 6);
        drop(owner);
        // A program that another test starts now holds a copy for a moment.
        until("lock", || own(&lock).unwrap().is_some());
    }
}
