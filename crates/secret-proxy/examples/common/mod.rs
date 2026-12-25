//! Test-only TLS credentials. The sole trusted key is generated for this process.
use std::sync::Arc;
use tokio_rustls::{
    TlsAcceptor,
    rustls::{RootCertStore, ServerConfig, pki_types::PrivatePkcs8KeyDer},
};

pub fn tls() -> Result<(TlsAcceptor, RootCertStore), Box<dyn std::error::Error>> {
    let cert = rcgen::generate_simple_self_signed(vec!["api.example.test".to_owned()])?;
    let mut roots = RootCertStore::empty();
    roots.add(cert.cert.der().clone())?;
    let server = ServerConfig::builder_with_provider(super::provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.cert.der().clone()],
            PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
        )?;
    Ok((TlsAcceptor::from(Arc::new(server)), roots))
}
