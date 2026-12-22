//! HTTPS GET through rustls, trusting what the system trusts. Proxy variables are honoured.

use std::sync::Arc;
use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub enum Failure {
    /// The server answered with an error status.
    Status(u16),
    Other(String),
}

// ring is deprecated in favour of aws-lc for post-quantum key exchange; aws-lc needs a C and cmake
// toolchain for every target, which the static cross builds do without.
#[allow(deprecated)]
fn agent(timeout: Duration) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .build()
        .into()
}

/// The body of at most `limit` bytes.
pub fn get(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    limit: u64,
) -> Result<Vec<u8>, Failure> {
    let mut request = agent(timeout).get(url);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let fail = |error: ureq::Error| match error {
        ureq::Error::StatusCode(code) => Failure::Status(code),
        other => Failure::Other(other.to_string()),
    };
    let mut response = request.call().map_err(fail)?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(fail)
}
