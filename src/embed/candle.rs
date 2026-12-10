use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use std::path::{Path, PathBuf};
use tokenizers::Tokenizer;

fn best_device() -> Device {
    #[cfg(feature = "cuda")]
    if let Ok(d) = Device::new_cuda(0) {
        return d;
    }
    #[cfg(feature = "metal")]
    if let Ok(d) = Device::new_metal(0) {
        return d;
    }
    Device::Cpu
}

/// Local inference embedding provider using `all-MiniLM-L6-v2` (384 dim).
///
/// Model weights (~90 MB) are downloaded from HuggingFace on first use and
/// cached in `~/.cache/ecotokens/models/`. Subsequent calls are instant.
pub struct CandleProvider {
    model: BertModel,
    tokenizer: Tokenizer,
    device: Device,
}

impl CandleProvider {
    /// Initialise the provider for a given HuggingFace model ID.
    /// Downloads the model if not already cached.
    pub fn new(model_id: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let device = best_device();

        let (tokenizer_path, config_path, model_path) = acquire_model_files(model_id)?;

        let mut tokenizer = Tokenizer::from_file(tokenizer_path)
            .map_err(|e| format!("tokenizer load error: {e}"))?;

        use tokenizers::TruncationParams;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: 512,
                ..Default::default()
            }))
            .map_err(|e| format!("truncation setup error: {e}"))?;

        let config_str = std::fs::read_to_string(&config_path)?;
        let config: Config = serde_json::from_str(&config_str)?;

        // SAFETY: `model_path` was produced by `acquire_model_files` and points at
        // a safetensors file that exists on disk. mmap is unsafe because another
        // process could mutate the file underneath us; the model cache is
        // ecotokens-owned, so we accept that risk as the upstream candle API does.
        let vb =
            unsafe { VarBuilder::from_mmaped_safetensors(&[model_path], DType::F32, &device)? };
        let model = BertModel::load(vb, &config)?;

        Ok(CandleProvider {
            model,
            tokenizer,
            device,
        })
    }

    /// Embed a single text. Convenience wrapper around `embed_batch`.
    pub fn embed(&self, text: &str) -> Result<Vec<f32>, Box<dyn std::error::Error + Send + Sync>> {
        let mut batch = self.embed_batch(&[text])?;
        batch.pop().ok_or_else(|| "empty embed_batch result".into())
    }

    /// Embed a batch of texts. Returns one L2-normalised 384-dim vector per text.
    pub fn embed_batch(
        &self,
        texts: &[&str],
    ) -> Result<Vec<Vec<f32>>, Box<dyn std::error::Error + Send + Sync>> {
        let mut results = Vec::with_capacity(texts.len());

        for text in texts {
            let encoding = self
                .tokenizer
                .encode(*text, true)
                .map_err(|e| format!("encode error: {e}"))?;

            let ids: Vec<u32> = encoding.get_ids().to_vec();
            let mask: Vec<u32> = encoding.get_attention_mask().to_vec();
            let type_ids: Vec<u32> = encoding.get_type_ids().to_vec();

            let seq_len = ids.len();
            if seq_len == 0 {
                results.push(vec![0.0f32; 384]);
                continue;
            }

            let ids_t = Tensor::from_vec(ids, (1, seq_len), &self.device)?;
            let type_t = Tensor::from_vec(type_ids, (1, seq_len), &self.device)?;
            let mask_t = Tensor::from_vec(mask, (1, seq_len), &self.device)?;

            // Forward pass → [1, seq_len, hidden_dim]
            let output = self.model.forward(&ids_t, &type_t, Some(&mask_t))?;

            // Mean pooling weighted by attention mask
            let mask_f = mask_t.to_dtype(DType::F32)?.unsqueeze(2)?;
            let masked = output.broadcast_mul(&mask_f)?;
            let sum = masked.sum(1)?;
            let token_count = mask_t.to_dtype(DType::F32)?.sum_keepdim(1)?;
            let mean = sum.broadcast_div(&token_count)?;

            // L2 normalisation. Clamp the norm away from zero: an all-zero input
            // would otherwise divide by 0 and produce NaNs that silently poison
            // the HNSW index.
            let norm = mean.sqr()?.sum_keepdim(1)?.sqrt()?;
            let norm = norm.clamp(1e-12f32, f32::MAX)?;
            let normalised = mean.broadcast_div(&norm)?;

            let vec: Vec<f32> = normalised.squeeze(0)?.to_vec1()?;
            results.push(vec);
        }

        Ok(results)
    }
}

// ── Model file acquisition ────────────────────────────────────────────────────

/// Resolve local paths for the three model files, downloading if needed.
///
/// Lookup order:
///   1. HuggingFace hub cache (`~/.cache/huggingface/hub/…`) — populated by
///      other tools such as the Python `huggingface_hub` library.
///   2. ecotokens own cache (`~/.cache/ecotokens/models/…`) — written by the
///      download path below.
///   3. Fresh download via reqwest (handles relative Location redirects that
///      the former hf-hub crate failed on).
pub(crate) fn acquire_model_files(
    model_id: &str,
) -> Result<(PathBuf, PathBuf, PathBuf), Box<dyn std::error::Error + Send + Sync>> {
    // 1. HuggingFace hub cache (cache-only lookup, no network)
    if let Some(paths) = try_hf_cache(model_id) {
        return Ok(paths);
    }

    // 2. ecotokens cache
    let cache_dir = ecotokens_model_dir(model_id)?;
    let tok = cache_dir.join("tokenizer.json");
    let cfg = cache_dir.join("config.json");
    let mdl = cache_dir.join("model.safetensors");
    if tok.exists() && cfg.exists() && mdl.exists() {
        return Ok((tok, cfg, mdl));
    }

    // 3. Download
    let base = format!("https://huggingface.co/{model_id}/resolve/main");
    for (filename, dest) in [
        ("tokenizer.json", &tok),
        ("config.json", &cfg),
        ("model.safetensors", &mdl),
    ] {
        if !dest.exists() {
            download_file(&format!("{base}/{filename}"), dest, filename)?;
        }
    }

    Ok((tok, cfg, mdl))
}

/// Check the standard HuggingFace hub cache without any network request.
fn try_hf_cache(model_id: &str) -> Option<(PathBuf, PathBuf, PathBuf)> {
    hf_cache_lookup(&hf_hub_cache_dir()?, model_id)
}

/// The HuggingFace hub cache directory: `$HF_HOME/hub`, or
/// `~/.cache/huggingface/hub` when `HF_HOME` is not set.
fn hf_hub_cache_dir() -> Option<PathBuf> {
    let home = match std::env::var_os("HF_HOME") {
        Some(home) => PathBuf::from(home),
        None => dirs::home_dir()?.join(".cache").join("huggingface"),
    };
    Some(home.join("hub"))
}

/// Look up the three model files of `model_id` at its `main` revision in a
/// HuggingFace hub cache laid out as
/// `<hub_dir>/models--<org>--<name>/refs/main` (holding a commit hash) and
/// `<hub_dir>/models--<org>--<name>/snapshots/<hash>/<file>`.
///
/// Returns `None` unless all three files are present. Reads only, never
/// downloads.
pub fn hf_cache_lookup(hub_dir: &Path, model_id: &str) -> Option<(PathBuf, PathBuf, PathBuf)> {
    // A model id is "<org>/<name>": refuse anything that could leave hub_dir.
    if model_id.is_empty() || model_id.contains("..") || model_id.contains('\\') {
        return None;
    }
    let repo_dir = hub_dir.join(format!("models--{}", model_id.replace('/', "--")));
    let hash = std::fs::read_to_string(repo_dir.join("refs").join("main")).ok()?;
    let hash = hash.trim();
    if hash.is_empty() || hash.contains(['/', '\\']) || hash.contains("..") {
        return None;
    }
    let snapshot = repo_dir.join("snapshots").join(hash);
    let file = |name: &str| {
        let path = snapshot.join(name);
        path.exists().then_some(path)
    };
    Some((
        file("tokenizer.json")?,
        file("config.json")?,
        file("model.safetensors")?,
    ))
}

/// Return (and create) ecotokens' own model cache directory for `model_id`.
fn ecotokens_model_dir(
    model_id: &str,
) -> Result<PathBuf, Box<dyn std::error::Error + Send + Sync>> {
    // Sanitize the model id into a single safe path component: keep '/'→"--"
    // (existing cache layout), map any other path-unsafe character to '-', and
    // neutralize ".." so a malicious/mistyped id cannot escape the cache dir.
    let safe: String = model_id
        .replace('/', "--")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.replace("..", "--");
    let dir = dirs::cache_dir()
        .ok_or("cannot determine cache directory")?
        .join("ecotokens")
        .join("models")
        .join(safe);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Download a single file via reqwest (follows redirects, including relative ones).
fn download_file(
    url: &str,
    dest: &Path,
    display_name: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use indicatif::{ProgressBar, ProgressStyle};

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()?;

    let mut response = client.get(url).send()?;
    if !response.status().is_success() {
        return Err(format!("HTTP {} fetching {url}", response.status()).into());
    }

    let size = response
        .content_length()
        .ok_or("could not determine content length")?;

    eprintln!("ecotokens: downloading {display_name}…");

    let pb = ProgressBar::new(size);
    pb.set_style(
        ProgressStyle::with_template(
            "{spinner:.blue} [{bar:40.green/white}] {bytes}/{total_bytes} ({percent}%) · {bytes_per_sec} · eta {eta}",
        )
        .unwrap()
        .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", "✓"])
        .progress_chars("██░"),
    );
    pb.enable_steady_tick(std::time::Duration::from_millis(80));

    let tmp = dest.with_extension("tmp");
    let mut file = std::fs::File::create(&tmp)?;
    let mut writer = pb.wrap_write(&mut file);
    std::io::copy(&mut response, &mut writer)?;
    pb.finish_and_clear();

    std::fs::rename(&tmp, dest)?;
    Ok(())
}
