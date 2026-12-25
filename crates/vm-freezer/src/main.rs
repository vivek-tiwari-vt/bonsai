//! Host-side Firecracker client. A VM's disk must be snapshotted separately.
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Error, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

fn request(socket: &str, method: &str, path: &str, body: Value) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    let timeout = Some(Duration::from_secs(30));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let data = body.to_string();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
        data.len()
    )?;
    let mut status = String::new();
    BufReader::new(stream).take(512).read_line(&mut status)?;
    match status.split_ascii_whitespace().nth(1) {
        Some("204") => Ok(()),
        _ => Err(Error::other(format!(
            "Firecracker {path}: {}",
            status.trim()
        ))),
    }
}

fn execute(args: &[&str]) -> io::Result<()> {
    match args {
        [socket, op @ ("pause" | "resume")] => {
            let state = if *op == "pause" { "Paused" } else { "Resumed" };
            request(socket, "PATCH", "/vm", json!({"state":state}))
        }
        [socket, op @ ("full" | "diff"), state, memory] => {
            // Leave the source paused so the caller can take a matching disk checkpoint.
            execute(&[socket, "pause"])?;
            let kind = if *op == "full" { "Full" } else { "Diff" };
            request(
                socket,
                "PUT",
                "/snapshot/create",
                json!({"snapshot_type":kind,"snapshot_path":state,"mem_file_path":memory}),
            )
        }
        [socket, "restore", state, memory] => request(
            socket,
            "PUT",
            "/snapshot/load",
            json!({"snapshot_path":state,"mem_backend":{"backend_type":"File","backend_path":memory},"resume_vm":true}),
        ),
        _ => Err(Error::other(
            "usage: vm-freezer SOCKET pause|resume|full|diff|restore [STATE MEMORY]",
        )),
    }
}

fn main() -> io::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    execute(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn requires_pause_before_snapshot_and_reports_failure() {
        let path = std::env::temp_dir().join(format!("bonsai-fc-{}", std::process::id()));
        let listener = UnixListener::bind(&path).unwrap();
        let worker = std::thread::spawn(move || {
            for (start, code) in [("PATCH /vm ", 204), ("PUT /snapshot/create ", 400)] {
                let mut conn = listener.accept().unwrap().0;
                let mut first = String::new();
                let mut reader = BufReader::new(&conn);
                reader.read_line(&mut first).unwrap();
                assert!(first.starts_with(start));
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(s) = line.strip_prefix("Content-Length: ") {
                        len = s.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                let value: Value = serde_json::from_slice(&body).unwrap();
                assert!(value["state"] == "Paused" || value["snapshot_type"] == "Full");
                write!(conn, "HTTP/1.1 {code} test\r\n\r\n").unwrap();
            }
        });
        let error = execute(&[path.to_str().unwrap(), "full", "state", "mem"]).unwrap_err();
        assert!(error.to_string().contains("400"));
        worker.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
