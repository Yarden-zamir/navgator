//! Asks the running app over its socket.

use navgator_core::{
    problem::Problem,
    remote::{Reply, Request},
};
use std::{
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

/// One question on a stream to the app at `path`. Without `patience` it waits
/// for as long as the user needs.
pub fn ask(
    mut stream: UnixStream,
    path: &Path,
    request: &Request,
    patience: Option<Duration>,
) -> Result<Reply, Problem> {
    let mut talk = || -> io::Result<String> {
        stream.set_read_timeout(patience)?;
        writeln!(stream, "{}", serde_json::to_string(request)?)?;
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line)?;
        Ok(line)
    };
    let line = talk().map_err(|error| silent(path, error))?;
    serde_json::from_str(&line).map_err(|error| {
        Problem::new("The running app gave a strange answer")
            .because(format!("{}: {error}", path.display()))
    })
}

pub fn silent(path: &Path, error: io::Error) -> Problem {
    Problem::new("The running app does not answer").because(format!("{}: {error}", path.display()))
}
