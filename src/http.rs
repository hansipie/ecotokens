//! Shared HTTP client setup.

use reqwest::blocking::ClientBuilder;
use reqwest::Certificate;

/// A blocking client builder that trusts the system's CA certificates plus
/// the Mozilla root certificates bundled in the binary.
///
/// reqwest 0.13 trusts only the system store by default, and refuses to build
/// any client — even one that only talks to `http://localhost` — when the
/// system has no CA certificates at all (minimal containers such as
/// debian-slim without `ca-certificates`, busybox or distroless). Merging the
/// bundled roots keeps HTTPS working there, while CAs installed on the system
/// (a company proxy, for example) are still honoured.
///
/// Always start HTTP clients from this builder rather than
/// `reqwest::blocking::Client::builder()`.
pub fn client_builder() -> ClientBuilder {
    reqwest::blocking::Client::builder().tls_certs_merge(bundled_roots())
}

/// The bundled Mozilla root certificates, as reqwest certificates.
pub fn bundled_roots() -> Vec<Certificate> {
    webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .filter_map(|der| Certificate::from_der(der).ok())
        .collect()
}
