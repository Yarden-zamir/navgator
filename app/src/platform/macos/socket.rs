//! One app process, and the socket on which the shell talks to it.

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
    let failed = |error: std::io::Error| problem("The running app does not answer", path, error);
    let mut stream = match UnixStream::connect(path) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None)
        }
        Err(error) => return Err(failed(error)),
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(failed)?;
    let text = serde_json::to_string(request).expect("a request is JSON");
    writeln!(stream, "{text}").map_err(failed)?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(failed)?;
    serde_json::from_str(&line)
        .map(Some)
        .map_err(|error| problem("The running app gave a strange answer", path, error))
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
    let reply = match read(&stream) {
        Ok(request) => {
            let (answer, wait) = channel();
            let request = Request::from_remote(
                request,
                // The sender may be gone by now.
                Box::new(move |reply| drop(answer.send(reply))),
            );
            match requests.send(request) {
                // Without an answer, the user did not choose.
                Ok(()) => wait.recv().unwrap_or(Reply::Cancelled),
                Err(_) => Reply::Failed(Problem::new("The app is closing")),
            }
        }
        Err(problem) => Reply::Failed(problem),
    };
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

    fn file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("navgator-{name}-{}", std::process::id()))
    }

    #[test]
    fn requests_arrive_and_get_their_answer() {
        let path = file("socket");
        assert_eq!(send(&path, &remote::Request::Show), Ok(None), "no app runs");
        let (requests, mut incoming) = tokio::sync::mpsc::unbounded_channel();
        listen(&path, requests).expect("the socket opens");
        let app = std::thread::spawn(move || {
            let mut seen = 0;
            while let Some(request) = incoming.blocking_recv() {
                seen += 1;
                match request {
                    Request::Pick { text, answer } if text == "tide" => {
                        answer(Reply::Picked("/code/tidepool".to_string()));
                    }
                    // Dropping the answer is what a dismissed panel does.
                    Request::Pick { .. } => {}
                    Request::Make { text, near, answer } if text == "tide" => {
                        answer(Reply::Made(format!("{}/tide", near.unwrap_or_default())));
                    }
                    Request::Make { .. } => {}
                    Request::Quit => return seen,
                    _ => {}
                }
            }
            seen
        });
        let pick = |query: &str| {
            let query = query.to_string();
            send(&path, &remote::Request::Pick { query })
        };
        assert_eq!(
            pick("tide"),
            Ok(Some(Reply::Picked("/code/tidepool".to_string())))
        );
        assert_eq!(pick("reef"), Ok(Some(Reply::Cancelled)));
        let make = |text: &str| {
            let request = remote::Request::Make {
                text: text.to_string(),
                path: Some("/code".to_string()),
            };
            send(&path, &request)
        };
        assert_eq!(
            make("tide"),
            Ok(Some(Reply::Made("/code/tide".to_string())))
        );
        assert_eq!(make("reef"), Ok(Some(Reply::Cancelled)));
        assert_eq!(send(&path, &remote::Request::Show), Ok(Some(Reply::Opened)));
        // One that hangs up without waiting still arrives.
        let mut rude = UnixStream::connect(&path).expect("the app listens");
        rude.write_all(b"\"toggle\"\n").expect("the text goes out");
        drop(rude);
        let mut odd = UnixStream::connect(&path).expect("the app listens");
        odd.write_all(b"\"dance\"\n").expect("the text goes out");
        let mut answer = String::new();
        odd.read_to_string(&mut answer).expect("an answer");
        assert!(answer.contains("does not know"), "{answer}");
        // Give the rude one time to arrive before the end.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(send(&path, &remote::Request::Quit), Ok(Some(Reply::Opened)));
        assert_eq!(app.join().expect("the app ends"), 7);
        fs::remove_file(&path).expect("clean up");
    }

    #[test]
    fn only_one_process_owns_the_app() {
        let path = file("lock");
        let owner = own(&path).expect("the lock opens").expect("it is free");
        assert!(own(&path).expect("the lock opens").is_none());
        drop(owner);
        // A program that another test starts now holds a copy for a moment.
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while own(&path).expect("the lock opens").is_none() {
            assert!(std::time::Instant::now() < end, "the lock is still held");
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::remove_file(&path).expect("clean up");
    }
}
