use crate::Result;
use navgator_core::{
    remote::{Reply, Request, SOCKET},
    world::Place,
};
use navgator_local::world::Mac;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
};

pub fn send(mac: &Mac, request: Request) -> Result<()> {
    let path = mac.folder(Place::Cache).join(SOCKET);
    let mut stream = UnixStream::connect(&path).map_err(|e| {
        format!(
            "Start the navgator app with the same home. Cannot connect to {} ({e})",
            path.display()
        )
    })?;
    writeln!(stream, "{}", serde_json::to_string(&request)?)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    match (request, serde_json::from_str::<Reply>(&line)?) {
        (Request::Pick { .. }, Reply::Picked(path)) => println!("{path}"),
        (Request::Make { .. }, Reply::Made(path)) => println!("{path}"),
        (Request::Open { .. }, Reply::Opened) => (),
        (_, Reply::Cancelled) => std::process::exit(130),
        (_, Reply::Failed(e)) => return Err(e.into()),
        _ => return Err("unexpected reply from the app".into()),
    }
    Ok(())
}
