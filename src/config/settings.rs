use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Ollama model used by AI summaries and `rewrite` when no model is configured.
pub const DEFAULT_LOCAL_MODEL: &str = "llama3.2:latest";

/// all-MiniLM-L6-v2 as a Candle (HuggingFace) model id: the default embedding model.
pub const DEFAULT_CANDLE_EMBED_MODEL: &str = "sentence-transformers/all-MiniLM-L6-v2";

/// Ollama base URL used when no URL is configured and `OLLAMA_HOST` is unset.
pub const DEFAULT_OLLAMA_URL: &str = "http://localhost:11434";

/// Default Ollama port, applied when `OLLAMA_HOST` names a host without one.
const DEFAULT_OLLAMA_PORT: u16 = 11434;

/// Normalizes an `OLLAMA_HOST` value the way Ollama reads it: `host`,
/// `host:port`, `:port`, an IPv6 address or an http(s) URL, optionally quoted.
/// The default port is 80 or 443 when the value names the scheme, else 11434; an
/// invalid port counts as missing. Wildcard bind addresses (`0.0.0.0`, `::`)
/// make a server listen everywhere, so a client reaches it on 127.0.0.1.
/// Returns `None` for an empty or unusable value.
pub fn normalize_ollama_host(raw: &str) -> Option<String> {
    let raw = raw.trim().trim_matches(['"', '\'']).trim();
    if raw.is_empty() {
        return None;
    }
    let (scheme, rest, default_port) = match raw.split_once("://") {
        Some((s, rest)) if s.eq_ignore_ascii_case("http") => ("http", rest, 80),
        Some((s, rest)) if s.eq_ignore_ascii_case("https") => ("https", rest, 443),
        Some(_) => return None,
        None => ("http", raw, DEFAULT_OLLAMA_PORT),
    };
    // Endpoint paths are appended to the base URL: drop any query or fragment.
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (userinfo, host_port) = authority.split_at(authority.rfind('@').map_or(0, |i| i + 1));

    // The port is read from the text: `Url::port()` also returns `None` for an
    // explicit port that is the default of the scheme.
    let (host, port) = if let Some(bracketed) = host_port.strip_prefix('[') {
        let (host, tail) = bracketed.split_once(']')?;
        (host, tail.strip_prefix(':'))
    } else if host_port.matches(':').count() > 1 {
        (host_port, None) // bare IPv6 address
    } else {
        match host_port.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        }
    };
    let port = port
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(default_port);
    let host = match host.parse::<std::net::Ipv6Addr>() {
        Ok(ip) if ip.is_unspecified() => "127.0.0.1".to_string(),
        Ok(ip) => format!("[{ip}]"),
        Err(_) if host.is_empty() || host == "0.0.0.0" => "127.0.0.1".to_string(),
        Err(_) => host.to_string(),
    };
    let url = format!("{scheme}://{userinfo}{host}:{port}{path}")
        .parse::<reqwest::Url>()
        .ok()?;
    Some(url.as_str().trim_end_matches('/').to_string())
}

/// Resolves the effective Ollama URL: the configured value, else `OLLAMA_HOST`,
/// else [`DEFAULT_OLLAMA_URL`]. The second item names that source, for display.
/// An empty configured value counts as not configured.
pub fn resolve_ollama_url(configured: Option<&str>) -> (String, &'static str) {
    resolve_ollama_url_with(configured, std::env::var("OLLAMA_HOST").ok().as_deref())
}

/// [`resolve_ollama_url`] with the value of `OLLAMA_HOST` passed in.
pub fn resolve_ollama_url_with(
    configured: Option<&str>,
    ollama_host: Option<&str>,
) -> (String, &'static str) {
    if let Some(url) = configured.map(str::trim).filter(|u| !u.is_empty()) {
        return (url.to_string(), "configured");
    }
    let default = DEFAULT_OLLAMA_URL.to_string();
    match ollama_host.map(str::trim).filter(|h| !h.is_empty()) {
        Some(host) => match normalize_ollama_host(host) {
            Some(url) => (url, "OLLAMA_HOST"),
            None => (default, "default, invalid OLLAMA_HOST ignored"),
        },
        None => (default, "default"),
    }
}

/// Whether `url` points to the local machine: the only target allowed for AI
/// summary and rewrite (FR-019).
pub fn is_localhost_url(url: &reqwest::Url) -> bool {
    // `host_str` keeps the brackets of an IPv6 address.
    matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
    )
}

/// Hides the `user:password@` part of a URL before it is displayed.
pub fn redact_url_credentials(url: &str) -> String {
    let start = url.find("://").map_or(0, |i| i + 3);
    let end = url[start..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |i| start + i);
    match url[start..end].rfind('@') {
        Some(at) => format!("{}***{}", &url[..start], &url[start + at..]),
        None => url.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum EmbedProvider {
    /// Built-in embedding via candle (zero-config, downloads model on first use).
    Candle {
        #[serde(default = "default_candle_model")]
        model: String,
    },
    /// Disabled — embed_text returns None, search falls back to BM25 only.
    None,
    /// Ollama HTTP embedding API (e.g. qwen3-embedding:latest). An Ollama provider without a
    /// model is not valid: it falls back to Candle's all-MiniLM-L6-v2. An empty `url` means
    /// "not configured": it is resolved at use time (see [`resolve_ollama_url`]), so the
    /// environment is never written into the saved config.
    Ollama {
        #[serde(skip_serializing_if = "String::is_empty")]
        url: String,
        model: String,
    },
    /// Catch-all for legacy configs (ollama, lm_studio) — migrated to Candle at load time.
    Legacy,
}

impl<'de> serde::Deserialize<'de> for EmbedProvider {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Deserialize as a raw JSON value to handle both formats:
        //   new:  {"type": "candle", "model": "..."}
        //   old:  {"ollama": {"url": "...", "model": "..."}}  ← externally-tagged (pre-0.19)
        let value = serde_json::Value::deserialize(deserializer)?;
        match value.get("type").and_then(|v| v.as_str()) {
            Some("candle") => {
                let model = value
                    .get("model")
                    .and_then(|v| v.as_str())
                    .unwrap_or(DEFAULT_CANDLE_EMBED_MODEL)
                    .to_string();
                Ok(EmbedProvider::Candle { model })
            }
            Some("none") => Ok(EmbedProvider::None),
            Some("ollama") => {
                let url = value
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                match value
                    .get("model")
                    .and_then(|v| v.as_str())
                    .filter(|m| !m.trim().is_empty())
                {
                    Some(model) => Ok(EmbedProvider::Ollama {
                        url,
                        model: model.to_string(),
                    }),
                    None => Ok(EmbedProvider::default()),
                }
            }
            // Unknown type tag or missing type field (old externally-tagged format) → Legacy
            _ => Ok(EmbedProvider::Legacy),
        }
    }
}

impl Default for EmbedProvider {
    fn default() -> Self {
        EmbedProvider::Candle {
            model: default_candle_model(),
        }
    }
}

fn default_candle_model() -> String {
    DEFAULT_CANDLE_EMBED_MODEL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub exclusions: Vec<String>,
    #[serde(default = "default_threshold_lines")]
    pub summary_threshold_lines: u32,
    #[serde(default = "default_threshold_bytes")]
    pub summary_threshold_bytes: u32,
    #[serde(default = "default_true")]
    pub masking_enabled: bool,
    #[serde(default)]
    pub exact_token_counting: bool,
    #[serde(default)]
    pub debug: bool,
    #[serde(default = "EmbedProvider::default")]
    pub embed_provider: EmbedProvider,
    #[serde(default)]
    pub ai_summary_enabled: bool,
    #[serde(default)]
    pub ai_summary_model: Option<String>,
    /// Ollama base URL for AI summary (defaults to `OLLAMA_HOST`, then "http://localhost:11434")
    #[serde(default)]
    pub ai_summary_url: Option<String>,
    /// Minimum token count to trigger AI summarization (default: 2500)
    #[serde(default = "default_ai_summary_min_tokens")]
    pub ai_summary_min_tokens: u32,
    /// Timeout in milliseconds for Ollama API calls (default: 3000)
    #[serde(default = "default_ai_summary_timeout_ms")]
    pub ai_summary_timeout_ms: u64,
    /// Start watch automatically on each Claude Code session (default: false)
    #[serde(default)]
    pub auto_watch: bool,
    /// Depth for caller/callee trace in PostToolUse enrichment (default: 1)
    #[serde(default = "default_post_hook_depth")]
    pub post_hook_depth: u32,
    /// Apply word abbreviations to narrative text/logs/messages (default: false)
    #[serde(default)]
    pub abbreviations_enabled: bool,
    /// Extra word→abbreviation pairs that override/extend the built-in dictionary
    #[serde(skip_serializing, skip_deserializing, default)]
    pub abbreviations_custom: HashMap<String, String>,
    /// Write command input/output to ~/.config/ecotokens/debug.log (default: false)
    #[serde(default)]
    pub debuglog: bool,

    // ── Local text rewrite (010-local-text-rewrite) ─────────────────────────
    /// Model used for rewrite transformations. Falls back to `ai_summary_model`,
    /// then a built-in default, at call time.
    #[serde(default)]
    pub rewrite_model: Option<String>,
    /// Ollama base URL for rewrite (defaults to `OLLAMA_HOST`, then "http://localhost:11434"). Must
    /// resolve to the local machine (FR-019).
    #[serde(default)]
    pub rewrite_url: Option<String>,
    /// Whole-operation timeout in milliseconds, including every chunk of a
    /// long document (FR-018).
    #[serde(default = "default_rewrite_timeout_ms")]
    pub rewrite_timeout_ms: u64,
    /// Assumed context window of the local model, in tokens. Chunking reserves
    /// 25% for prompt overhead and response headroom.
    #[serde(default = "default_rewrite_context_tokens")]
    pub rewrite_context_tokens: u32,
    /// A response shorter than this fraction of the input is treated as
    /// truncation and triggers fallback (FR-011). Must be in (0.0, 1.0).
    #[serde(default = "default_rewrite_truncation_ratio")]
    pub rewrite_truncation_ratio: f32,
    /// Save a diff of original vs transformed text. Off by default (FR-021).
    #[serde(default)]
    pub rewrite_save_diff: bool,
    /// Directory receiving diffs. Defaults to the OS temp directory (FR-022).
    #[serde(default)]
    pub rewrite_diff_dir: Option<PathBuf>,
    /// Maximum diffs retained; oldest pruned first. `0` disables pruning
    /// (FR-027).
    #[serde(default = "default_rewrite_diff_retention")]
    pub rewrite_diff_retention: u32,
    /// Enable automatic prose transformation in the interception pipeline.
    /// Off by default — the interception path is otherwise untouched
    /// (FR-033, FR-034).
    #[serde(default)]
    pub rewrite_auto_enabled: bool,
    /// Content below this token count passes through the automatic stage with
    /// no model call (FR-036).
    #[serde(default = "default_rewrite_auto_min_tokens")]
    pub rewrite_auto_min_tokens: u32,
    /// Interactive budget for the automatic stage, stricter than
    /// `rewrite_timeout_ms` (FR-037).
    #[serde(default = "default_rewrite_auto_timeout_ms")]
    pub rewrite_auto_timeout_ms: u64,
    /// Mode used by the automatic stage. Required when `rewrite_auto_enabled`
    /// is true (FR-033).
    #[serde(default)]
    pub rewrite_auto_mode: Option<String>,
    /// Target used by the automatic stage, when `rewrite_auto_mode` requires
    /// one (FR-033).
    #[serde(default)]
    pub rewrite_auto_target: Option<String>,

    // ── TypeSafe Jev judgments (optional, heuristics remain the fallback) ──
    /// Use Jev for content gating, rewrite verification, and (with
    /// `jev_line_select_enabled`) generic-filter line selection. Requires the
    /// `TYPESAFE_API_KEY` environment variable. Sends masked excerpts to the
    /// TypeSafe API. Off by default.
    #[serde(default)]
    pub jev_enabled: bool,
    /// Jev endpoint (defaults to `https://api.typesafe.ai/v1/systemone`). Must
    /// use https.
    #[serde(default)]
    pub jev_url: Option<String>,
    /// Per-request timeout for Jev calls, in milliseconds.
    #[serde(default = "default_jev_timeout_ms")]
    pub jev_timeout_ms: u64,
    /// Upper bound on the characters of text sent in one Jev request.
    #[serde(default = "default_jev_max_input_chars")]
    pub jev_max_input_chars: usize,
    /// Let Jev pick the error-bearing lines kept by the generic head+tail
    /// filter. Separate opt-in: it runs on the interception hot path.
    #[serde(default)]
    pub jev_line_select_enabled: bool,
    /// Minimum probability of `prose` before the auto-rewrite stage runs.
    #[serde(default = "default_jev_prose_min_prob")]
    pub jev_prose_min_prob: f64,
    /// Minimum probability of `source_code` before a rewrite is refused.
    #[serde(default = "default_jev_code_min_prob")]
    pub jev_code_min_prob: f64,
    /// Minimum confidence before a same-language translation is skipped.
    #[serde(default = "default_jev_language_min_confidence")]
    pub jev_language_min_confidence: f64,
    /// A rewrite whose faithfulness (or target-language) probability is below
    /// this falls back to the original text.
    #[serde(default = "default_jev_verify_fail_below")]
    pub jev_verify_fail_below: f64,
    /// Minimum probability before a first/last response line is stripped as
    /// model commentary.
    #[serde(default = "default_jev_commentary_min_prob")]
    pub jev_commentary_min_prob: f64,
    /// Minimum per-line probability for a line to be kept by Jev line
    /// selection.
    #[serde(default = "default_jev_line_keep_min_prob")]
    pub jev_line_keep_min_prob: f64,
    /// Model input price in USD per million tokens, entered by the user with
    /// `ecotokens gain price`. Drives the "cost avoided" figure of `gain`,
    /// and is the helper price of every router tier without one of its own.
    #[serde(default)]
    pub price_input_usd_per_mtok: Option<f64>,
    /// Model output price in USD per million tokens (see above).
    #[serde(default)]
    pub price_output_usd_per_mtok: Option<f64>,
    /// Jev input price in USD per million tokens, for cost estimates in
    /// `ecotokens router status`. TypeSafe publishes no price, so unset by
    /// default (tokens only).
    #[serde(default)]
    pub jev_usd_per_mtok_input: Option<f64>,
    /// Jev output price in USD per million tokens (see above).
    #[serde(default)]
    pub jev_usd_per_mtok_output: Option<f64>,
    /// Helper prices per router tier, entered by the user with
    /// `ecotokens router price --tier <tier>`. Unset by default: a part left
    /// unset falls back to `price_input_usd_per_mtok` / `price_output_usd_per_mtok`.
    #[serde(default)]
    pub router_tier_prices: RouterTierPrices,

    // ── Model router (UserPromptSubmit hook, sized by Jev) ──
    /// Size every Claude Code message with Jev and hand small jobs to a
    /// cheaper helper agent. Independent of `jev_enabled`. Toggled by
    /// `ecotokens router on|off`. Off by default.
    #[serde(default)]
    pub router_enabled: bool,
    /// Jev timeout for the router, in milliseconds. The hook runs before the
    /// message is sent, so this is kept short.
    #[serde(default = "default_router_timeout_ms")]
    pub router_timeout_ms: u64,
    /// Below this size confidence the main session handles the message.
    #[serde(default = "default_router_min_confidence")]
    pub router_min_confidence: f64,
    /// At or above this probability that the message only makes sense inside
    /// the conversation, the main session handles it.
    #[serde(default = "default_router_followup_min_prob")]
    pub router_followup_min_prob: f64,
    /// Private locations: folders or glob patterns whose messages are never
    /// sent to Jev. Machine-local, never stored in a project.
    #[serde(default)]
    pub router_private: Vec<String>,
    /// Strict mode allow list: with `router_strict` on, only these locations
    /// are routed.
    #[serde(default)]
    pub router_allowed: Vec<String>,
    /// Strict mode: route only the locations on `router_allowed`.
    #[serde(default)]
    pub router_strict: bool,
    /// Attempts a helper makes without a new testable hypothesis before it
    /// stops and writes a dossier. Written into the agent files.
    #[serde(default = "default_router_max_attempts")]
    pub router_max_attempts: u32,
    /// Reliability threshold of the task-card answers (nature, risk).
    /// Falls back to `router_min_confidence` when unset.
    #[serde(default)]
    pub router_card_min_confidence: Option<f64>,
    /// Probability from which a job counts as ambiguous.
    #[serde(default = "default_router_ambiguity_min_prob")]
    pub router_ambiguity_min_prob: f64,
    /// Probability from which a result counts as verifiable.
    #[serde(default = "default_router_verifiable_min_prob")]
    pub router_verifiable_min_prob: f64,

    // ── Session handoff (`/handoff` skill + SessionStart hook) ──
    /// Feature switch, toggled by `ecotokens handoff on|off`. Off by default.
    #[serde(default)]
    pub handoff_enabled: bool,
    /// Size limit of a handoff, in characters. Capped at 9000 when read (see
    /// [`Settings::effective_handoff_max_chars`]).
    #[serde(default = "default_handoff_max_chars")]
    pub handoff_max_chars: usize,
    /// Age in hours after which an injected handoff is flagged as stale.
    #[serde(default = "default_handoff_stale_hours")]
    pub handoff_stale_hours: u64,
    /// Handoff files older than this many days are deleted.
    #[serde(default = "default_handoff_retention_days")]
    pub handoff_retention_days: u64,
    /// Consumed handoffs are deleted once they were consumed this many hours
    /// ago (they stay loadable with `/handoff-load` until then).
    #[serde(default = "default_handoff_consumed_retention_hours")]
    pub handoff_consumed_retention_hours: u64,
    /// Also inject on `startup`, `resume` and `fork` (always on for `clear`
    /// and `compact`).
    #[serde(default)]
    pub handoff_inject_startup: bool,

    // ── Raw output recovery (`ecotokens show <id>`) ──
    /// Save the full (secret-masked) output whenever filtering shrinks it
    /// noticeably, and print `ecotokens show <id>` after the filtered text.
    #[serde(default = "default_true")]
    pub raw_recovery_enabled: bool,
    /// Saved outputs older than this many days are deleted. `0` disables
    /// age-based pruning.
    #[serde(default = "default_raw_recovery_retention_days")]
    pub raw_recovery_retention_days: u32,
    /// Maximum saved outputs kept; oldest pruned first. `0` disables
    /// count-based pruning.
    #[serde(default = "default_raw_recovery_max_entries")]
    pub raw_recovery_max_entries: u32,

    // ── Long-running commands (`ecotokens filter`) ──
    /// While a wrapped command runs, write a one-line status to stderr every
    /// this many seconds (elapsed time, lines so far, error lines, last
    /// line). `0` disables it. stderr is forwarded live either way.
    #[serde(default = "default_stream_heartbeat_secs")]
    pub stream_heartbeat_secs: u64,
}

/// Price of the model of one router tier, in USD per million tokens. Either
/// part may be unset; it then falls back to the global price of the same kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TierPrice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_usd_per_mtok: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_usd_per_mtok: Option<f64>,
}

/// Helper prices of the four router tiers. No price is built in: every tier
/// is unset until the user enters one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RouterTierPrices {
    #[serde(default)]
    pub tiny: TierPrice,
    #[serde(default)]
    pub everyday: TierPrice,
    #[serde(default)]
    pub large: TierPrice,
    #[serde(default)]
    pub hardest: TierPrice,
}

impl RouterTierPrices {
    /// The tier names, smallest first (the router's `Size` names).
    pub const TIERS: [&'static str; 4] = ["tiny", "everyday", "large", "hardest"];

    pub fn get(&self, tier: &str) -> Option<&TierPrice> {
        match tier {
            "tiny" => Some(&self.tiny),
            "everyday" => Some(&self.everyday),
            "large" => Some(&self.large),
            "hardest" => Some(&self.hardest),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, tier: &str) -> Option<&mut TierPrice> {
        match tier {
            "tiny" => Some(&mut self.tiny),
            "everyday" => Some(&mut self.everyday),
            "large" => Some(&mut self.large),
            "hardest" => Some(&mut self.hardest),
            _ => None,
        }
    }
}

/// Where a part of an effective price comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceSource {
    /// The tier's own price.
    Tier,
    /// The global `price_*_usd_per_mtok`, because the tier part is unset.
    Global,
    /// Neither is set.
    Unset,
}

impl PriceSource {
    pub fn as_str(self) -> &'static str {
        match self {
            PriceSource::Tier => "tier",
            PriceSource::Global => "global",
            PriceSource::Unset => "unset",
        }
    }
}

/// The helper price actually applied to a tier, part by part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectivePrice {
    pub input: Option<f64>,
    pub output: Option<f64>,
    pub input_source: PriceSource,
    pub output_source: PriceSource,
}

impl EffectivePrice {
    /// Whether any part is set, i.e. whether a cost can be computed at all.
    pub fn is_priced(&self) -> bool {
        self.input.is_some() || self.output.is_some()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct LegacySettingsFile {
    #[serde(flatten)]
    settings: Settings,
    #[serde(default)]
    abbreviations_custom: HashMap<String, String>,
}

fn default_threshold_lines() -> u32 {
    500
}
fn default_threshold_bytes() -> u32 {
    51200
}
fn default_true() -> bool {
    true
}
fn default_ai_summary_min_tokens() -> u32 {
    2500
}
fn default_ai_summary_timeout_ms() -> u64 {
    3000
}
fn default_post_hook_depth() -> u32 {
    1
}
fn default_rewrite_timeout_ms() -> u64 {
    30000
}
fn default_rewrite_context_tokens() -> u32 {
    8192
}
fn default_rewrite_truncation_ratio() -> f32 {
    0.5
}
fn default_rewrite_diff_retention() -> u32 {
    50
}
fn default_rewrite_auto_min_tokens() -> u32 {
    500
}
fn default_rewrite_auto_timeout_ms() -> u64 {
    2000
}
fn default_jev_timeout_ms() -> u64 {
    1000
}
fn default_jev_max_input_chars() -> usize {
    32000
}
fn default_jev_prose_min_prob() -> f64 {
    0.9
}
fn default_jev_code_min_prob() -> f64 {
    0.8
}
fn default_jev_language_min_confidence() -> f64 {
    0.8
}
fn default_jev_verify_fail_below() -> f64 {
    0.3
}
fn default_jev_commentary_min_prob() -> f64 {
    0.8
}
fn default_jev_line_keep_min_prob() -> f64 {
    0.05
}
fn default_router_timeout_ms() -> u64 {
    800
}
fn default_router_min_confidence() -> f64 {
    0.6
}
fn default_router_followup_min_prob() -> f64 {
    0.5
}
fn default_router_max_attempts() -> u32 {
    2
}
fn default_router_ambiguity_min_prob() -> f64 {
    0.5
}
fn default_router_verifiable_min_prob() -> f64 {
    0.5
}

fn default_handoff_max_chars() -> usize {
    4000
}
fn default_handoff_stale_hours() -> u64 {
    24
}
fn default_handoff_retention_days() -> u64 {
    30
}
fn default_handoff_consumed_retention_hours() -> u64 {
    48
}

fn default_raw_recovery_retention_days() -> u32 {
    7
}
fn default_raw_recovery_max_entries() -> u32 {
    200
}
fn default_stream_heartbeat_secs() -> u64 {
    20
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            exclusions: vec![],
            summary_threshold_lines: 500,
            summary_threshold_bytes: 51200,
            masking_enabled: true,
            exact_token_counting: false,
            debug: false,
            embed_provider: EmbedProvider::default(),
            ai_summary_enabled: false,
            ai_summary_model: None,
            ai_summary_url: None,
            ai_summary_min_tokens: 2500,
            ai_summary_timeout_ms: 3000,
            auto_watch: false,
            post_hook_depth: 1,
            abbreviations_enabled: false,
            abbreviations_custom: HashMap::new(),
            debuglog: false,
            rewrite_model: None,
            rewrite_url: None,
            rewrite_timeout_ms: default_rewrite_timeout_ms(),
            rewrite_context_tokens: default_rewrite_context_tokens(),
            rewrite_truncation_ratio: default_rewrite_truncation_ratio(),
            rewrite_save_diff: false,
            rewrite_diff_dir: None,
            rewrite_diff_retention: default_rewrite_diff_retention(),
            rewrite_auto_enabled: false,
            rewrite_auto_min_tokens: default_rewrite_auto_min_tokens(),
            rewrite_auto_timeout_ms: default_rewrite_auto_timeout_ms(),
            rewrite_auto_mode: None,
            rewrite_auto_target: None,
            jev_enabled: false,
            jev_url: None,
            jev_timeout_ms: default_jev_timeout_ms(),
            jev_max_input_chars: default_jev_max_input_chars(),
            jev_line_select_enabled: false,
            jev_prose_min_prob: default_jev_prose_min_prob(),
            jev_code_min_prob: default_jev_code_min_prob(),
            jev_language_min_confidence: default_jev_language_min_confidence(),
            jev_verify_fail_below: default_jev_verify_fail_below(),
            jev_commentary_min_prob: default_jev_commentary_min_prob(),
            jev_line_keep_min_prob: default_jev_line_keep_min_prob(),
            price_input_usd_per_mtok: None,
            price_output_usd_per_mtok: None,
            jev_usd_per_mtok_input: None,
            jev_usd_per_mtok_output: None,
            router_tier_prices: RouterTierPrices::default(),
            router_enabled: false,
            router_timeout_ms: default_router_timeout_ms(),
            router_min_confidence: default_router_min_confidence(),
            router_followup_min_prob: default_router_followup_min_prob(),
            router_private: Vec::new(),
            router_allowed: Vec::new(),
            router_strict: false,
            router_max_attempts: default_router_max_attempts(),
            router_card_min_confidence: None,
            router_ambiguity_min_prob: default_router_ambiguity_min_prob(),
            router_verifiable_min_prob: default_router_verifiable_min_prob(),
            handoff_enabled: false,
            handoff_max_chars: default_handoff_max_chars(),
            handoff_stale_hours: default_handoff_stale_hours(),
            handoff_retention_days: default_handoff_retention_days(),
            handoff_consumed_retention_hours: default_handoff_consumed_retention_hours(),
            handoff_inject_startup: false,
            raw_recovery_enabled: true,
            raw_recovery_retention_days: default_raw_recovery_retention_days(),
            raw_recovery_max_entries: default_raw_recovery_max_entries(),
            stream_heartbeat_secs: default_stream_heartbeat_secs(),
        }
    }
}

impl Settings {
    /// The helper price of a router tier: each part is the tier's own price
    /// when set, else the global `price_*_usd_per_mtok` of the same kind.
    /// `None` as `tier` (a helper of no known tier) uses the global price.
    pub fn effective_tier_price(&self, tier: Option<&str>) -> EffectivePrice {
        let own = tier
            .and_then(|t| self.router_tier_prices.get(t))
            .copied()
            .unwrap_or_default();
        let pick = |own: Option<f64>, global: Option<f64>| match (own, global) {
            (Some(v), _) => (Some(v), PriceSource::Tier),
            (None, Some(v)) => (Some(v), PriceSource::Global),
            (None, None) => (None, PriceSource::Unset),
        };
        let (input, input_source) = pick(own.input_usd_per_mtok, self.price_input_usd_per_mtok);
        let (output, output_source) = pick(own.output_usd_per_mtok, self.price_output_usd_per_mtok);
        EffectivePrice {
            input,
            output,
            input_source,
            output_source,
        }
    }

    /// The handoff size limit actually applied: Claude Code truncates injected
    /// hook output above 10,000 characters, so the setting never goes above 9,000.
    pub fn effective_handoff_max_chars(&self) -> usize {
        self.handoff_max_chars
            .min(crate::handoff::MAX_CHARS_CEILING)
    }

    /// Reliability threshold of the task-card answers.
    pub fn card_min_confidence(&self) -> f64 {
        self.router_card_min_confidence
            .unwrap_or(self.router_min_confidence)
    }

    /// Whether the settings file can be trusted: missing counts as defaults,
    /// an unreadable or unparsable file does not. The router's privacy gate
    /// treats an untrusted file as "private".
    pub fn config_file_trusted(path: &Path) -> bool {
        match std::fs::read_to_string(path) {
            Ok(data) => serde_json::from_str::<serde_json::Value>(&data)
                .map(|v| v.is_object())
                .unwrap_or(false),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
    }

    /// Like [`Settings::save`], but keeps every key of the existing file
    /// that this version does not know about.
    pub fn save_preserving_unknown(&self) -> std::io::Result<()> {
        let config_path = Self::config_path().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "cannot resolve config dir")
        })?;
        self.save_preserving_unknown_to(&config_path)
    }

    pub fn save_preserving_unknown_to(&self, config_path: &Path) -> std::io::Result<()> {
        let mut merged = std::fs::read_to_string(config_path)
            .ok()
            .and_then(|d| serde_json::from_str::<serde_json::Value>(&d).ok())
            .and_then(|v| match v {
                serde_json::Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
        let ours = serde_json::to_value(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if let serde_json::Value::Object(ours) = ours {
            merged.extend(ours);
        }
        let json = serde_json::to_string_pretty(&serde_json::Value::Object(merged))
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        super::atomic_write(config_path, json)
    }

    pub fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("ecotokens").join("config.json"))
    }

    fn abbreviations_path_for(config_path: &Path) -> PathBuf {
        config_path
            .parent()
            .map(|parent| parent.join("abbreviations.json"))
            .unwrap_or_else(|| PathBuf::from("abbreviations.json"))
    }

    fn load_legacy_config(path: &Path) -> LegacySettingsFile {
        let Ok(data) = std::fs::read_to_string(path) else {
            return LegacySettingsFile::default();
        };
        match serde_json::from_str(&data) {
            Ok(parsed) => parsed,
            Err(e) => {
                eprintln!(
                    "ecotokens: warning: failed to parse {} ({e}); using default settings",
                    path.display()
                );
                LegacySettingsFile::default()
            }
        }
    }

    fn load_abbreviations(path: &Path) -> Option<HashMap<String, String>> {
        let data = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&data).ok()
    }

    fn load_from_paths(config_path: &Path, abbreviations_path: &Path) -> Self {
        let legacy = Self::load_legacy_config(config_path);
        let mut settings = legacy.settings;
        settings.abbreviations_custom =
            Self::load_abbreviations(abbreviations_path).unwrap_or(legacy.abbreviations_custom);
        // Migrate only the legacy externally-tagged providers (ollama, lm_studio)
        // → Candle. An explicit `"type": "none"` is a deliberate user choice to
        // disable embeddings and must be preserved.
        if matches!(settings.embed_provider, EmbedProvider::Legacy) {
            settings.embed_provider = EmbedProvider::default();
        }
        if let Err(e) = settings.validate() {
            eprintln!("ecotokens: warning: invalid configuration: {e}");
        }
        settings
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Settings::default();
        };
        let abbreviations_path = Self::abbreviations_path_for(&path);
        Self::load_from_paths(&path, &abbreviations_path)
    }

    fn save_abbreviations(
        abbreviations_path: &Path,
        abbreviations_custom: &HashMap<String, String>,
    ) -> std::io::Result<()> {
        if abbreviations_custom.is_empty() {
            return match std::fs::remove_file(abbreviations_path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            };
        }

        if let Some(parent) = abbreviations_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(abbreviations_custom)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        super::atomic_write(abbreviations_path, json)
    }

    fn save_to_paths(&self, config_path: &Path, abbreviations_path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        super::atomic_write(config_path, json)?;
        Self::save_abbreviations(abbreviations_path, &self.abbreviations_custom)
    }

    pub fn save(&self) -> std::io::Result<()> {
        let config_path = Self::config_path().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "cannot resolve config dir")
        })?;
        let abbreviations_path = Self::abbreviations_path_for(&config_path);
        self.save_to_paths(&config_path, &abbreviations_path)
    }

    #[allow(dead_code)]
    pub fn load_from_paths_pub(config_path: &Path, abbreviations_path: &Path) -> Self {
        Self::load_from_paths(config_path, abbreviations_path)
    }

    /// Modes accepting a `--to`/`_target` value, mirrored here as plain
    /// strings rather than depending on `crate::rewrite::Mode` — settings.rs
    /// must compile with `--no-default-features` (rewrite disabled).
    fn rewrite_mode_requires_target(mode: &str) -> bool {
        matches!(mode, "tone" | "reading-level" | "translate")
    }

    // Exposed for callers that want to validate settings explicitly
    // (tests, tooling, or future CLI checks); also run at load time (see
    // `load_from_paths`), where violations are reported rather than silently
    // ignored (FR-019, FR-033, FR-011 — contracts/config-settings.md).
    pub fn validate(&self) -> Result<(), String> {
        let mut errors = Vec::new();

        if !(10..=10000).contains(&self.summary_threshold_lines) {
            errors.push(format!(
                "summary_threshold_lines must be in [10, 10000], got {}",
                self.summary_threshold_lines
            ));
        }
        if !(1024..=1048576).contains(&self.summary_threshold_bytes) {
            errors.push(format!(
                "summary_threshold_bytes must be in [1024, 1048576], got {}",
                self.summary_threshold_bytes
            ));
        }

        // A blank URL counts as not configured (see `resolve_ollama_url`).
        if let Some(url) = self.rewrite_url.as_deref().map(str::trim) {
            let local = url
                .parse::<reqwest::Url>()
                .is_ok_and(|u| is_localhost_url(&u));
            if !url.is_empty() && !local {
                errors.push(format!(
                    "rewrite_url must resolve to localhost, 127.0.0.1, or ::1, got: {}",
                    redact_url_credentials(url)
                ));
            }
        }
        if !(self.rewrite_truncation_ratio > 0.0 && self.rewrite_truncation_ratio < 1.0) {
            errors.push(format!(
                "rewrite_truncation_ratio must be in (0.0, 1.0), got {}",
                self.rewrite_truncation_ratio
            ));
        }
        if self.rewrite_auto_enabled {
            match &self.rewrite_auto_mode {
                None => errors.push(
                    "rewrite_auto_enabled is true but rewrite_auto_mode is not set".to_string(),
                ),
                Some(mode) => {
                    if Self::rewrite_mode_requires_target(mode)
                        && self.rewrite_auto_target.is_none()
                    {
                        errors.push(format!(
                            "rewrite_auto_mode '{mode}' requires rewrite_auto_target, which is not set"
                        ));
                    }
                }
            }
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}
