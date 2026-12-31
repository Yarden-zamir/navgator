use crate::{shown, Said};
use navgator_core::{
    remote::{Reply, Request, SOCKET},
    world::Place,
};
use navgator_mac::{remote::ask, world::Mac};
use std::os::unix::net::UnixStream;

pub fn send(mac: &Mac, request: Request) -> Said {
    let path = mac.folder(Place::Cache).join(SOCKET);
    let stream = UnixStream::connect(&path).map_err(|e| {
        format!(
            "Start the navgator app with the same home. Cannot connect to {} ({e})",
            path.display()
        )
    })?;
    // A pick waits for the user.
    let reply = ask(stream, &path, &request, None)?;
    match (request, reply) {
        (Request::Pick { .. }, Reply::Picked(path)) | (Request::Make { .. }, Reply::Made(path)) => {
            Ok(Some(shown::exact(path)))
        }
        (Request::Open { .. }, Reply::Opened) => Ok(None),
        (_, Reply::Cancelled) => std::process::exit(130),
        (_, Reply::Failed(e)) => Err(e.into()),
        _ => Err("unexpected reply from the app".into()),
    }
}
