use ecotokens::config::settings::{EmbedProvider, Settings};

#[cfg(test)]
mod tests {
    use super::*;

    // T012
    #[test]
    fn embed_provider_default_is_candle() {
        let settings = Settings::default();
        match settings.embed_provider {
            EmbedProvider::Candle { ref model } => {
                assert!(
                    model.contains("MiniLM"),
                    "expected MiniLM model, got {model}"
                );
            }
            other => panic!("expected EmbedProvider::Candle, got {other:?}"),
        }
    }

    // T060 — config ollama typée → désérialisée en EmbedProvider::Ollama
    #[test]
    fn ollama_typed_deserializes_to_ollama_variant() {
        let json = r#"{
            "embed_provider": {
                "type": "ollama",
                "url": "http://localhost:11434",
                "model": "nomic-embed-text"
            }
        }"#;
        let settings: Settings = serde_json::from_str(json).expect("json parse failed");
        assert_eq!(
            settings.embed_provider,
            EmbedProvider::Ollama {
                url: "http://localhost:11434".to_string(),
                model: "nomic-embed-text".to_string(),
            }
        );
    }

    // T_OLLAMA — nécessite Ollama en marche avec qwen3-embedding:latest → ignore en CI
    #[test]
    #[ignore]
    fn ollama_provider_embeds_text() {
        use ecotokens::search::embed::embed_text;

        let provider = EmbedProvider::Ollama {
            url: "http://localhost:11434".to_string(),
            model: "qwen3-embedding:latest".to_string(),
        };
        let vec = embed_text("hello world", &provider).expect("ollama embed failed");
        assert!(!vec.is_empty(), "expected non-empty vector");
        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!(
            (norm - 1.0).abs() < 0.01,
            "vector should be L2-normalised, got norm={norm}"
        );
    }

    // T061 — migration: config lm_studio legacy → désérialisée en EmbedProvider::Legacy
    #[test]
    fn lmstudio_legacy_deserializes_to_legacy_variant() {
        let json = r#"{
            "embed_provider": {
                "type": "lm_studio",
                "url": "http://localhost:1234",
                "model": "nomic-embed-text-v1.5"
            }
        }"#;
        let settings: Settings = serde_json::from_str(json).expect("json parse failed");
        assert_eq!(settings.embed_provider, EmbedProvider::Legacy);
    }

    // T031 — nécessite le téléchargement du modèle (~90 MB) → ignore en CI
    #[test]
    #[ignore]
    fn candle_provider_embeds_text() {
        use ecotokens::embed::candle::CandleProvider;

        let provider = CandleProvider::new("sentence-transformers/all-MiniLM-L6-v2")
            .expect("CandleProvider::new failed");
        let vec = provider.embed("hello world").expect("embed failed");
        assert_eq!(vec.len(), 384, "expected 384-dim vector");

        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!(
            (norm - 1.0).abs() < 0.01,
            "vector should be L2-normalised, got norm={norm}"
        );
    }

    // T032 — fallback BM25 si le provider échoue
    #[test]
    fn fallback_bm25_when_provider_fails() {
        use ecotokens::search::embed::embed_text;

        // EmbedProvider::None retourne toujours None → BM25 fallback
        let result = embed_text("test query", &EmbedProvider::None);
        assert!(result.is_none(), "None provider should return None");
        // L'appelant (search_index) gère le fallback BM25 si None
    }

    // ── hf_cache_lookup ──────────────────────────────────────────────────────

    use ecotokens::embed::candle::hf_cache_lookup;

    const MODEL: &str = "sentence-transformers/all-MiniLM-L6-v2";
    const FILES: [&str; 3] = ["tokenizer.json", "config.json", "model.safetensors"];

    /// Lay out a hub cache with `refs/main` holding `ref_content` and a
    /// snapshot `abc123` holding `files`.
    fn hub_with(ref_content: &str, files: &[&str]) -> tempfile::TempDir {
        let hub = tempfile::TempDir::new().unwrap();
        let repo = hub
            .path()
            .join("models--sentence-transformers--all-MiniLM-L6-v2");
        std::fs::create_dir_all(repo.join("refs")).unwrap();
        std::fs::write(repo.join("refs").join("main"), ref_content).unwrap();
        let snap = repo.join("snapshots").join("abc123");
        std::fs::create_dir_all(&snap).unwrap();
        for f in files {
            std::fs::write(snap.join(f), b"x").unwrap();
        }
        hub
    }

    #[test]
    fn hf_cache_lookup_finds_the_main_snapshot() {
        let hub = hub_with("abc123", &FILES);
        let (tok, cfg, mdl) = hf_cache_lookup(hub.path(), MODEL).expect("files are cached");
        let snap = hub
            .path()
            .join("models--sentence-transformers--all-MiniLM-L6-v2/snapshots/abc123");
        assert_eq!(tok, snap.join("tokenizer.json"));
        assert_eq!(cfg, snap.join("config.json"));
        assert_eq!(mdl, snap.join("model.safetensors"));
    }

    #[test]
    fn hf_cache_lookup_tolerates_a_trailing_newline_in_the_ref() {
        let hub = hub_with("abc123\n", &FILES);
        assert!(hf_cache_lookup(hub.path(), MODEL).is_some());
    }

    #[test]
    fn hf_cache_lookup_needs_all_three_files() {
        let hub = hub_with("abc123", &["tokenizer.json", "config.json"]);
        assert!(hf_cache_lookup(hub.path(), MODEL).is_none());
    }

    #[test]
    fn hf_cache_lookup_is_none_without_cache() {
        let hub = tempfile::TempDir::new().unwrap();
        assert!(hf_cache_lookup(hub.path(), MODEL).is_none());
    }

    #[test]
    fn hf_cache_lookup_refuses_paths_that_leave_the_cache() {
        let hub = hub_with("../../etc", &FILES);
        assert!(hf_cache_lookup(hub.path(), MODEL).is_none());
        let hub = hub_with("abc123", &FILES);
        assert!(hf_cache_lookup(hub.path(), "../x").is_none());
        assert!(hf_cache_lookup(hub.path(), "").is_none());
    }
}
