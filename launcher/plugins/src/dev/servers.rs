//! Which programs of the user listen on this Mac, and in which folder they
//! run. It asks the kernel, so no program starts, and it reads neither the
//! arguments nor the environment of a program, which can hold secrets.

use navgator_core::{plugin::Cancel, problem::Problem, sync::Held};
use std::{
    ffi::{c_int, c_void, CStr},
    fs,
    io::{ErrorKind, Read, Write},
    mem::{size_of, MaybeUninit},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

/// The user walks through the list much faster than servers start.
const FRESH: Duration = Duration::from_secs(2);
/// A server that compiles its first page is slow; a dead one must not hold the
/// tab for long.
pub(super) const PATIENCE: Duration = Duration::from_secs(4);
/// For a command that someone waits for. A server on this Mac needs moments.
pub(super) const SHORT: Duration = Duration::from_secs(1);
/// How soon it notices that nobody waits any more.
const BLINK: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Listener {
    port: u16,
    folder: PathBuf,
}

#[derive(Default)]
pub(super) struct Servers {
    seen: Mutex<Option<(Instant, Vec<Listener>)>>,
}

impl Servers {
    /// The addresses in `folder` that answer with a web page, lowest port
    /// first.
    pub fn sites(&self, folder: &Path, cancel: &Cancel) -> Result<Vec<String>, Problem> {
        // The kernel knows a folder by its real path.
        let folder = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let mut ports = self
            .listeners()?
            .into_iter()
            .filter(|server| server.folder.starts_with(&folder))
            .map(|server| server.port)
            .collect::<Vec<_>>();
        ports.dedup();
        let answers = pages(&ports, PATIENCE, cancel);
        let pages = ports.iter().zip(answers).filter(|(_, answer)| *answer == Some(true));
        let ports = pages.map(|(port, _)| port);
        Ok(ports.map(|port| format!("http://localhost:{port}/")).collect())
    }

    /// The programs that listen in a folder of the home folder, by their port.
    /// Those of macOS have no folder of the user.
    pub fn running(&self, home: &Path) -> Result<Vec<(u16, PathBuf)>, Problem> {
        let mine = self
            .listeners()?
            .into_iter()
            .filter(|server| server.folder != home && server.folder.starts_with(home));
        let mut mine = mine.map(|server| (server.port, server.folder)).collect::<Vec<_>>();
        mine.sort();
        mine.dedup_by_key(|(port, _)| *port);
        Ok(mine)
    }

    fn listeners(&self) -> Result<Vec<Listener>, Problem> {
        let mut seen = self.seen.held();
        if let Some((_, listeners)) = seen.as_ref().filter(|(at, _)| at.elapsed() < FRESH) {
            return Ok(listeners.clone());
        }
        let listeners = listeners().map_err(|error| {
            Problem::new("Cannot see which servers run").because(error).try_again()
        })?;
        *seen = Some((Instant::now(), listeners.clone()));
        Ok(listeners)
    }
}

/// Ask all of them at once whether they show a page, and wait so long for all
/// together. `None` for one that said nothing until then.
pub(super) fn pages(ports: &[u16], patience: Duration, cancel: &Cancel) -> Vec<Option<bool>> {
    let end = Instant::now() + patience;
    thread::scope(|scope| {
        let ask = |port: &u16| {
            let port = *port;
            scope.spawn(move || shows_a_page(port, end, cancel))
        };
        let asked = ports.iter().map(ask).collect::<Vec<_>>();
        asked.into_iter().map(|one| one.join().unwrap_or(Some(false))).collect()
    })
}

/// Ask for the start page, as the preview will do a moment later. `None` when it
/// took the question and says nothing.
fn shows_a_page(port: u16, end: Instant, cancel: &Cancel) -> Option<bool> {
    let addresses = [
        SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
    ];
    let mut silent = false;
    for address in addresses {
        let ask = || -> std::io::Result<Option<bool>> {
            let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(300))?;
            stream.set_read_timeout(Some(BLINK))?;
            stream.set_write_timeout(Some(SHORT))?;
            // In one piece: a small server answers and hangs up after the first.
            let ask = format!(
                "GET / HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: text/html\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(ask.as_bytes())?;
            let mut head = Vec::new();
            let mut bytes = [0; 4096];
            while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                // A server of another kind waits for more, and says nothing.
                if cancel.is_cancelled() || Instant::now() > end {
                    return Ok(None);
                }
                let count = match stream.read(&mut bytes) {
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut
                        ) =>
                    {
                        continue
                    }
                    count => count?,
                };
                head.extend_from_slice(&bytes[..count]);
                if count == 0 || head.len() > 64 * 1024 {
                    break;
                }
            }
            Ok(Some(is_page(&String::from_utf8_lossy(&head))))
        };
        match ask() {
            Ok(Some(true)) => return Some(true),
            Ok(None) => silent = true,
            Ok(Some(false)) | Err(_) => {}
        }
    }
    (!silent).then_some(false)
}

fn is_page(head: &str) -> bool {
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap_or_default();
    if !status.starts_with("HTTP/1.") {
        return false;
    }
    let headers = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .collect::<Vec<_>>();
    let get = |name: &str| {
        let found = headers.iter().find(|(have, _)| have.eq_ignore_ascii_case(name));
        found.map(|(_, value)| value.trim().to_ascii_lowercase())
    };
    match status.split(' ').nth(1).and_then(|code| code.chars().next()) {
        // A page that sends the caller on, for example to `/login`.
        Some('3') => get("location").is_some(),
        // An error of a dev server is a page that the user wants to see. A
        // server without a start page is an API.
        Some('2' | '5') => get("content-type").is_some_and(|kind| kind.starts_with("text/html")),
        _ => false,
    }
}

// ------------------------------------------------------------------- kernel

/// `struct socket_fdinfo` of `<sys/proc_info.h>`, which `libc` leaves out:
/// its size, and where the numbers are that we need.
const SOCKET_INFO: usize = 792;
const SOCKET_KIND: usize = 256;
const LOCAL_PORT: usize = 268;
const TCP_STATE: usize = 344;
const SOCKET_IS_TCP: i32 = 2;
const STATE_LISTEN: i32 = 1;
const ASK_SOCKET: c_int = 3;
const FILE_IS_SOCKET: u32 = 2;

fn listeners() -> std::io::Result<Vec<Listener>> {
    // SAFETY: without a buffer the call only counts.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Some may start until the next call.
    let mut pids = vec![0 as c_int; count as usize + 64];
    let bytes = (pids.len() * size_of::<c_int>()) as c_int;
    // SAFETY: the buffer has this many bytes.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if count <= 0 {
        return Err(std::io::Error::last_os_error());
    }
    pids.truncate(count as usize);
    let mut found = Vec::new();
    for pid in pids {
        // The kernel tells nothing about the programs of other users.
        let ports = ports(pid);
        if ports.is_empty() {
            continue;
        }
        if let Some(folder) = folder(pid).filter(|folder| folder != Path::new("/")) {
            found.extend(ports.into_iter().map(|port| Listener { port, folder: folder.clone() }));
        }
    }
    found.sort();
    Ok(found)
}

fn ports(pid: c_int) -> Vec<u16> {
    let each = size_of::<libc::proc_fdinfo>();
    // SAFETY: without a buffer the call only tells the size.
    let size =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return Vec::new();
    }
    let mut files = Vec::<libc::proc_fdinfo>::with_capacity(size as usize / each + 16);
    let bytes = (files.capacity() * each) as c_int;
    // SAFETY: the buffer has this many bytes, and the kernel fills as many
    // whole entries as it reports.
    unsafe {
        let start = files.as_mut_ptr().cast::<c_void>();
        let size = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, start, bytes);
        files.set_len(usize::try_from(size).unwrap_or(0) / each);
    }
    let mut ports = files
        .iter()
        .filter(|file| file.proc_fdtype == FILE_IS_SOCKET)
        .filter_map(|file| port(pid, file.proc_fd))
        .collect::<Vec<_>>();
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// The port of a TCP socket that waits for callers.
fn port(pid: c_int, file: c_int) -> Option<u16> {
    // The kernel wants the alignment of the largest number in it.
    let mut info = [0_u64; SOCKET_INFO / 8];
    // SAFETY: the buffer has exactly the size of the structure.
    let size = unsafe {
        let start = info.as_mut_ptr().cast::<c_void>();
        libc::proc_pidfdinfo(pid, file, ASK_SOCKET, start, SOCKET_INFO as c_int)
    };
    // Another size would mean another layout.
    if size != SOCKET_INFO as c_int {
        return None;
    }
    let number = |at: usize| {
        let word = info[at / 8].to_ne_bytes();
        let part = [0, 1, 2, 3].map(|byte| word[at % 8 + byte]);
        i32::from_ne_bytes(part)
    };
    if number(SOCKET_KIND) != SOCKET_IS_TCP || number(TCP_STATE) != STATE_LISTEN {
        return None;
    }
    // The port is in network order, in the first two bytes.
    Some(u16::from_be(number(LOCAL_PORT) as u16)).filter(|port| *port != 0)
}

fn folder(pid: c_int) -> Option<PathBuf> {
    let size = size_of::<libc::proc_vnodepathinfo>() as c_int;
    let mut info = MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    // SAFETY: the buffer has exactly the size of the structure, and zeros are
    // valid for all of it.
    let info = unsafe {
        let start = info.as_mut_ptr().cast::<c_void>();
        if libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, start, size) != size {
            return None;
        }
        info.assume_init()
    };
    let path = info.pvi_cdir.vip_path.as_ptr().cast();
    // SAFETY: the kernel ends the path with a zero, and the buffer was zeroed.
    let path = unsafe { CStr::from_ptr(path) };
    let path = path.to_str().ok().filter(|path| !path.is_empty())?;
    Some(PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_knows_our_own_server() {
        let listener = std::net::TcpListener::bind("[::1]:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let start = Instant::now();
        let found = listeners().expect("the kernel answers");
        println!("{} servers in {:?}", found.len(), start.elapsed());
        let here = std::env::current_dir().expect("a folder");
        let mine = Listener { port, folder: here };
        assert!(found.contains(&mine), "{found:?}");
        drop(listener);
        // A program that another test starts now holds a copy for a moment.
        let gone = || !listeners().expect("the kernel answers").contains(&mine);
        let end = Instant::now() + std::time::Duration::from_secs(5);
        while !gone() {
            assert!(Instant::now() < end, "the closed port is still there");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn only_a_server_with_pages_is_a_site() {
        for (head, page) in [
            ("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n", true),
            ("HTTP/1.0 302 Found\r\nLocation: /login\r\n\r\n", true),
            ("HTTP/1.1 500 Oops\r\ncontent-type: text/html\r\n\r\n", true),
            ("HTTP/1.1 404 Not Found\r\nContent-Type: text/html\r\n\r\n", false),
            ("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n", false),
            ("SSH-2.0-OpenSSH\r\n", false),
            ("", false),
        ] {
            assert_eq!(is_page(head), page, "{head:?}");
        }
    }

    #[test]
    fn a_server_that_says_nothing_lets_go_after_a_cancel() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let cancel = Cancel::default();
        let (send, answer) = std::sync::mpsc::channel();
        let other = cancel.clone();
        std::thread::spawn(move || send.send(pages(&[port], PATIENCE, &other)));
        // It asked, so it waits for the answer now.
        let (_caller, _) = listener.accept().expect("a caller");
        let start = Instant::now();
        cancel.cancel();
        assert_eq!(answer.recv_timeout(PATIENCE * 5), Ok(vec![None]));
        assert!(start.elapsed() < PATIENCE / 2, "{:?}", start.elapsed());
    }

    #[test]
    fn servers_that_say_nothing_share_one_wait() {
        // Each takes the question, and nobody ever answers it.
        let silent = [(); 6].map(|()| std::net::TcpListener::bind("127.0.0.1:0").expect("a port"));
        let ports = silent.each_ref().map(|one| one.local_addr().expect("an address").port());
        let start = Instant::now();
        let heard = pages(&ports, SHORT, &Cancel::default());
        assert_eq!(heard, [None; 6], "nobody knows yet, and that is no answer");
        assert!(start.elapsed() < SHORT * 3, "{:?}", start.elapsed());
    }
}
