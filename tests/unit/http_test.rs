//! Its own test binary with a single test: it changes process-wide
//! environment variables, which must not race with other tests.

use ecotokens::http::{bundled_roots, client_builder};

#[test]
fn client_builds_without_system_ca_certificates() {
    assert!(
        bundled_roots().len() > 100,
        "the Mozilla roots should be bundled"
    );

    // Point the system store at an empty file and directory, as on a minimal
    // container without the ca-certificates package.
    let tmp = tempfile::TempDir::new().unwrap();
    let empty_file = tmp.path().join("empty.pem");
    std::fs::write(&empty_file, b"").unwrap();
    std::env::set_var("SSL_CERT_FILE", &empty_file);
    std::env::set_var("SSL_CERT_DIR", tmp.path());

    // A plain reqwest 0.13 client cannot be built there…
    assert!(
        reqwest::blocking::Client::builder().build().is_err(),
        "expected reqwest to refuse an empty system store"
    );
    // …but ours can, thanks to the bundled roots.
    client_builder()
        .build()
        .expect("client with bundled roots should build");
}
