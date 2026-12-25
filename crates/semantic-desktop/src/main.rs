//! Optional Iced shell and AccessKit bridge. No graphics code is linked into agentd.
mod apps;
#[cfg(feature = "gui")]
mod gui;
mod shell;
mod widget;

use serde_json::{Value, json};
use shell::Shell;
use std::fs;
use std::io::{self, BufRead, BufReader, Error, Read, Write};
use std::os::unix::{
    fs::PermissionsExt,
    net::{UnixListener, UnixStream},
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Shared = Arc<Mutex<Shell>>;

fn read_line(stream: &UnixStream, limit: u64) -> io::Result<Value> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut line = Vec::new();
    BufReader::new(stream)
        .take(limit)
        .read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(Error::other("missing delimiter or oversized message"));
    }
    Ok(serde_json::from_slice(&line)?)
}

// The desktop user owns the socket and also runs the catalog apps. Only
// the root supervisor should dispatch semantic actions in a packaged session.
#[cfg(target_os = "linux")]
fn operator(peer: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut credentials = libc::ucred {
        pid: -1,
        uid: !0,
        gid: !0,
    };
    let size = size_of::<libc::ucred>() as libc::socklen_t;
    let mut len = size;
    // SAFETY: the stream owns the descriptor and the kernel writes at most len bytes.
    let status = unsafe {
        libc::getsockopt(
            peer.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &mut len,
        )
    };
    status == 0 && len == size && credentials.uid == 0 && credentials.pid > 0
}

#[cfg(not(target_os = "linux"))]
fn operator(_: &UnixStream) -> bool {
    false
}

fn serve(listener: UnixListener, state: Shared, operator_only: bool) -> io::Result<()> {
    for peer in listener.incoming() {
        let mut peer = peer?;
        if operator_only && !operator(&peer) {
            continue;
        }
        peer.set_write_timeout(Some(Duration::from_secs(2)))?;
        let reply = read_line(&peer, 16 * 1024)
            .and_then(|request| state.lock().unwrap().dispatch(request))
            .unwrap_or_else(|error| json!({"error":error.to_string()}));
        // A disconnected client must not tear down the desktop.
        let _ = writeln!(peer, "{reply}");
    }
    Ok(())
}

struct SocketPath(PathBuf);
impl Drop for SocketPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut socket = PathBuf::from("/run/agentos/ui.sock");
    let mut catalog = None;
    let mut control_only = false;
    let mut operator_only = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--socket") => socket = args.next().ok_or("missing socket path")?.into(),
            Some("--catalog") => {
                catalog = Some(PathBuf::from(args.next().ok_or("missing catalog path")?))
            }
            Some("--control-only") => control_only = true,
            Some("--operator-only") => operator_only = true,
            _ => {
                return Err(
                    "usage: semantic-desktop [--control-only] [--operator-only] [--socket PATH] [--catalog FILE]"
                        .into(),
                );
            }
        }
    }
    let apps = catalog.map(apps::load).transpose()?.unwrap_or_default();
    let state = Arc::new(Mutex::new(Shell::new(
        apps,
        std::env::var_os("NIRI_SOCKET").map(PathBuf::from),
    )));
    // Binding must fail on an occupied path. Never unlink a stranger's socket.
    let listener = UnixListener::bind(&socket)?;
    let _cleanup = SocketPath(socket.clone());
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600))?;
    if control_only {
        return Ok(serve(listener, state, operator_only)?);
    }
    #[cfg(feature = "gui")]
    {
        let ui = Arc::clone(&state);
        std::thread::spawn(move || {
            if let Err(error) = serve(listener, state, operator_only) {
                eprintln!("desktop bridge stopped: {error}");
            }
        });
        gui::run(ui)?;
        Ok(())
    }
    #[cfg(not(feature = "gui"))]
    Err("enable the gui feature or pass --control-only".into())
}
