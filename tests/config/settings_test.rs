use ecotokens::config::settings::EmbedProvider;
use ecotokens::config::Settings;

#[test]
fn default_values_when_no_config_file() {
    let s = Settings::default();
    assert_eq!(s.summary_threshold_lines, 500);
    assert_eq!(s.summary_threshold_bytes, 51200);
    assert!(s.masking_enabled);
    assert!(!s.exact_token_counting);
    assert!(!s.debug);
    assert_eq!(s.price_input_usd_per_mtok, None);
    assert_eq!(s.price_output_usd_per_mtok, None);
    assert!(s.exclusions.is_empty());
}

#[test]
fn valid_config_round_trips() {
    let s = Settings {
        exclusions: vec!["grep".to_string()],
        debug: true,
        summary_threshold_lines: 200,
        ..Default::default()
    };

    let json = serde_json::to_string(&s).unwrap();
    let s2: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(s2.exclusions, vec!["grep"]);
    assert!(s2.debug);
    assert_eq!(s2.summary_threshold_lines, 200);
}

#[test]
fn rejects_threshold_lines_below_10() {
    let s = Settings {
        summary_threshold_lines: 5,
        ..Default::default()
    };
    assert!(s.validate().is_err());
}

#[test]
fn rejects_threshold_lines_above_10000() {
    let s = Settings {
        summary_threshold_lines: 20000,
        ..Default::default()
    };
    assert!(s.validate().is_err());
}

#[test]
fn rejects_threshold_bytes_below_1024() {
    let s = Settings {
        summary_threshold_bytes: 512,
        ..Default::default()
    };
    assert!(s.validate().is_err());
}

#[test]
fn valid_settings_pass_validation() {
    let s = Settings::default();
    assert!(s.validate().is_ok());
}

#[test]
fn deserialization_with_missing_fields_uses_defaults() {
    let json = r#"{"exclusions": ["ls"]}"#;
    let s: Settings = serde_json::from_str(json).unwrap();
    assert_eq!(s.exclusions, vec!["ls"]);
    assert_eq!(s.summary_threshold_lines, 500);
    assert!(s.masking_enabled);
}

// ── User-entered pricing ───────────────────────────────────────────────────────

#[test]
fn price_round_trips_through_json() {
    let s = Settings {
        price_input_usd_per_mtok: Some(3.0),
        price_output_usd_per_mtok: Some(15.0),
        ..Default::default()
    };
    let json = serde_json::to_string(&s).unwrap();
    let s2: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(s2.price_input_usd_per_mtok, Some(3.0));
    assert_eq!(s2.price_output_usd_per_mtok, Some(15.0));
}

#[test]
fn legacy_model_keys_and_pricing_json_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config.json");
    let abbrev_path = dir.path().join("abbreviations.json");
    std::fs::write(
        &config_path,
        r#"{"default_model": "claude-opus-5", "model_pricing": {"x": {"input_usd_per_1m": 1.0, "output_usd_per_1m": 2.0}}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("pricing.json"), "{}").unwrap();

    let s = Settings::load_from_paths_pub(&config_path, &abbrev_path);
    assert_eq!(s.price_input_usd_per_mtok, None);
    assert_eq!(s.price_output_usd_per_mtok, None);
}

#[test]
fn validate_price_rejects_negative_and_non_finite() {
    use ecotokens::config::validate_price;
    assert!(validate_price("--input", None).is_ok());
    assert!(validate_price("--input", Some(0.0)).is_ok());
    assert!(validate_price("--input", Some(3.5)).is_ok());
    assert!(validate_price("--input", Some(-1.0)).is_err());
    assert!(validate_price("--output", Some(f64::NAN)).is_err());
    assert!(validate_price("--output", Some(f64::INFINITY)).is_err());
}

// ── T072t — Tests embed_provider (CLI --embed-provider) ───────────────────────

#[test]
fn embed_provider_candle_by_default() {
    let s = Settings::default();
    assert_eq!(
        s.embed_provider,
        EmbedProvider::Candle {
            model: "sentence-transformers/all-MiniLM-L6-v2".to_string(),
        }
    );
}

#[test]
fn embed_provider_none_roundtrip() {
    let s = Settings {
        embed_provider: EmbedProvider::None,
        ..Default::default()
    };
    let json = serde_json::to_string(&s).unwrap();
    let s2: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(s2.embed_provider, EmbedProvider::None);
}

#[test]
fn embed_provider_ollama_deserializes_to_ollama() {
    let json = r#"{"embed_provider": {"type": "ollama", "url": "http://localhost:11434", "model": "nomic-embed-text"}}"#;
    let s: Settings = serde_json::from_str(json).unwrap();
    assert_eq!(
        s.embed_provider,
        EmbedProvider::Ollama {
            url: "http://localhost:11434".to_string(),
            model: "nomic-embed-text".to_string(),
        }
    );
}

#[test]
fn embed_provider_ollama_roundtrip() {
    let s = Settings {
        embed_provider: EmbedProvider::Ollama {
            url: "http://localhost:11434".to_string(),
            model: "qwen3-embedding:latest".to_string(),
        },
        ..Default::default()
    };
    let json = serde_json::to_string(&s).unwrap();
    let s2: Settings = serde_json::from_str(&json).unwrap();
    assert_eq!(
        s2.embed_provider,
        EmbedProvider::Ollama {
            url: "http://localhost:11434".to_string(),
            model: "qwen3-embedding:latest".to_string(),
        }
    );
}

#[test]
fn embed_provider_legacy_lmstudio_deserializes_to_legacy() {
    let json = r#"{"embed_provider": {"type": "lm_studio", "url": "http://localhost:1234", "model": "nomic-embed-text-v1.5"}}"#;
    let s: Settings = serde_json::from_str(json).unwrap();
    assert_eq!(s.embed_provider, EmbedProvider::Legacy);
}

#[test]
fn embed_provider_missing_in_json_defaults_to_candle() {
    let json = r#"{"exclusions": []}"#;
    let s: Settings = serde_json::from_str(json).unwrap();
    assert_eq!(
        s.embed_provider,
        EmbedProvider::Candle {
            model: "sentence-transformers/all-MiniLM-L6-v2".to_string(),
        }
    );
}

// ── Session handoff settings ────────────────────────────────────────────────

#[test]
fn handoff_defaults() {
    let s = Settings::default();
    assert!(!s.handoff_enabled);
    assert_eq!(s.handoff_max_chars, 4000);
    assert_eq!(s.handoff_stale_hours, 24);
    assert_eq!(s.handoff_retention_days, 30);
    assert_eq!(s.handoff_consumed_retention_hours, 48);
    assert!(!s.handoff_inject_startup);
}

#[test]
fn old_config_without_handoff_keys_still_loads() {
    let s: Settings = serde_json::from_str(r#"{"debug": true}"#).unwrap();
    assert!(s.debug);
    assert!(!s.handoff_enabled);
    assert_eq!(s.handoff_max_chars, 4000);
    assert_eq!(s.handoff_stale_hours, 24);
    assert_eq!(s.handoff_retention_days, 30);
    assert_eq!(s.handoff_consumed_retention_hours, 48);
}

#[test]
fn handoff_max_chars_is_capped_below_the_claude_code_injection_limit() {
    let mut s = Settings::default();
    assert_eq!(s.effective_handoff_max_chars(), 4000);
    s.handoff_max_chars = 9000;
    assert_eq!(s.effective_handoff_max_chars(), 9000);
    s.handoff_max_chars = 50_000;
    assert_eq!(s.effective_handoff_max_chars(), 9000);
}

#[test]
fn handoff_settings_round_trip() {
    let s = Settings {
        handoff_enabled: true,
        handoff_max_chars: 2500,
        handoff_stale_hours: 6,
        handoff_retention_days: 10,
        handoff_consumed_retention_hours: 12,
        handoff_inject_startup: true,
        ..Default::default()
    };
    let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(back.handoff_enabled && back.handoff_inject_startup);
    assert_eq!(back.handoff_max_chars, 2500);
    assert_eq!(back.handoff_stale_hours, 6);
    assert_eq!(back.handoff_retention_days, 10);
    assert_eq!(back.handoff_consumed_retention_hours, 12);
}

#[test]
fn embed_provider_without_model_falls_back_to_candle_all_minilm() {
    let candle: Settings =
        serde_json::from_str(r#"{"embed_provider": {"type": "candle"}}"#).unwrap();
    assert_eq!(
        candle.embed_provider,
        EmbedProvider::Candle {
            model: "sentence-transformers/all-MiniLM-L6-v2".to_string()
        }
    );

    let ollama: Settings =
        serde_json::from_str(r#"{"embed_provider": {"type": "ollama"}}"#).unwrap();
    // An Ollama provider without a model falls back to Candle's all-MiniLM-L6-v2.
    assert_eq!(ollama.embed_provider, candle.embed_provider);

    let blank: Settings =
        serde_json::from_str(r#"{"embed_provider": {"type": "ollama", "model": " "}}"#).unwrap();
    assert_eq!(blank.embed_provider, candle.embed_provider);
}

#[test]
fn ollama_host_bare_host_gets_scheme_and_default_port() {
    use ecotokens::config::settings::normalize_ollama_host;
    assert_eq!(
        normalize_ollama_host("gpu-box").as_deref(),
        Some("http://gpu-box:11434")
    );
    assert_eq!(
        normalize_ollama_host("10.0.0.5:8080").as_deref(),
        Some("http://10.0.0.5:8080")
    );
    assert_eq!(
        normalize_ollama_host("http://localhost:11434/").as_deref(),
        Some("http://localhost:11434")
    );
    assert_eq!(normalize_ollama_host("  "), None);
}

#[test]
fn ollama_host_bare_ipv6_is_bracketed() {
    use ecotokens::config::settings::normalize_ollama_host;
    assert_eq!(
        normalize_ollama_host("::1").as_deref(),
        Some("http://[::1]:11434")
    );
    assert_eq!(
        normalize_ollama_host("[::1]:8080").as_deref(),
        Some("http://[::1]:8080")
    );
}

#[test]
fn ollama_host_default_port_follows_an_explicit_scheme() {
    use ecotokens::config::settings::normalize_ollama_host;
    for (raw, expected) in [
        // `Url` leaves out a port that is the default of the scheme.
        ("https://gpu.example", "https://gpu.example"),
        ("https://gpu.example:443", "https://gpu.example"),
        ("http://gpu.example", "http://gpu.example"),
        ("gpu-box:80", "http://gpu-box"),
        (
            "https://gpu.example:8443/ollama/",
            "https://gpu.example:8443/ollama",
        ),
        ("gpu-box/ollama", "http://gpu-box:11434/ollama"),
        ("http://localhost:11434?x=1", "http://localhost:11434"),
    ] {
        assert_eq!(
            normalize_ollama_host(raw).as_deref(),
            Some(expected),
            "{raw}"
        );
    }
}

#[test]
fn ollama_host_accepts_the_other_ollama_forms() {
    use ecotokens::config::settings::normalize_ollama_host;
    for (raw, expected) in [
        (":8080", "http://127.0.0.1:8080"),
        ("\"gpu-box:8080\"", "http://gpu-box:8080"),
        ("gpu-box:bad", "http://gpu-box:11434"),
        ("2001:db8::1/api", "http://[2001:db8::1]:11434/api"),
    ] {
        assert_eq!(
            normalize_ollama_host(raw).as_deref(),
            Some(expected),
            "{raw}"
        );
    }
    assert_eq!(normalize_ollama_host("ftp://localhost:21"), None);
}

#[test]
fn ollama_host_wildcard_address_means_loopback() {
    use ecotokens::config::settings::normalize_ollama_host;
    for (raw, expected) in [
        ("0.0.0.0", "http://127.0.0.1:11434"),
        ("0.0.0.0:8080", "http://127.0.0.1:8080"),
        ("http://0.0.0.0:11434", "http://127.0.0.1:11434"),
        ("::", "http://127.0.0.1:11434"),
        ("[::]:8080", "http://127.0.0.1:8080"),
    ] {
        assert_eq!(
            normalize_ollama_host(raw).as_deref(),
            Some(expected),
            "{raw}"
        );
    }
}

#[test]
fn ollama_url_order_is_configured_then_env_then_default() {
    use ecotokens::config::settings::{resolve_ollama_url_with, DEFAULT_OLLAMA_URL};
    let resolve = |configured, env| {
        let (url, source) = resolve_ollama_url_with(configured, env);
        (url, source.to_string())
    };
    let expect = |url: &str, source: &str| (url.to_string(), source.to_string());
    assert_eq!(
        resolve(Some("http://localhost:9"), Some("gpu-box")),
        expect("http://localhost:9", "configured")
    );
    for blank in [None, Some(""), Some("  ")] {
        assert_eq!(
            resolve(blank, Some("gpu-box")),
            expect("http://gpu-box:11434", "OLLAMA_HOST")
        );
        assert_eq!(resolve(blank, None), expect(DEFAULT_OLLAMA_URL, "default"));
    }
    assert_eq!(
        resolve(None, Some(" ")),
        expect(DEFAULT_OLLAMA_URL, "default")
    );
    assert_eq!(
        resolve(None, Some("ftp://x")),
        expect(DEFAULT_OLLAMA_URL, "default, invalid OLLAMA_HOST ignored")
    );
}

#[test]
fn ollama_provider_without_url_is_saved_without_url() {
    let json = r#"{"type":"ollama","model":"nomic-embed-text"}"#;
    let embed: EmbedProvider = serde_json::from_str(json).unwrap();
    assert!(matches!(&embed, EmbedProvider::Ollama { url, .. } if url.is_empty()));
    assert_eq!(serde_json::to_string(&embed).unwrap(), json);
}

#[test]
fn blank_rewrite_url_is_valid_but_a_remote_one_is_not() {
    let with_url = |url: &str| Settings {
        rewrite_url: Some(url.to_string()),
        ..Settings::default()
    };
    assert_eq!(with_url("").validate(), Ok(()));
    assert_eq!(with_url("http://[::1]:11434").validate(), Ok(()));
    let err = with_url("http://user:hunter2@gpu-box")
        .validate()
        .unwrap_err();
    assert!(err.contains("gpu-box") && !err.contains("hunter2"), "{err}");
}

#[test]
fn url_credentials_are_redacted() {
    use ecotokens::config::settings::redact_url_credentials;
    assert_eq!(
        redact_url_credentials("https://user:p@ss@gpu:8443/x@y"),
        "https://***@gpu:8443/x@y"
    );
    assert_eq!(
        redact_url_credentials("http://localhost:11434"),
        "http://localhost:11434"
    );
}
