//! A host-only, single-policy HTTPS broker for one isolated QEMU serial channel.
use std::{
    env, fs,
    io::{self, BufRead, Read},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    Request, Uri,
    body::Bytes,
    client::conn::http1,
    header::{AUTHORIZATION, CONNECTION, HOST, HeaderValue},
};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpStream, UnixListener, UnixStream},
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, pki_types::ServerName},
};

const LINE_LIMIT: u64 = 4096;
const BODY_LIMIT: usize = 64 * 1024;
const MAX_SECONDS: u64 = 300;
const DEADLINE: Duration = Duration::from_secs(10);
const DENIED: &[u8] = b"{\"ok\":false,\"error\":\"denied\"}\n";

pub struct Policy {
    grant: Grant,
    pub token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fetch {
    handle: String,
    url: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    handle: String,
    url: String,
    method: String,
    max_uses: u8,
    max_response_bytes: usize,
    expires_at: u64,
}

fn now() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn read_line<T: DeserializeOwned>() -> Result<T, Box<dyn std::error::Error>> {
    let mut line = Vec::new();
    io::stdin()
        .lock()
        .take(LINE_LIMIT)
        .read_until(b'\n', &mut line)?;
    if line.len() as u64 == LINE_LIMIT && !line.ends_with(b"\n") {
        return Err("policy too large".into());
    }
    serde_json::from_slice(&line).map_err(|_| "invalid policy".into())
}

impl Grant {
    fn new(request: Fetch) -> Result<Self, &'static str> {
        let grant = Self {
            handle: request.handle,
            url: request.url,
            method: "GET".into(),
            max_uses: 1,
            max_response_bytes: BODY_LIMIT,
            expires_at: now().ok_or("invalid clock")? + MAX_SECONDS,
        };
        grant.validate()?;
        Ok(grant)
    }

    fn validate(&self) -> Result<Uri, &'static str> {
        let uri: Uri = self.url.parse().map_err(|_| "invalid URL")?;
        let host = uri.host().ok_or("missing hostname")?;
        let canonical = format!(
            "https://{host}{}",
            uri.path_and_query().ok_or("missing path")?
        );
        if canonical != self.url
            || host != host.to_ascii_lowercase()
            || !host.contains('.')
            || !matches!(ServerName::try_from(host), Ok(ServerName::DnsName(_)))
            || host.ends_with('.')
            || uri.path().split('/').any(|part| matches!(part, "." | ".."))
            || uri.path().contains(['%', '\\'])
        {
            return Err("expected a canonical HTTPS URL with a DNS name and explicit path");
        }
        if !self
            .handle
            .strip_prefix("agentos_secret_ref://")
            .is_some_and(|id| {
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
            || self.method != "GET"
            || self.max_uses != 1
            || !(1..=BODY_LIMIT).contains(&self.max_response_bytes)
        {
            return Err("invalid grant");
        }
        Ok(uri)
    }
}

/// Preview has no credential input and never opens a socket.
pub fn preview() -> Result<(), Box<dyn std::error::Error>> {
    let grant = Grant::new(read_line()?)?;
    let output = json!({"approved":false, "grant":grant}).to_string();
    if output.len() >= LINE_LIMIT as usize {
        return Err("approval frame too large".into());
    }
    println!("{output}");
    Ok(())
}

impl Policy {
    /// Only the host can provide approval or secrets. The guest channel accepts neither.
    pub fn read() -> Result<Self, Box<dyn std::error::Error>> {
        let args: Vec<_> = env::args_os().skip(1).collect();
        match args.as_slice() {
            [flag, _] if flag == "--approve" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Approval {
                    approved: bool,
                    grant: Grant,
                }
                let approval: Approval = read_line()?;
                if !approval.approved {
                    return Err("operator approval required".into());
                }
                Ok(Self {
                    grant: approval.grant,
                    token: read_line()?,
                })
            }
            [path] if !path.as_encoded_bytes().starts_with(b"-") => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct StaticPolicy {
                    handle: String,
                    url: String,
                    token: String,
                }
                let StaticPolicy { handle, url, token } = read_line()?;
                Ok(Self {
                    grant: Grant::new(Fetch { handle, url })?,
                    token,
                })
            }
            _ => Err("usage: secret-proxy --preview | [--approve] SOCKET".into()),
        }
    }
}

struct Broker {
    policy: Policy,
    uri: Uri,
    tls: TlsConnector,
    address: (String, u16),
    expires: Instant,
    used: bool,
}

#[allow(
    deprecated,
    reason = "The pinned ring backend supports conventional TLS only"
)]
pub fn provider() -> Arc<tokio_rustls::rustls::crypto::CryptoProvider> {
    tokio_rustls::rustls::crypto::ring::default_provider().into()
}

impl Broker {
    fn new(policy: Policy, roots: RootCertStore) -> Result<Self, &'static str> {
        let uri = policy.grant.validate()?;
        let host = uri.host().ok_or("missing hostname")?;
        let seconds = policy
            .grant
            .expires_at
            .saturating_sub(now().ok_or("invalid clock")?);
        if !(1..=MAX_SECONDS).contains(&seconds) {
            return Err("expired or excessive grant lifetime");
        }
        if policy.token.is_empty()
            || !policy
                .token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
            || policy.grant.url.contains(&policy.token)
            || policy.grant.handle.contains(&policy.token)
        {
            return Err("invalid handle or credential");
        }
        let config = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .map_err(|_| "invalid TLS configuration")?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self {
            address: (host.to_owned(), 443),
            policy,
            uri,
            tls: TlsConnector::from(Arc::new(config)),
            expires: Instant::now() + Duration::from_secs(seconds),
            used: false,
        })
    }

    fn live(&self) -> bool {
        Instant::now() < self.expires && now().is_some_and(|t| t < self.policy.grant.expires_at)
    }

    fn permits(&self, line: &[u8]) -> bool {
        !self.used
            && self.live()
            && serde_json::from_slice::<Fetch>(line).is_ok_and(|request| {
                request.handle == self.policy.grant.handle && request.url == self.policy.grant.url
            })
    }

    /// The destination and every HTTP header come exclusively from host policy.
    async fn fetch(&self) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let host = self.uri.host().ok_or("missing host")?;
        let tcp = TcpStream::connect(&self.address).await?;
        let tls = self
            .tls
            .connect(ServerName::try_from(host.to_owned())?, tcp)
            .await?;
        let (mut sender, connection) = http1::handshake(TokioIo::new(tls)).await?;
        tokio::spawn(async move {
            let _ = timeout(DEADLINE, connection).await;
        });
        let mut bearer = HeaderValue::from_str(&format!("Bearer {}", self.policy.token))?;
        bearer.set_sensitive(true);
        let request = Request::get(self.uri.path_and_query().ok_or("missing path")?.as_str())
            .header(HOST, host)
            .header(AUTHORIZATION, bearer)
            .header(CONNECTION, "close")
            .body(Empty::<Bytes>::new())?;
        // DNS and TLS negotiation can outlive a short grant.
        if !self.live() {
            return Err("expired grant".into());
        }
        let response = sender.send_request(request).await?;
        let status = response.status();
        if !status.is_success() {
            return Err("upstream refused".into());
        }
        let bytes = Limited::new(response.into_body(), self.policy.grant.max_response_bytes)
            .collect()
            .await?
            .to_bytes();
        let body = std::str::from_utf8(&bytes)?;
        if body.contains(&self.policy.token) {
            return Err("credential in response".into());
        }
        Ok(json!({"ok":true,"status":status.as_u16(),"body":body}))
    }

    async fn reply(&mut self, line: &[u8]) -> Vec<u8> {
        if !self.permits(line) {
            eprintln!(r#"{{"decision":"denied"}}"#);
            return DENIED.to_vec();
        }
        // Spend the grant before dispatch, including on network errors or timeouts.
        self.used = true;
        if let Ok(Ok(response)) = timeout(
            DEADLINE.min(self.expires.saturating_duration_since(Instant::now())),
            self.fetch(),
        )
        .await
            && self.live()
        {
            eprintln!(r#"{{"decision":"allowed"}}"#);
            return format!("{response}\n").into_bytes();
        }
        // Upstream errors may contain server-controlled bytes, including reflected credentials.
        eprintln!(r#"{{"decision":"upstream_error"}}"#);
        DENIED.to_vec()
    }

    async fn serve(&mut self, stream: UnixStream) -> io::Result<()> {
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        // Keep an idle serial channel open. Bound the time to finish a started frame.
        while !reader.fill_buf().await?.is_empty() {
            line.clear();
            timeout(
                DEADLINE,
                (&mut reader).take(LINE_LIMIT).read_until(b'\n', &mut line),
            )
            .await??;
            if !line.ends_with(b"\n") {
                eprintln!(r#"{{"decision":"denied"}}"#);
                timeout(DEADLINE, writer.write_all(DENIED)).await??;
                break;
            }
            timeout(DEADLINE, writer.write_all(&self.reply(&line).await)).await??;
        }
        Ok(())
    }
}

/// Serve the host socket. Only the isolated test executable supplies a local port.
pub async fn listen(
    policy: Policy,
    roots: RootCertStore,
    loopback_port: Option<u16>,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(
        env::args_os()
            .next_back()
            .ok_or("usage: secret-proxy SOCKET")?,
    );
    if fs::metadata(path.parent().ok_or("missing socket directory")?)?
        .permissions()
        .mode()
        & 0o077
        != 0
    {
        return Err("socket directory must be private".into());
    }
    let mut broker = Broker::new(policy, roots)?;
    if let Some(port) = loopback_port {
        broker.address = ("127.0.0.1".into(), port);
    }
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    loop {
        let (stream, _) = listener.accept().await?;
        if broker.serve(stream).await.is_err() {
            eprintln!(r#"{{"decision":"channel_error"}}"#);
        }
    }
}

#[cfg(test)]
mod tests;
