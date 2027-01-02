use ecotokens::config::settings::Settings;
use ecotokens::filter::ai_summary;

#[test]
fn fallback_works_when_feature_disabled() {
    let settings = Settings::default();
    let output = "Line 1\nLine 2\nLine 3\n";
    let result = ai_summary::ai_summary_or_fallback(output, &settings);

    // Small output: passthrough without compression marker
    assert!(result.contains("Line 1"));
}

#[test]
fn fallback_handles_large_output() {
    let settings = Settings::default();
    let mut large_output = String::new();
    for i in 0..100 {
        large_output.push_str(&format!("Line {}\n", i));
    }

    let result = ai_summary::ai_summary_or_fallback(&large_output, &settings);

    // Should compress via fallback
    assert!(result.len() < large_output.len());
    assert!(result.contains("ecotokens"));
}

#[cfg(feature = "ai-summary")]
#[test]
fn respects_disabled_flag_in_settings() {
    let settings = Settings {
        ai_summary_enabled: false,
        ..Default::default()
    };

    let output = "a".repeat(10000); // Large enough to trigger AI
    let result = ai_summary::ai_summary_or_fallback(&output, &settings);

    // Should fallback because disabled in settings
    assert!(result.contains("[ecotokens]"));
    assert!(!result.contains("AI summary"));
}

#[cfg(feature = "ai-summary")]
#[test]
fn skips_summary_for_large_json_object() {
    let settings = Settings {
        ai_summary_enabled: true,
        ai_summary_min_tokens: 10,
        ..Default::default()
    };

    let mut json = String::from("{\"items\":[");
    for i in 0..500 {
        if i > 0 {
            json.push(',');
        }
        json.push_str(&format!("{{\"id\":{},\"name\":\"item-{}\"}}", i, i));
    }
    json.push_str("]}");

    let result = ai_summary::ai_summary_or_fallback(&json, &settings);

    assert!(
        !result.contains("AI summary ("),
        "JSON ne doit pas être résumé"
    );
    assert!(
        result.contains("\"id\":0"),
        "Doit conserver le début du JSON"
    );
}

#[cfg(feature = "ai-summary")]
#[test]
fn skips_summary_for_json_array() {
    let settings = Settings {
        ai_summary_enabled: true,
        ai_summary_min_tokens: 10,
        ..Default::default()
    };

    let json = format!(
        "[{}]",
        (0..500)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    let result = ai_summary::ai_summary_or_fallback(&json, &settings);

    assert!(!result.contains("AI summary ("));
}

#[cfg(feature = "ai-summary")]
#[test]
fn does_not_skip_invalid_json_lookalike() {
    let settings = Settings {
        ai_summary_enabled: true,
        ai_summary_min_tokens: 10,
        ..Default::default()
    };

    let fake = "{ not actually json at all, just looks like it ".repeat(200);
    let result = ai_summary::ai_summary_or_fallback(&fake, &settings);

    assert!(!result.is_empty());
}

#[cfg(feature = "ai-summary")]
#[test]
fn ollama_host_goes_through_the_localhost_guard() {
    use ecotokens::config::settings::{resolve_ollama_url_with, Settings};
    use ecotokens::filter::ai_summary::try_ai_summary;

    let error_for = |ollama_host: &str| {
        let settings = Settings {
            ai_summary_enabled: true,
            ai_summary_min_tokens: 0,
            ai_summary_timeout_ms: 500,
            ai_summary_url: Some(resolve_ollama_url_with(None, Some(ollama_host)).0),
            ..Settings::default()
        };
        try_ai_summary("some command output", &settings).expect_err("no server on this port")
    };
    // Port 1: nothing listens, so an accepted address fails on the request.
    for local in ["[::1]:1", "0.0.0.0:1", "localhost:1"] {
        let err = error_for(local);
        assert!(!err.contains("must point to localhost"), "{local}: {err}");
    }
    let err = error_for("gpu-box:1");
    assert!(err.contains("must point to localhost"), "{err}");
}
