use ecotokens::search::index::{index_directory, IndexOptions};
use std::fs;
use tempfile::TempDir;

fn make_fixture(dir: &TempDir) {
    fs::write(
        dir.path().join("main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("lib.rs"),
        "pub fn greet(name: &str) -> String {\n    format!(\"Hello {name}\")\n}\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("README.md"),
        "# MyProject\n\n## Installation\n\nRun cargo build.\n",
    )
    .unwrap();
}

fn start_embedding_server() -> (
    String,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind embedding server");
    let url = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = Arc::clone(&stop);
    let server = std::thread::spawn(move || {
        while !server_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf).expect("read embedding request");
                    let body = r#"{"embedding":[0.1,0.2,0.3,0.4]}"#;
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\n\
                         Content-Type: application/json\r\n\
                         Content-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .expect("send embedding response");
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("embedding server: {e}"),
            }
        }
    });
    (url, stop, server)
}

#[test]
fn index_empty_directory_succeeds() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    let stats = index_directory(opts).unwrap();
    assert_eq!(stats.file_count, 0);
}

#[test]
fn index_fixture_project_finds_files() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    make_fixture(&src);
    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    let stats = index_directory(opts).unwrap();
    assert!(
        stats.file_count >= 2,
        "should index at least 2 source files, got {}",
        stats.file_count
    );
    assert!(stats.chunk_count > 0, "should produce chunks");
}

#[test]
fn reset_clears_existing_index() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    make_fixture(&src);

    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    index_directory(opts).unwrap();

    // Reset
    let opts2 = IndexOptions {
        reset: true,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    let stats2 = index_directory(opts2).unwrap();
    assert!(
        stats2.file_count >= 2,
        "after reset, should re-index all files"
    );
}

#[test]
fn incremental_update_does_not_duplicate() {
    use std::thread;
    use std::time::Duration;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    make_fixture(&src);

    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    let stats1 = index_directory(opts.clone()).unwrap();
    assert!(stats1.file_count >= 2, "first pass should index files");

    // Modify one file to trigger re-indexing (wait to ensure mtime changes)
    thread::sleep(Duration::from_millis(1100));
    fs::write(
        src.path().join("main.rs"),
        "fn main() {\n    println!(\"updated\");\n}\n",
    )
    .unwrap();

    let stats2 = index_directory(opts).unwrap();
    // Incremental: should only have re-indexed the modified file
    assert_eq!(
        stats2.file_count, 1,
        "incremental should process only changed files"
    );
    assert!(stats2.chunk_count > 0, "changed file should produce chunks");
}

#[test]
fn incremental_update_prunes_stale_vectors_for_changed_file() {
    use ecotokens::search::hnsw::HnswIndex;
    use std::thread;
    use std::time::Duration;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    let file = src.path().join("main.rs");
    fs::write(&file, "fn old_name() {}\n").unwrap();

    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    index_directory(opts.clone()).unwrap();

    let stale_vectors = vec![("main.rs::old_name".to_string(), vec![1.0_f32, 0.0])];
    HnswIndex::build(&stale_vectors).save(idx.path()).unwrap();

    thread::sleep(Duration::from_millis(1100));
    fs::write(&file, "fn new_name() {}\n").unwrap();

    let stats = index_directory(opts).unwrap();

    assert_eq!(stats.vector_count, 0);
    assert!(
        HnswIndex::load(idx.path()).is_none(),
        "stale vectors for a changed file must not survive incremental reindex"
    );
}

#[test]
fn incremental_update_prunes_stale_vectors_when_manifest_is_missing() {
    use ecotokens::search::hnsw::HnswIndex;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(src.path().join("main.rs"), "fn keep() {}\n").unwrap();

    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    index_directory(opts.clone()).unwrap();
    fs::remove_file(idx.path().join("semantic_manifest.json")).unwrap();

    let vectors = vec![
        ("main.rs::keep#fn".to_string(), vec![1.0_f32, 0.0]),
        ("main.rs::stale#fn".to_string(), vec![0.0_f32, 1.0]),
    ];
    HnswIndex::build(&vectors).save(idx.path()).unwrap();

    let stats = index_directory(opts).unwrap();
    let embeddings = HnswIndex::load(idx.path()).unwrap().to_embeddings();

    assert_eq!(stats.vector_count, 1);
    assert!(embeddings.contains_key("main.rs::keep#fn"));
    assert!(!embeddings.contains_key("main.rs::stale#fn"));
}

#[test]
fn incremental_update_prunes_vectors_for_deleted_file() {
    use ecotokens::search::hnsw::HnswIndex;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(src.path().join("a.rs"), "fn alpha() {}\n").unwrap();
    fs::write(src.path().join("b.rs"), "fn beta() {}\n").unwrap();

    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    index_directory(opts.clone()).unwrap();

    let vectors = vec![
        ("a.rs::alpha#fn".to_string(), vec![1.0_f32, 0.0]),
        ("b.rs::beta#fn".to_string(), vec![0.0_f32, 1.0]),
    ];
    HnswIndex::build(&vectors).save(idx.path()).unwrap();
    fs::remove_file(src.path().join("b.rs")).unwrap();

    let stats = index_directory(opts).unwrap();
    let embeddings = HnswIndex::load(idx.path()).unwrap().to_embeddings();
    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(idx.path().join("semantic_manifest.json")).unwrap(),
    )
    .unwrap();

    assert_eq!(stats.vector_count, 1);
    assert!(embeddings.contains_key("a.rs::alpha#fn"));
    assert!(!embeddings.contains_key("b.rs::beta#fn"));
    assert!(manifest["files"]["a.rs"].is_object());
    assert!(manifest["files"].get("b.rs").is_none());
}

#[test]
fn incremental_update_removes_legacy_embeddings_when_no_vectors_remain() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(src.path().join("main.rs"), "fn main() {}\n").unwrap();

    let legacy = serde_json::json!({
        "deleted.rs::gone#fn": [1.0_f32, 0.0]
    });
    fs::write(
        idx.path().join("embeddings.json"),
        serde_json::to_string(&legacy).unwrap(),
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
    let stats = index_directory(opts).unwrap();

    assert_eq!(stats.vector_count, 0);
    assert!(!idx.path().join("hnsw_index.bin").exists());
    assert!(!idx.path().join("hnsw_meta.json").exists());
    assert!(!idx.path().join("embeddings.json").exists());
}

#[test]
fn incremental_update_removes_legacy_embeddings_after_successful_hnsw_save() {
    use ecotokens::search::hnsw::HnswIndex;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(src.path().join("main.rs"), "fn keep() {}\n").unwrap();

    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    index_directory(opts.clone()).unwrap();

    let legacy = serde_json::json!({
        "main.rs::keep#fn": [1.0_f32, 0.0]
    });
    fs::write(
        idx.path().join("embeddings.json"),
        serde_json::to_string(&legacy).unwrap(),
    )
    .unwrap();

    let stats = index_directory(opts).unwrap();

    assert_eq!(stats.vector_count, 1);
    assert!(HnswIndex::load(idx.path()).is_some());
    assert!(!idx.path().join("embeddings.json").exists());
}

#[test]
fn incremental_update_with_manifest_keeps_vector_count_stable() {
    use ecotokens::search::hnsw::HnswIndex;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(src.path().join("main.rs"), "fn keep() {}\n").unwrap();

    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    };
    index_directory(opts.clone()).unwrap();

    let vectors = vec![("main.rs::keep#fn".to_string(), vec![1.0_f32, 0.0])];
    HnswIndex::build(&vectors).save(idx.path()).unwrap();

    let stats = index_directory(opts).unwrap();
    let embeddings = HnswIndex::load(idx.path()).unwrap().to_embeddings();

    assert_eq!(stats.file_count, 0);
    assert_eq!(stats.vector_count, 1);
    assert!(embeddings.contains_key("main.rs::keep#fn"));
}

#[test]
fn chunks_the_embedding_provider_cannot_embed_are_counted() {
    use ecotokens::config::settings::EmbedProvider;

    let src = TempDir::new().unwrap();
    make_fixture(&src);
    let index = |embed_provider| {
        let idx = TempDir::new().unwrap();
        index_directory(IndexOptions {
            reset: true,
            path: src.path().to_path_buf(),
            index_dir: idx.path().to_path_buf(),
            progress: None,
            embed_provider,
            log_tx: None,
        })
        .unwrap()
    };

    // Nothing listens on port 1: every embedding request fails.
    let stats = index(EmbedProvider::Ollama {
        url: "http://127.0.0.1:1".to_string(),
        model: "m".to_string(),
    });
    assert!(stats.chunk_count > 0);
    assert_eq!(stats.vector_count, 0);
    assert_eq!(stats.embed_failed_count, stats.chunk_count);

    // Without a provider there is nothing to fail.
    assert_eq!(index(EmbedProvider::None).embed_failed_count, 0);
}

#[test]
fn unreachable_provider_after_model_change_keeps_existing_hnsw_index() {
    use ecotokens::config::settings::EmbedProvider;
    use ecotokens::search::hnsw::{HnswIndex, HnswMeta};

    let src = TempDir::new().unwrap();
    make_fixture(&src);
    let idx = TempDir::new().unwrap();

    // Existing semantic index built with an older model.
    index_directory(IndexOptions {
        reset: true,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: EmbedProvider::None,
        log_tx: None,
    })
    .unwrap();
    HnswIndex::build(&[("main.rs::main#fn".to_string(), vec![1.0, 0.0])])
        .save(idx.path())
        .unwrap();
    HnswMeta {
        model_id: "old-model".to_string(),
        dimension: 2,
        vector_count: 1,
        indexed_at: "2026-01-01T00:00:00Z".to_string(),
    }
    .save(idx.path())
    .unwrap();

    // The new provider is unreachable: the existing index must survive.
    let new_provider = EmbedProvider::Ollama {
        url: "http://127.0.0.1:1".to_string(),
        model: "new-model".to_string(),
    };
    let opts = IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: new_provider.clone(),
        log_tx: None,
    };
    let stats = index_directory(opts.clone()).unwrap();

    assert!(stats.embed_failed_count > 0);
    let kept_embeddings = HnswIndex::load(idx.path())
        .expect("HNSW index was wiped although the new provider produced no vectors")
        .to_embeddings();
    assert_eq!(
        kept_embeddings.get("main.rs::main#fn").map(Vec::as_slice),
        Some(&[1.0, 0.0][..]),
        "the previous model's vectors should remain untouched"
    );
    assert_eq!(
        HnswMeta::load(idx.path()).unwrap().model_id,
        "old-model",
        "a failed rebuild must not claim the old vectors belong to the new model"
    );

    // A watcher can call indexing repeatedly while the provider is down. The
    // saved timestamps and retry backoff avoid repeating the full embed pass.
    let retry = idx.path().join("hnsw_retry.json");
    assert!(
        retry.exists(),
        "failed model rebuild should schedule a retry"
    );
    let next = index_directory(opts.clone()).unwrap();
    assert_eq!(
        next.file_count, 0,
        "unchanged files should stay incremental"
    );
    assert_eq!(
        next.embed_failed_count, 0,
        "cooldown should skip embedding calls"
    );
    assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "old-model");

    // Simulate the retry deadline elapsing, then recover the provider.
    let mut retry_state: serde_json::Value =
        serde_json::from_slice(&fs::read(&retry).unwrap()).unwrap();
    retry_state["retry_at"] = serde_json::json!(0);
    fs::write(&retry, serde_json::to_vec(&retry_state).unwrap()).unwrap();
    let (url, stop, server) = start_embedding_server();
    let mut recovered_opts = opts;
    recovered_opts.embed_provider = EmbedProvider::Ollama {
        url,
        model: "new-model".to_string(),
    };
    let recovered = index_directory(recovered_opts).unwrap();
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    server.join().unwrap();
    assert_eq!(recovered.embed_failed_count, 0);
    assert!(recovered.vector_count > 0);
    assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "new-model");
    assert!(
        !retry.exists(),
        "successful rebuild should clear retry state"
    );
}

#[test]
fn same_model_outage_does_not_retain_the_old_index_after_file_changes() {
    use ecotokens::config::settings::EmbedProvider;
    use ecotokens::search::hnsw::{HnswIndex, HnswMeta};

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(
        src.path().join("main.rs"),
        "fn main() { println!(\"old\"); }\n",
    )
    .unwrap();
    index_directory(IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: EmbedProvider::None,
        log_tx: None,
    })
    .unwrap();
    HnswIndex::build(&[("main.rs::main#fn".to_string(), vec![1.0, 0.0])])
        .save(idx.path())
        .unwrap();
    HnswMeta {
        model_id: "same-model".to_string(),
        dimension: 2,
        vector_count: 1,
        indexed_at: "2026-01-01T00:00:00Z".to_string(),
    }
    .save(idx.path())
    .unwrap();

    edit_file(
        &src.path().join("main.rs"),
        "fn main() { println!(\"new\"); }\n",
    );
    let stats = index_directory(IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: EmbedProvider::Ollama {
            url: "http://127.0.0.1:1".to_string(),
            model: "same-model".to_string(),
        },
        log_tx: None,
    })
    .unwrap();

    assert!(stats.embed_failed_count > 0);
    assert!(HnswIndex::load(idx.path()).is_none());
    assert!(HnswMeta::load(idx.path()).is_none());
}

/// An Ollama provider for `model` that refuses every connection.
fn unreachable_ollama(model: &str) -> ecotokens::config::settings::EmbedProvider {
    ecotokens::config::settings::EmbedProvider::Ollama {
        url: "http://127.0.0.1:1".to_string(),
        model: model.to_string(),
    }
}

fn opts_with(
    src: &TempDir,
    idx: &std::path::Path,
    provider: ecotokens::config::settings::EmbedProvider,
) -> IndexOptions {
    IndexOptions {
        embed_provider: provider,
        ..opts_for(src, idx)
    }
}

/// Indexes the `make_fixture` files and stores an HNSW index that claims to
/// come from `model`, with one vector for `main.rs` and one for `lib.rs`.
fn seed_model_index(src: &TempDir, idx: &std::path::Path, model: &str) {
    use ecotokens::search::hnsw::{HnswIndex, HnswMeta};

    make_fixture(src);
    index_directory(opts_for(src, idx)).unwrap();
    HnswIndex::build(&[
        ("main.rs::main#fn".to_string(), vec![1.0, 0.0]),
        ("lib.rs::greet#fn".to_string(), vec![0.0, 1.0]),
    ])
    .save(idx)
    .unwrap();
    HnswMeta {
        model_id: model.to_string(),
        dimension: 2,
        vector_count: 2,
        indexed_at: "2026-01-01T00:00:00Z".to_string(),
    }
    .save(idx)
    .unwrap();
}

/// Writes `content` to `path` and moves its mtime forward, so an index run
/// sees the change without waiting for the next second.
fn edit_file(path: &std::path::Path, content: &str) {
    fs::write(path, content).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5))
        .unwrap();
}

fn write_retry_state(idx: &std::path::Path, model: &str, retry_at: i64) {
    let state = serde_json::json!({ "model_id": model, "failures": 3, "retry_at": retry_at });
    fs::write(idx.join("hnsw_retry.json"), state.to_string()).unwrap();
}

#[test]
fn reset_during_the_backoff_embeds_with_the_new_provider() {
    use ecotokens::config::settings::EmbedProvider;
    use ecotokens::search::hnsw::HnswMeta;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    seed_model_index(&src, idx.path(), "old-model");
    index_directory(opts_with(&src, idx.path(), unreachable_ollama("new-model"))).unwrap();
    assert!(idx.path().join("hnsw_retry.json").exists());

    // The provider is back before the retry is due: `--reset` must not wait.
    let (url, stop, server) = start_embedding_server();
    let mut opts = opts_with(
        &src,
        idx.path(),
        EmbedProvider::Ollama {
            url,
            model: "new-model".to_string(),
        },
    );
    opts.reset = true;
    let stats = index_directory(opts).unwrap();
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    server.join().unwrap();

    assert!(stats.vector_count > 0, "{stats:?}");
    assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "new-model");
    assert!(!idx.path().join("hnsw_retry.json").exists());
}

#[test]
fn an_interrupted_model_change_keeps_the_previous_index() {
    use ecotokens::search::hnsw::{HnswIndex, HnswMeta};
    use ecotokens::search::index::index_directory_until;
    use std::sync::atomic::AtomicBool;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    seed_model_index(&src, idx.path(), "old-model");

    // Cancelled before the first file: no vector, no failure.
    let opts = opts_with(&src, idx.path(), unreachable_ollama("new-model"));
    let stats = index_directory_until(opts, &AtomicBool::new(true)).unwrap();

    assert_eq!(stats.embed_failed_count, 0);
    assert_eq!(
        HnswIndex::load(idx.path()).unwrap().to_embeddings().len(),
        2
    );
    assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "old-model");
    assert!(
        !idx.path().join("hnsw_retry.json").exists(),
        "an interruption is not a provider failure"
    );
}

#[test]
fn files_edited_while_the_new_model_is_down_lose_their_old_vectors() {
    use ecotokens::search::hnsw::{HnswIndex, HnswMeta};

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    seed_model_index(&src, idx.path(), "old-model");
    let opts = opts_with(&src, idx.path(), unreachable_ollama("new-model"));
    index_directory(opts.clone()).unwrap();
    assert_eq!(
        HnswIndex::load(idx.path()).unwrap().to_embeddings().len(),
        2,
        "unchanged files keep their vectors"
    );

    // Chunk ids survive an edit: the kept vector of `main.rs` no longer
    // matches its content and must not be reused if the old model comes back.
    edit_file(
        &src.path().join("main.rs"),
        "fn main() {\n    println!(\"edited\");\n}\n",
    );
    index_directory(opts).unwrap();

    let kept = HnswIndex::load(idx.path()).unwrap().to_embeddings();
    assert!(!kept.contains_key("main.rs::main#fn"), "{kept:?}");
    assert!(kept.contains_key("lib.rs::greet#fn"));
    let meta = HnswMeta::load(idx.path()).unwrap();
    assert_eq!(meta.model_id, "old-model");
    assert_eq!(meta.vector_count, 1);
}

#[test]
fn a_retry_deadline_beyond_the_longest_backoff_is_due() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    seed_model_index(&src, idx.path(), "old-model");
    // Written by a clock one day ahead of the current one.
    write_retry_state(
        idx.path(),
        "new-model",
        chrono::Utc::now().timestamp() + 86_400,
    );

    let stats =
        index_directory(opts_with(&src, idx.path(), unreachable_ollama("new-model"))).unwrap();

    assert!(
        stats.embed_failed_count > 0,
        "the retry should be attempted"
    );
}

#[test]
fn publishing_one_model_keeps_the_retry_state_of_another() {
    use ecotokens::config::settings::EmbedProvider;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    make_fixture(&src);
    // The configured model is in backoff while a run with another model (a
    // watcher started before the config change) publishes its vectors.
    write_retry_state(
        idx.path(),
        "new-model",
        chrono::Utc::now().timestamp() + 600,
    );
    let (url, stop, server) = start_embedding_server();
    let stats = index_directory(opts_with(
        &src,
        idx.path(),
        EmbedProvider::Ollama {
            url,
            model: "old-model".to_string(),
        },
    ))
    .unwrap();
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    server.join().unwrap();

    assert!(stats.vector_count > 0);
    assert!(idx.path().join("hnsw_retry.json").exists());
}

#[test]
fn a_model_change_stops_calling_a_failing_provider() {
    use ecotokens::search::hnsw::HnswMeta;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    for i in 0..15 {
        fs::write(
            src.path().join(format!("f{i}.rs")),
            format!("fn f{i}() {{}}\n"),
        )
        .unwrap();
    }
    index_directory(opts_for(&src, idx.path())).unwrap();
    HnswMeta {
        model_id: "old-model".to_string(),
        dimension: 2,
        vector_count: 0,
        indexed_at: "2026-01-01T00:00:00Z".to_string(),
    }
    .save(idx.path())
    .unwrap();

    let stats =
        index_directory(opts_with(&src, idx.path(), unreachable_ollama("new-model"))).unwrap();

    // MODEL_CHANGE_FAILURE_LIMIT consecutive failures, then no more calls.
    assert_eq!(stats.chunk_count, 15);
    assert_eq!(stats.embed_failed_count, 10, "{stats:?}");
}

/// Segment ids that `meta.json` still references, as 32-char hex file prefixes.
fn live_segment_ids(index_dir: &std::path::Path) -> std::collections::HashSet<String> {
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(index_dir.join("meta.json")).unwrap()).unwrap();
    meta["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["segment_id"].as_str().unwrap().replace('-', ""))
        .collect()
}

#[test]
fn reindexing_leaves_no_orphan_segment_files() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    make_fixture(&src);

    for round in 0..4 {
        // The index stores mtimes at one-second resolution.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(
            src.path().join("main.rs"),
            format!("fn main() {{ let round = {round}; }}\n"),
        )
        .unwrap();
        index_directory(IndexOptions {
            reset: false,
            path: src.path().to_path_buf(),
            index_dir: idx.path().to_path_buf(),
            progress: None,
            embed_provider: ecotokens::config::settings::EmbedProvider::None,
            log_tx: None,
        })
        .unwrap();
    }

    let live = live_segment_ids(idx.path());
    let orphans: Vec<String> = fs::read_dir(idx.path())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.len() > 33 && n.as_bytes()[32] == b'.')
        .filter(|n| !live.contains(&n[..32]))
        .collect();
    assert!(
        orphans.is_empty(),
        "segment files no longer referenced by meta.json: {orphans:?}"
    );
}

#[test]
fn markdown_extension_is_indexed() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(
        src.path().join("GUIDE.markdown"),
        "# Guide\n\n## Usage\n\nRun the tool.\n",
    )
    .unwrap();

    let stats = index_directory(IndexOptions {
        reset: true,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    })
    .unwrap();

    assert_eq!(stats.file_count, 1, ".markdown files should be indexed");
    assert!(
        stats.chunk_count > 0,
        ".markdown file should produce chunks"
    );
}

#[test]
fn go_java_shell_html_css_files_are_indexed_with_symbols() {
    use ecotokens::search::query::{search_index, SearchOptions};
    use ecotokens::search::symbols::lookup_symbol;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    let files = [
        ("main.go", "package main\n\nfunc main() {}\n"),
        ("App.java", "public class App {\n    void run() {}\n}\n"),
        (
            "build.sh",
            "#!/bin/sh\nbuild() { echo hi; }\necho toplevelmarker\n",
        ),
        (
            "index.html",
            "<!DOCTYPE html>\n<html><body><div id=\"main\">Hi</div></body></html>\n",
        ),
        ("site.css", "body {\n    margin: 0;\n}\n"),
    ];
    for (name, content) in files {
        fs::write(src.path().join(name), content).unwrap();
    }
    for (name, _) in files {
        let ext = name.rsplit('.').next().unwrap();
        assert!(
            ecotokens::search::is_code_extension(ext),
            ".{ext} should be parsed for symbols"
        );
    }

    let stats = index_directory(IndexOptions {
        reset: true,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    })
    .unwrap();

    assert_eq!(stats.file_count, files.len() as u32);
    // Go is split by symbols; Java, shell, HTML and CSS by lines, one window
    // each here.
    assert_eq!(stats.symbolic_chunk_count, 1);
    assert_eq!(stats.chunk_count, files.len() as u32);

    for id in [
        "main.go::main#fn",
        "App.java::run#fn",
        "build.sh::build#fn",
        "index.html::main#element",
        "site.css::body#rule",
    ] {
        assert!(
            lookup_symbol(id, idx.path()).unwrap().is_some(),
            "symbol {id} should be indexed"
        );
    }

    // A shell command outside any function stays searchable.
    let results = search_index(SearchOptions {
        query: "toplevelmarker".to_string(),
        top_k: 3,
        index_dir: idx.path().to_path_buf(),
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
    })
    .unwrap();
    assert!(
        results.iter().any(|r| r.file_path == "build.sh"),
        "top-level shell code should be found, got: {results:?}"
    );
}

#[test]
fn noisy_directories_are_not_indexed_outside_git() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(src.path().join("main.rs"), "fn main() {}\n").unwrap();
    for noisy in [".cache/browser", "node_modules/pkg", ".venv/lib"] {
        let dir = src.path().join(noisy);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("noise.json"), "{\"a\": 1}\n").unwrap();
    }

    let stats = index_directory(IndexOptions {
        reset: true,
        path: src.path().to_path_buf(),
        index_dir: idx.path().to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    })
    .unwrap();

    assert_eq!(stats.file_count, 1, "only main.rs should be indexed");
    assert_eq!(
        ecotokens::search::index::count_indexable_files(src.path()),
        1
    );
}

#[test]
fn is_in_noisy_dir_checks_directories_only() {
    use ecotokens::search::is_in_noisy_dir;
    use std::path::Path;
    assert!(is_in_noisy_dir(Path::new(".cache/browser/index.json")));
    assert!(is_in_noisy_dir(Path::new("web/node_modules/x/index.js")));
    assert!(!is_in_noisy_dir(Path::new("src/cache/mod.rs")));
    assert!(
        !is_in_noisy_dir(Path::new("venv")),
        "a file named venv is not a dir"
    );
}

// ── #174: chunks without a vector are retried, deletions survive a model change

mod issue_174 {
    use ecotokens::config::settings::EmbedProvider;
    use ecotokens::search::hnsw::HnswIndex;
    use ecotokens::search::index::{index_directory, IndexOptions, IndexStats};
    use ecotokens::search::query::{search_index, SearchOptions};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tempfile::TempDir;

    /// A fake Ollama `/api/embed` endpoint: it answers a vector while it has
    /// successes left, then fails, and counts the requests it receives.
    struct FakeOllama {
        url: String,
        ok_left: Arc<AtomicUsize>,
        requests: Arc<AtomicUsize>,
    }

    impl FakeOllama {
        fn start(up: bool) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let ok_left = Arc::new(AtomicUsize::new(if up { usize::MAX } else { 0 }));
            let requests = Arc::new(AtomicUsize::new(0));
            let (ok_t, requests_t) = (ok_left.clone(), requests.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let mut buf = [0u8; 65536];
                    let _ = stream.read(&mut buf);
                    requests_t.fetch_add(1, Ordering::SeqCst);
                    let ok = ok_t
                        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                        .is_ok();
                    let (status, body) = if ok {
                        ("200 OK", r#"{"embeddings":[[0.6,0.8,0.1]]}"#)
                    } else {
                        (
                            "500 Internal Server Error",
                            r#"{"error":"model not loaded"}"#,
                        )
                    };
                    let http = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(http.as_bytes());
                }
            });
            Self {
                url,
                ok_left,
                requests,
            }
        }

        fn provider(&self, model: &str) -> EmbedProvider {
            EmbedProvider::Ollama {
                url: self.url.clone(),
                model: model.to_string(),
            }
        }

        fn set_up(&self, up: bool) {
            self.ok_left
                .store(if up { usize::MAX } else { 0 }, Ordering::SeqCst);
        }

        /// Answer `n` more requests, then fail.
        fn fail_after(&self, n: usize) {
            self.ok_left.store(n, Ordering::SeqCst);
        }

        fn requests(&self) -> usize {
            self.requests.load(Ordering::SeqCst)
        }
    }

    fn index(src: &TempDir, idx: &TempDir, provider: EmbedProvider) -> IndexStats {
        index_directory(IndexOptions {
            reset: false,
            path: src.path().to_path_buf(),
            index_dir: idx.path().to_path_buf(),
            progress: None,
            embed_provider: provider,
            log_tx: None,
        })
        .unwrap()
    }

    fn vector_count(idx: &TempDir) -> usize {
        HnswIndex::load(idx.path()).map_or(0, |h| h.len())
    }

    /// One line-chunked text file per name, each a single chunk.
    fn write_files(src: &TempDir, names: &[&str]) {
        for name in names {
            std::fs::write(src.path().join(name), format!("notes about {name}\n")).unwrap();
        }
    }

    #[test]
    fn disabled_embeddings_keep_vectors_searchable_when_the_same_model_returns() {
        use ecotokens::search::hnsw::HnswMeta;
        use ecotokens::search::query::RetrievalSource;

        let (src, idx) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let ollama = FakeOllama::start(true);
        write_files(&src, &["kept.txt"]);
        index(&src, &idx, ollama.provider("old"));
        write_files(&src, &["added.txt"]);
        index(&src, &idx, EmbedProvider::None);
        assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "old");

        // No lexical match: the stored vector must work even before reindexing.
        let hits = search_index(SearchOptions {
            query: "zanzibar".into(),
            top_k: 5,
            index_dir: idx.path().to_path_buf(),
            embed_provider: ollama.provider("old"),
        })
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file_path, "kept.txt");
        assert_eq!(hits[0].retrieval_source, RetrievalSource::Vector);

        let before = ollama.requests();
        index(&src, &idx, ollama.provider("old"));
        assert_eq!(
            ollama.requests() - before,
            1,
            "only added.txt needs a vector"
        );
        assert_eq!(vector_count(&idx), 2);
    }

    #[test]
    fn disabled_embeddings_do_not_hide_a_model_change() {
        use ecotokens::search::hnsw::HnswMeta;

        let (src, idx) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let ollama = FakeOllama::start(true);
        write_files(&src, &["a.txt", "b.txt"]);
        index(&src, &idx, ollama.provider("old"));
        index(&src, &idx, EmbedProvider::Legacy);
        assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "old");

        let before = ollama.requests();
        index(&src, &idx, ollama.provider("new"));
        assert_eq!(ollama.requests() - before, 2);
        assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "new");
    }

    #[test]
    fn an_empty_stored_model_name_requires_fresh_vectors() {
        use ecotokens::search::hnsw::HnswMeta;

        let (src, idx) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let ollama = FakeOllama::start(true);
        write_files(&src, &["a.txt"]);
        index(&src, &idx, ollama.provider("m"));
        let mut meta = HnswMeta::load(idx.path()).unwrap();
        meta.model_id.clear();
        meta.save(idx.path()).unwrap();

        let before = ollama.requests();
        index(&src, &idx, ollama.provider("m"));
        assert_eq!(ollama.requests() - before, 1);
        assert_eq!(HnswMeta::load(idx.path()).unwrap().model_id, "m");
    }

    #[test]
    fn chunks_left_without_a_vector_are_embedded_once_the_provider_is_back() {
        let (src, idx) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        write_files(&src, &["a.txt", "b.txt"]);
        let ollama = FakeOllama::start(false);

        let down = index(&src, &idx, ollama.provider("m"));
        assert_eq!(down.embed_failed_count, 2);
        assert_eq!(vector_count(&idx), 0);

        // No file changed: before #174 both files were skipped as unchanged
        // and stayed without a vector until their next edit.
        ollama.set_up(true);
        let back = index(&src, &idx, ollama.provider("m"));
        assert_eq!(back.embed_failed_count, 0);
        assert_eq!(vector_count(&idx), 2, "missing vectors were not retried");

        // Complete now: a further run sends no request at all.
        let before = ollama.requests();
        index(&src, &idx, ollama.provider("m"));
        assert_eq!(ollama.requests(), before);
    }

    #[test]
    fn partial_failure_after_a_model_change_is_retried_on_the_next_run() {
        let (src, idx) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        write_files(&src, &["a.txt", "b.txt", "c.txt"]);
        let ollama = FakeOllama::start(true);
        index(&src, &idx, ollama.provider("old"));

        // The model change re-embeds everything; the provider answers once,
        // then fails. The stored model becomes "new" with a single vector.
        ollama.fail_after(1);
        let partial = index(&src, &idx, ollama.provider("new"));
        assert_eq!(partial.embed_model.as_deref(), Some("new"));
        assert_eq!(partial.embed_failed_count, 2);
        assert_eq!(vector_count(&idx), 1);

        // Same model, no file changed: the two missing vectors are retried.
        ollama.set_up(true);
        index(&src, &idx, ollama.provider("new"));
        assert_eq!(vector_count(&idx), 3, "missing vectors were not retried");
    }

    #[test]
    fn a_provider_that_stays_down_costs_a_bounded_number_of_retries_per_run() {
        let (src, idx) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let names: Vec<String> = (0..10).map(|i| format!("f{i}.txt")).collect();
        write_files(&src, &names.iter().map(String::as_str).collect::<Vec<_>>());
        let ollama = FakeOllama::start(false);
        index(&src, &idx, ollama.provider("m"));

        let before = ollama.requests();
        let stats = index(&src, &idx, ollama.provider("m"));
        let retries = ollama.requests() - before;
        assert!(
            (1..=3).contains(&retries),
            "expected at most 3 retry requests for 10 missing chunks, got {retries}"
        );
        assert_eq!(stats.embed_failed_count as usize, retries);
    }

    #[test]
    fn file_deleted_before_a_model_change_leaves_the_bm25_index() {
        let (src, idx) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        std::fs::write(src.path().join("keep.txt"), "keep this one\n").unwrap();
        std::fs::write(src.path().join("gone.txt"), "zanzibar quokka ghost\n").unwrap();
        let ollama = FakeOllama::start(true);
        index(&src, &idx, ollama.provider("old"));

        std::fs::remove_file(src.path().join("gone.txt")).unwrap();
        index(&src, &idx, ollama.provider("new"));

        let hits = search_index(SearchOptions {
            query: "zanzibar".to_string(),
            top_k: 5,
            index_dir: idx.path().to_path_buf(),
            embed_provider: EmbedProvider::None,
        })
        .unwrap();
        assert!(
            hits.iter().all(|h| h.file_path != "gone.txt"),
            "deleted file still in BM25 after the model change: {hits:?}"
        );
    }
}

// ── A commit interrupted midway must not leave the index stuck ───────────────

/// Copy the flat files of an index directory.
fn copy_index_dir(from: &std::path::Path, to: &std::path::Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

fn index_no_embeddings(src: &TempDir, idx: &std::path::Path) -> tantivy::Result<()> {
    index_directory(opts_for(src, idx)).map(|_| ())
}

#[test]
fn leftovers_of_an_interrupted_commit_do_not_block_the_next_run() {
    let (src, idx, next_opstamp) = index_stuck_on_leftovers(true);

    index_no_embeddings(&src, idx.path()).expect("commit blocked by the leftovers");
    assert_eq!(committed_opstamp(idx.path()), Some(next_opstamp));
}

fn index_meta(dir: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(dir.join("meta.json")).unwrap()).unwrap()
}

fn committed_opstamp(dir: &std::path::Path) -> Option<u64> {
    index_meta(dir)["opstamp"].as_u64()
}

/// Plants the delete files the next commit will write, as a commit killed
/// midway leaves them, and returns the opstamp that commit will reach.
/// `register` also lists them in `.managed.json`, as tantivy does before
/// creating a file; without it they are what a power loss can leave.
/// `None` when the next commit writes no delete file: see
/// [`index_stuck_on_leftovers`].
fn plant_next_delete_files(src: &TempDir, idx: &std::path::Path, register: bool) -> Option<u64> {
    let probe = TempDir::new().unwrap();
    copy_index_dir(idx, probe.path());
    index_no_embeddings(src, probe.path()).unwrap();
    let next_opstamp = committed_opstamp(probe.path()).unwrap();
    let suffix = format!(".{next_opstamp}.del");
    if !fs::read_dir(probe.path())
        .unwrap()
        .any(|e| e.unwrap().file_name().to_string_lossy().ends_with(&suffix))
    {
        return None;
    }
    let managed_path = idx.join(".managed.json");
    let mut managed: Vec<String> =
        serde_json::from_str(&fs::read_to_string(&managed_path).unwrap()).unwrap();
    for segment in index_meta(idx)["segments"].as_array().unwrap() {
        let id = segment["segment_id"].as_str().unwrap().replace('-', "");
        let name = format!("{id}.{next_opstamp}.del");
        fs::write(idx.join(&name), b"").unwrap();
        managed.push(name);
    }
    if register {
        fs::write(&managed_path, serde_json::to_string(&managed).unwrap()).unwrap();
    }
    Some(next_opstamp)
}

/// An index whose next run, after `lib.rs` is deleted, reaches an opstamp at
/// which delete files were left behind; returns the source, the index and
/// that opstamp.
///
/// Tantivy spreads documents over several indexing threads, so `lib.rs` may
/// end up alone in its segment: deleting it then drops the whole segment and
/// the commit writes no delete file, which would make the test prove nothing.
/// That depends on thread timing, so the setup is retried on a fresh index.
fn index_stuck_on_leftovers(register: bool) -> (TempDir, TempDir, u64) {
    for _ in 0..20 {
        let src = TempDir::new().unwrap();
        let idx = TempDir::new().unwrap();
        make_fixture(&src);
        index_no_embeddings(&src, idx.path()).unwrap();
        fs::remove_file(src.path().join("lib.rs")).unwrap();
        if let Some(next_opstamp) = plant_next_delete_files(&src, idx.path(), register) {
            return (src, idx, next_opstamp);
        }
    }
    panic!("no run wrote a delete file: the test would prove nothing");
}

#[test]
fn unmanaged_leftover_delete_files_do_not_block_the_next_run() {
    let (src, idx, next_opstamp) = index_stuck_on_leftovers(false);

    index_no_embeddings(&src, idx.path()).expect("commit blocked by unmanaged leftovers");
    assert_eq!(committed_opstamp(idx.path()), Some(next_opstamp));
}

// ── Stopping a run early and running runs side by side ────────────────────────

fn opts_for(src: &TempDir, idx: &std::path::Path) -> IndexOptions {
    IndexOptions {
        reset: false,
        path: src.path().to_path_buf(),
        index_dir: idx.to_path_buf(),
        progress: None,
        embed_provider: ecotokens::config::settings::EmbedProvider::None,
        log_tx: None,
    }
}

fn bm25_paths(idx: &std::path::Path, query: &str) -> Vec<String> {
    use ecotokens::config::settings::EmbedProvider;
    use ecotokens::search::query::{search_index, SearchOptions};
    search_index(SearchOptions {
        query: query.to_string(),
        top_k: 10,
        index_dir: idx.to_path_buf(),
        embed_provider: EmbedProvider::None,
    })
    .unwrap()
    .into_iter()
    .map(|h| h.file_path)
    .collect()
}

#[test]
fn an_interrupted_run_deletes_nothing_and_the_next_run_finishes_the_work() {
    use ecotokens::search::index::index_directory_until;
    use std::sync::atomic::AtomicBool;

    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    fs::write(src.path().join("a.txt"), "zanzibar alpha\n").unwrap();
    fs::write(src.path().join("b.txt"), "zanzibar beta\n").unwrap();
    index_directory(opts_for(&src, idx.path())).unwrap();

    // Stopped before the first file: the walk sees nothing, which must not be
    // read as "every file was deleted".
    fs::write(src.path().join("c.txt"), "zanzibar gamma\n").unwrap();
    let stats = index_directory_until(opts_for(&src, idx.path()), &AtomicBool::new(true)).unwrap();
    assert_eq!(stats.file_count, 0);
    assert_eq!(stats.total_file_count, 2, "{stats:?}");
    let mut hits = bm25_paths(idx.path(), "zanzibar");
    hits.sort();
    assert_eq!(hits, ["a.txt", "b.txt"]);

    index_directory(opts_for(&src, idx.path())).unwrap();
    let mut hits = bm25_paths(idx.path(), "zanzibar");
    hits.sort();
    assert_eq!(hits, ["a.txt", "b.txt", "c.txt"]);
}

#[test]
fn runs_on_the_same_index_wait_for_each_other() {
    let src = TempDir::new().unwrap();
    let idx = TempDir::new().unwrap();
    make_fixture(&src);
    // Without the ecotokens lock, the second run fails on tantivy's writer lock.
    let runs: Vec<_> = (0..4)
        .map(|_| {
            let opts = opts_for(&src, idx.path());
            std::thread::spawn(move || index_directory(opts).map(|_| ()))
        })
        .collect();
    for run in runs {
        run.join().unwrap().expect("concurrent run failed");
    }
    assert!(!bm25_paths(idx.path(), "greet").is_empty());
}

#[test]
fn the_index_lock_lives_beside_the_index_directory() {
    use ecotokens::search::index::index_lock_path;
    use std::path::Path;
    assert_eq!(
        index_lock_path(Path::new("/x/index/abc")),
        Path::new("/x/index/abc.lock")
    );
    assert_eq!(
        index_lock_path(Path::new("/x/index/abc/")),
        Path::new("/x/index/abc.lock")
    );
}
