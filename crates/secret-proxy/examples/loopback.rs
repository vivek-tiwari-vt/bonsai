//! Exercise the regular broker with a private test CA and a synthetic loopback upstream.
mod common;
use secret_proxy::{Policy, listen, provider};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::TlsAcceptor;

async fn verify(client: TcpStream, acceptor: &TlsAcceptor, bearer: &str) -> io::Result<()> {
    let mut tls = acceptor.accept(client).await?;
    let mut request = String::new();
    let mut reader = BufReader::new(&mut tls).take(8192);
    while !request.ends_with("\r\n\r\n") {
        if reader.read_line(&mut request).await? == 0 {
            return Ok(());
        }
    }
    let mut auth = request
        .lines()
        .filter_map(|line| line.split_once(": "))
        .filter(|(key, _)| key.eq_ignore_ascii_case("authorization"));
    if request.starts_with("GET /v1/me HTTP/1.1\r\n")
        && auth.next().is_some_and(|(_, value)| value == bearer)
        && auth.next().is_none()
    {
        let body = r#"{"verified":true}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        tls.write_all(response.as_bytes()).await?;
    }
    tls.shutdown().await
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let policy = Policy::read()?;
    let bearer = format!("Bearer {}", policy.token);
    let (acceptor, roots) = common::tls()?;
    let socket = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = socket.local_addr()?.port();
    tokio::spawn(async move {
        while let Ok((client, _)) = socket.accept().await {
            let _ = timeout(Duration::from_secs(5), verify(client, &acceptor, &bearer)).await;
        }
    });
    listen(policy, roots, Some(port)).await
}
