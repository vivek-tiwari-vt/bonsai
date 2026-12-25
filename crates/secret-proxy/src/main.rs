//! Run the host broker on a private Unix socket with system-independent web PKI roots.
use secret_proxy::{Policy, listen};
use tokio_rustls::rustls::RootCertStore;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().len() == 2
        && std::env::args_os().nth(1).is_some_and(|a| a == "--preview")
    {
        return secret_proxy::preview();
    }
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    listen(Policy::read()?, roots, None).await
}
