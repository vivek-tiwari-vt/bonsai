//! Run the host broker on a private Unix socket with system-independent web PKI roots.
use secret_proxy::{Policy, listen};
use tokio_rustls::rustls::RootCertStore;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    listen(Policy::read()?, roots, None).await
}
