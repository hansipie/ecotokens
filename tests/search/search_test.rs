use ecotokens::search::index::{index_directory, IndexOptions};
use ecotokens::search::query::{search_index, SearchOptions};
use std::fs;
use tempfile::TempDir;

fn build_fixture_index() -> (TempDir, TempDir) {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(
        src.path().join("auth.rs"),
        "/// Handle user authentication\npub fn authenticate(user: &str, pass: &str) -> bool {\n    user == \"admin\"\n}\n",
    ).unwrap();
    fs::write(
        src.path().join("db.rs"),
        "/// Database connection pool\npub struct DbPool {\n    url: String,\n}\n",
    )
    .unwrap();
    fs::write(
        src.path().join("README.md"),
        "# Project\n\n## Authentication\n\nThe system uses token-based auth.\n",
    )
    .unwrap();
    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    index_directory(opts).unwrap();
    (src, idx)
}

#[test]
fn query_returns_relevant_file_in_top_results() {
    let (_src, idx) = build_fixture_index();
    let opts = SearchOptions {
        query: "authentication".to_string(),
        top_k: 3,
        index_dir: idx.path().to_path_buf(),
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
    };
    let results = search_index(opts).unwrap();
    assert!(!results.is_empty(), "should return results");
    let found_auth = results.iter().any(|r| {
        r.file_path.to_lowercase().contains("auth") || r.snippet.to_lowercase().contains("auth")
    });
    assert!(
        found_auth,
        "auth.rs or auth-related content should rank highly for 'authentication'"
    );
}

#[test]
fn unindexed_directory_returns_error() {
    let idx = TempDir::new().unwrap();
    let opts = SearchOptions {
        query: "anything".to_string(),
        top_k: 3,
        index_dir: idx.path().to_path_buf(),
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
    };
    let result = search_index(opts);
    assert!(
        result.is_err() || result.unwrap().is_empty(),
        "unindexed dir should return error or empty"
    );
}

#[test]
fn results_include_file_path_and_snippet() {
    let (_src, idx) = build_fixture_index();
    let opts = SearchOptions {
        query: "database connection".to_string(),
        top_k: 3,
        index_dir: idx.path().to_path_buf(),
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
    };
    let results = search_index(opts).unwrap();
    if !results.is_empty() {
        assert!(
            !results[0].file_path.is_empty(),
            "result should have file_path"
        );
        assert!(!results[0].snippet.is_empty(), "result should have snippet");
        assert!(results[0].score >= 0.0, "score should be non-negative");
    }
}

#[test]
fn search_returns_only_bm25_chunks() {
    let (_src, idx) = build_fixture_index();
    let opts = SearchOptions {
        query: "authenticate".to_string(),
        top_k: 10,
        index_dir: idx.path().to_path_buf(),
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
    };
    let results = search_index(opts).unwrap();
    assert!(!results.is_empty(), "should return results");
    assert!(
        results
            .iter()
            .all(|r| r.retrieval_source == ecotokens::search::query::RetrievalSource::Bm25),
        "with EmbedProvider::None, all results should have retrieval_source=Bm25"
    );
}

/// A local stand-in for Ollama that answers every embedding request with
/// `[1.0, 0.0]` and counts the requests.
fn start_counting_embedding_server() -> (
    String,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind embedding server");
    let url = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (server_calls, server_stop) = (Arc::clone(&calls), Arc::clone(&stop));
    let server = std::thread::spawn(move || {
        while !server_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    let mut buf = [0u8; 8192];
                    let _ = stream.read(&mut buf);
                    server_calls.fetch_add(1, Ordering::SeqCst);
                    let body = r#"{"embedding":[1.0,0.0]}"#;
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\n\
                         Content-Type: application/json\r\n\
                         Content-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("embedding server: {e}"),
            }
        }
    });
    (url, calls, stop, server)
}

/// Searches the fixture whose HNSW index was built by `stored_model` while
/// the provider is configured with `configured_model` (same dimension).
/// Returns the results and the number of embedding requests made.
fn search_with_stored_model(
    stored_model: &str,
    configured_model: &str,
) -> (Vec<ecotokens::search::query::SearchResult>, usize) {
    use ecotokens::config::settings::EmbedProvider;
    use ecotokens::search::hnsw::{HnswIndex, HnswMeta};

    let (_src, idx) = build_fixture_index();
    HnswIndex::build(&[("auth.rs::authenticate#fn".to_string(), vec![1.0, 0.0])])
        .save(idx.path())
        .unwrap();
    HnswMeta {
        model_id: stored_model.to_string(),
        dimension: 2,
        vector_count: 1,
        indexed_at: "2026-01-01T00:00:00Z".to_string(),
    }
    .save(idx.path())
    .unwrap();

    let (url, calls, stop, server) = start_counting_embedding_server();
    let results = search_index(SearchOptions {
        query: "authentication".to_string(),
        top_k: 3,
        index_dir: idx.path().to_path_buf(),
        embed_provider: EmbedProvider::Ollama {
            url,
            model: configured_model.to_string(),
        },
    })
    .unwrap();
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    server.join().unwrap();
    (results, calls.load(std::sync::atomic::Ordering::SeqCst))
}

#[test]
fn search_skips_hnsw_vectors_built_by_a_different_model() {
    use ecotokens::search::query::RetrievalSource;

    let (results, calls) = search_with_stored_model("old-model", "new-model");
    assert_eq!(calls, 0, "the query must not be embedded for another model");
    assert!(!results.is_empty());
    assert!(results
        .iter()
        .all(|result| result.retrieval_source == RetrievalSource::Bm25));
}

#[test]
fn search_uses_hnsw_vectors_built_by_the_configured_model() {
    use ecotokens::search::query::RetrievalSource;

    // Control for the test above: same setup, matching model.
    let (results, calls) = search_with_stored_model("new-model", "new-model");
    assert_eq!(calls, 1, "the query is embedded once");
    assert!(results
        .iter()
        .any(|result| result.retrieval_source != RetrievalSource::Bm25));
}
