use chrono;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tantivy::directory::error::OpenWriteError;
use tantivy::schema::*;
use tantivy::{doc, Index, IndexWriter, Term};

use super::embed::embed_text;
use super::hnsw::{HnswIndex, HnswMeta};
use super::is_indexable_extension;
use super::symbols::{parse_symbols, write_symbols};
use super::text_docs::index_text_doc;

/// Window size (in lines) for the fallback line-based chunker. Shared with the
/// query fallback so reconstructed chunk keys stay aligned with stored IDs.
pub const LINE_CHUNK_SIZE: usize = 50;

#[derive(Debug, Clone)]
pub struct IndexOptions {
    pub reset: bool,
    pub path: PathBuf,
    pub index_dir: PathBuf,
    pub progress: Option<Arc<AtomicUsize>>,
    /// Embedding provider (None = BM25 only)
    pub embed_provider: crate::config::settings::EmbedProvider,
    /// Optional channel to forward log messages (used by TUI watch to avoid breaking the screen).
    /// When None, messages are printed to stderr directly.
    pub log_tx: Option<std::sync::mpsc::Sender<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStats {
    pub file_count: u32,
    pub total_file_count: u32,
    pub chunk_count: u32,
    pub symbolic_chunk_count: u32,
    pub vector_count: u32,
    pub embed_model: Option<String>,
    /// Chunks of this run for which the configured embedding provider returned
    /// nothing (provider down, model missing, ...). They are still searchable
    /// through BM25. Always 0 when no provider is configured.
    #[serde(default)]
    pub embed_failed_count: u32,
}

/// A single indexable unit — either a tree-sitter symbol or a 50-line window.
#[derive(Debug, Clone)]
pub struct SemanticChunk {
    /// Stable embedding key: `sym.id` for symbol chunks, `"rel_path:idx"` for line chunks
    pub id: String,
    pub file_path: String,
    pub line_start: u64,
    #[allow(dead_code)]
    pub line_end: u64,
    pub content: String,
    #[allow(dead_code)]
    pub is_symbolic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SemanticManifest {
    version: u32,
    files: HashMap<String, SemanticManifestFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SemanticManifestFile {
    mtime: u64,
    chunk_ids: Vec<String>,
}

/// Produce symbol-based chunks from a set of parsed symbols.
pub fn chunk_file_by_symbols(
    symbols: &[super::symbols::Symbol],
    rel_path: &str,
) -> Vec<SemanticChunk> {
    symbols
        .iter()
        .map(|sym| SemanticChunk {
            id: sym.id.clone(),
            file_path: rel_path.to_string(),
            line_start: sym.line_start,
            line_end: sym.line_end,
            content: sym.source.clone(),
            is_symbolic: true,
        })
        .collect()
}

/// Produce 50-line window chunks (fallback for files without tree-sitter support).
pub fn chunk_file_by_lines(content: &str, rel_path: &str) -> Vec<SemanticChunk> {
    let lines: Vec<&str> = content.lines().collect();
    lines
        .chunks(LINE_CHUNK_SIZE)
        .enumerate()
        .map(|(idx, chunk)| {
            let line_start = idx as u64 * LINE_CHUNK_SIZE as u64;
            SemanticChunk {
                id: format!("{rel_path}:{idx}"),
                file_path: rel_path.to_string(),
                line_start,
                line_end: line_start + chunk.len() as u64 - 1,
                content: chunk.join("\n"),
                is_symbolic: false,
            }
        })
        .collect()
}

pub fn build_schema() -> (Schema, Field, Field, Field, Field, Field) {
    let mut builder = Schema::builder();
    let file_path = builder.add_text_field("file_path", STRING | STORED);
    let content = builder.add_text_field("content", TEXT | STORED);
    let kind = builder.add_text_field("kind", STRING | STORED); // "bm25" | "symbol"
    let line_start = builder.add_u64_field("line_start", STORED);
    let symbol_id = builder.add_text_field("symbol_id", STRING | STORED);
    (
        builder.build(),
        file_path,
        content,
        kind,
        line_start,
        symbol_id,
    )
}

pub fn open_or_create_index(index_dir: &Path, reset: bool) -> tantivy::Result<Index> {
    if reset && index_dir.exists() {
        std::fs::remove_dir_all(index_dir)?;
    }
    std::fs::create_dir_all(index_dir)?;
    let (schema, _, _, _, _, _) = build_schema();
    if index_dir.join("meta.json").exists() && !reset {
        Index::open_in_dir(index_dir)
    } else {
        Index::create_in_dir(index_dir, schema)
    }
}

/// Index all text files in `path` using BM25 (tantivy).
/// If `opts.embed_provider` is configured, compute and store chunk embeddings
/// into `{index_dir}/embeddings.json`.
fn load_timestamps(dir: &Path) -> HashMap<String, u64> {
    let p = dir.join("file_timestamps.json");
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_timestamps(dir: &Path, ts: &HashMap<String, u64>) {
    if let Ok(s) = serde_json::to_string(ts) {
        // Atomic write (project policy): a crash here would otherwise lose all
        // per-file timestamps and force a full re-index on the next run.
        let _ = crate::config::atomic_write(&dir.join("file_timestamps.json"), s);
    }
}

fn load_semantic_manifest(dir: &Path) -> SemanticManifest {
    let path = dir.join("semantic_manifest.json");
    let Some(mut manifest) = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<SemanticManifest>(&s).ok())
    else {
        return SemanticManifest {
            version: 1,
            files: HashMap::new(),
        };
    };
    if manifest.version != 1 {
        manifest.files.clear();
        manifest.version = 1;
    }
    manifest
}

fn save_semantic_manifest(dir: &Path, manifest: &SemanticManifest) {
    if let Ok(s) = serde_json::to_string(manifest) {
        // Atomic write (project policy): a partial write corrupts the manifest,
        // which would silently reset `seen_chunk_ids` on the next run.
        let _ = crate::config::atomic_write(&dir.join("semantic_manifest.json"), s);
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
struct EmbeddingRetryState {
    model_id: String,
    failures: u32,
    retry_at: i64,
}

const EMBEDDING_RETRY_BASE_SECS: i64 = 60;
const EMBEDDING_RETRY_MAX_SECS: i64 = 30 * 60;

fn load_embedding_retry(dir: &Path) -> Option<EmbeddingRetryState> {
    std::fs::read_to_string(dir.join("hnsw_retry.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn embedding_retry_due(dir: &Path, model_id: &str) -> bool {
    let now = chrono::Utc::now().timestamp();
    load_embedding_retry(dir)
        .filter(|state| state.model_id == model_id)
        // A deadline further away than the longest backoff was written by a
        // clock that has since moved back: it would block retries for hours.
        .map(|state| {
            now >= state.retry_at || state.retry_at.saturating_sub(now) > EMBEDDING_RETRY_MAX_SECS
        })
        .unwrap_or(true)
}

fn record_embedding_retry(dir: &Path, model_id: &str) {
    let failures = load_embedding_retry(dir)
        .filter(|state| state.model_id == model_id)
        .map(|state| state.failures.saturating_add(1))
        .unwrap_or(1);
    let delay = EMBEDDING_RETRY_BASE_SECS
        .saturating_mul(1_i64 << failures.saturating_sub(1).min(10))
        .min(EMBEDDING_RETRY_MAX_SECS);
    let state = EmbeddingRetryState {
        model_id: model_id.to_string(),
        failures,
        retry_at: chrono::Utc::now().timestamp() + delay,
    };
    if let Ok(json) = serde_json::to_string(&state) {
        let _ = crate::config::atomic_write(&dir.join("hnsw_retry.json"), json);
    }
}

/// Drops the retry state, unless it belongs to another model than `model_id`:
/// a run with another model (a watcher started before the config change)
/// must not cancel the backoff of the configured model.
fn clear_embedding_retry(dir: &Path, model_id: Option<&str>) {
    let other_model = model_id.is_some_and(|model| {
        load_embedding_retry(dir).is_some_and(|state| state.model_id != model)
    });
    if !other_model {
        let _ = std::fs::remove_file(dir.join("hnsw_retry.json"));
    }
}

/// Drops from the kept index of a previous model the vectors of the files
/// whose content changed (or that were deleted) while the configured model
/// could not embed them. Chunk ids are `{path}:{n}` and survive an edit, so
/// without this a revert to the previous model would reuse those vectors.
fn prune_kept_index(dir: &Path, paths: &[String], log: impl Fn(String)) {
    if paths.is_empty() {
        return;
    }
    let (Some(index), Some(mut meta)) = (HnswIndex::load(dir), HnswMeta::load(dir)) else {
        return;
    };
    let mut embeddings = index.to_embeddings();
    let before = embeddings.len();
    for path in paths {
        remove_embeddings_for_path(&mut embeddings, path);
    }
    if embeddings.len() == before {
        return;
    }
    if embeddings.is_empty() {
        let _ = std::fs::remove_file(dir.join("hnsw_index.bin"));
        let _ = std::fs::remove_file(dir.join("hnsw_meta.json"));
        return;
    }
    let data: Vec<(String, Vec<f32>)> = embeddings.into_iter().collect();
    if let Err(e) = HnswIndex::build(&data).save(dir) {
        // The stale vectors stay on disk: drop the index rather than keep them.
        log(format!(
            "ecotokens: warning: could not prune the kept HNSW index: {e}"
        ));
        let _ = std::fs::remove_file(dir.join("hnsw_index.bin"));
        let _ = std::fs::remove_file(dir.join("hnsw_meta.json"));
        return;
    }
    meta.vector_count = data.len();
    let _ = meta.save(dir);
}

fn file_mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn remove_embeddings_for_path(embeddings: &mut HashMap<String, Vec<f32>>, rel_path: &str) {
    let symbol_prefix = format!("{rel_path}::");
    let line_prefix = format!("{rel_path}:");
    embeddings.retain(|id, _| {
        !(id.starts_with(&symbol_prefix) || id.starts_with(&line_prefix) || id == rel_path)
    });
}

fn semantic_chunks_for_file(
    path: &Path,
    rel_path: &str,
    content: &str,
) -> (Vec<SemanticChunk>, Vec<super::symbols::Symbol>) {
    let ext_str = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut raw_symbols = match ext_str {
        e if super::is_code_extension(e) => parse_symbols(path).unwrap_or_default(),
        e if super::is_text_doc_extension(e) => index_text_doc(path, rel_path).unwrap_or_default(),
        _ => vec![],
    };

    // Fix IDs: parse_symbols uses just the basename; we need the rel_path prefix
    let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    for sym in &mut raw_symbols {
        if sym.file_path == filename {
            if let Some(suffix) = sym.id.strip_prefix(&format!("{filename}::")) {
                sym.id = format!("{rel_path}::{suffix}");
            }
            sym.file_path = rel_path.to_string();
        }
    }

    let chunks = if !raw_symbols.is_empty() && !super::is_searched_by_lines(ext_str) {
        chunk_file_by_symbols(&raw_symbols, rel_path)
    } else {
        chunk_file_by_lines(content, rel_path)
    };

    (chunks, raw_symbols)
}

/// Waits for pending segment merges, then deletes the segment files no longer
/// referenced by `meta.json`. Tantivy never removes merged-away segments on its
/// own, so without this every run leaves its old segments on disk.
///
/// Best-effort: the index is already committed, so a failure here only delays
/// the cleanup to the next run.
fn compact_index(index: &Index, writer: IndexWriter) {
    let _ = writer.wait_merging_threads();
    if let Ok(gc_writer) = index.writer::<tantivy::TantivyDocument>(15_000_000) {
        let _ = gc_writer.garbage_collect_files().wait();
    }
}

/// Consecutive failed retries after which an index run stops retrying the
/// chunks that an earlier run left without a vector.
const RETRY_FAILURE_LIMIT: u32 = 3;

/// Consecutive embedding failures after which a run that embeds the repository
/// for a new model stops calling the provider.
const MODEL_CHANGE_FAILURE_LIMIT: u32 = 10;

/// The lock file serializing the indexing runs on `index_dir`: a sibling of the
/// directory, not a file inside it, as `--reset` removes the directory.
pub fn index_lock_path(index_dir: &Path) -> PathBuf {
    let normalized: PathBuf = index_dir.components().collect();
    let mut name = normalized.into_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

/// Takes the lock serializing the indexing runs on `index_dir`, waiting for a
/// run in progress (the watcher, a manual `ecotokens index`) to finish.
///
/// Tantivy reads `.managed.json` when the index is opened, before its own
/// writer lock is taken: a run that opened the index while another one was
/// committing would keep a stale managed list, and its garbage collection could
/// drop the other run's files from it, leaving them on disk forever. Taking
/// this lock before opening the index makes every run load a fresh list.
fn lock_index(index_dir: &Path) -> std::io::Result<std::fs::File> {
    let path = index_lock_path(index_dir);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)?;
    // Called through the trait: `File` has inherent methods of the same names
    // since Rust 1.89, above the MSRV.
    use fs4::fs_std::FileExt;
    if !FileExt::try_lock_exclusive(&file)? {
        eprintln!("ecotokens index: waiting for another indexing run on this index…");
        FileExt::lock_exclusive(&file)?;
    }
    Ok(file)
}

/// Deletes the `<segment>.<opstamp>.del` files that the last committed meta
/// does not reference. `garbage_collect_files` only deletes the files listed in
/// `.managed.json`; a power loss, or an index copied without an up-to-date
/// list, can leave an unlisted one behind, and the next commit that reaches the
/// same opstamp then fails with `FileAlreadyExists` on every run.
///
/// Must run while holding the index lock and the tantivy writer, before any
/// commit: no other run can be writing a delete file at that point.
fn remove_unreferenced_delete_files(index: &Index, index_dir: &Path) {
    let Ok(metas) = index.searchable_segment_metas() else {
        return;
    };
    let referenced: HashSet<PathBuf> = metas
        .iter()
        .filter(|m| m.has_deletes())
        .map(|m| m.relative_path(tantivy::index::SegmentComponent::Delete))
        .collect();
    let Ok(entries) = std::fs::read_dir(index_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = PathBuf::from(entry.file_name());
        if name.extension().is_some_and(|e| e == "del") && !referenced.contains(&name) {
            if let Err(err) = std::fs::remove_file(entry.path()) {
                eprintln!(
                    "ecotokens index: could not remove leftover {}: {err}",
                    name.display()
                );
            }
        }
    }
}

/// Indexes `opts.path`, see [`index_directory_until`]. Stops early, keeping
/// the work done so far, when the process receives SIGTERM or SIGINT and
/// [`crate::daemon::shutdown::install`] was called.
pub fn index_directory(opts: IndexOptions) -> tantivy::Result<IndexStats> {
    index_directory_until(opts, crate::daemon::shutdown::flag())
}

/// Indexes `opts.path`, one run at a time per index directory.
///
/// When `cancel` becomes true the walk stops at the next file: the files
/// indexed so far are committed and the side files saved, the files not
/// reached keep their previous state, and no file is treated as deleted.
pub fn index_directory_until(
    opts: IndexOptions,
    cancel: &AtomicBool,
) -> tantivy::Result<IndexStats> {
    let _lock = lock_index(&opts.index_dir)?;
    index_directory_locked(opts, cancel)
}

fn index_directory_locked(opts: IndexOptions, cancel: &AtomicBool) -> tantivy::Result<IndexStats> {
    // When the stored vectors come from another model than the configured one
    // (`model_mismatch`), every chunk is embedded again with the new model while
    // BM25 stays incremental. The previous model's index is kept until the new
    // provider produces vectors; when it produces none, the attempt is retried
    // after a backoff (`hnsw_retry.json`) instead of on every watcher cycle.
    // `model_changed` is true when an attempt is due in this run.
    let current_model_id = super::embed::configured_model_id(&opts.embed_provider);
    let stored_model_id = HnswMeta::load(&opts.index_dir).map(|meta| meta.model_id);
    let model_mismatch = current_model_id
        .zip(stored_model_id.as_deref())
        .is_some_and(|(current, stored)| current != stored);
    let model_changed = model_mismatch
        && current_model_id.is_some_and(|model| embedding_retry_due(&opts.index_dir, model));
    // `--reset` rebuilds everything now: it ignores the backoff.
    let embedding_attempt_enabled = opts.reset || !model_mismatch || model_changed;
    macro_rules! log {
        ($($arg:tt)*) => {{
            let msg = format!($($arg)*);
            match &opts.log_tx {
                Some(tx) => { let _ = tx.send(msg); }
                None => eprintln!("{msg}"),
            }
        }};
    }

    // Remove a stale index file, warning on any error other than "not found" so
    // that leftover vectors for the wrong model are not silently carried forward.
    macro_rules! remove_stale {
        ($name:expr) => {{
            let p = opts.index_dir.join($name);
            if let Err(e) = std::fs::remove_file(&p) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log!("ecotokens: failed to remove stale {}: {e}", $name);
                }
            }
        }};
    }

    // The existing HNSW index is only replaced once the new provider has
    // produced vectors (see the final branch below); deleting it here would
    // leave the semantic search empty when the new provider is unreachable.
    if model_changed {
        log!("ecotokens: embedding model changed — rebuilding semantic index");
        remove_stale!("semantic_manifest.json");
    }

    // T054 — migrate legacy embeddings.json → hnsw_index.bin on first run after upgrade
    let hnsw_bin = opts.index_dir.join("hnsw_index.bin");
    let legacy_json = opts.index_dir.join("embeddings.json");
    if !hnsw_bin.exists() && legacy_json.exists() {
        let legacy = super::embed::load_embeddings(&opts.index_dir);
        if !legacy.is_empty() {
            log!(
                "ecotokens: migrating {} legacy embeddings to hnsw_index.bin…",
                legacy.len()
            );
            let hnsw_data: Vec<(String, Vec<f32>)> = legacy.into_iter().collect();
            let hnsw = HnswIndex::build(&hnsw_data);
            let _ = hnsw.save(&opts.index_dir);
        }
    }

    let index = open_or_create_index(&opts.index_dir, opts.reset)?;
    let (_, file_path_field, content_field, kind_field, line_start_field, _symbol_id_field) =
        build_schema();

    let mut writer: IndexWriter = index.writer(200_000_000)?;
    // A commit interrupted midway (process killed, crash) leaves files that
    // the last committed meta does not reference, such as `<segment>.<opstamp>.del`.
    // The next run, replaying the same operations, reaches the same opstamp and
    // its commit fails with `FileAlreadyExists`; as the timestamps are then not
    // saved, every later run does the same and the index stays stuck. Deleting
    // those leftovers before writing breaks the loop. Best-effort, like the
    // collection after the commit in `compact_index`; a failure is reported,
    // as the commit below will then likely fail the same way.
    match writer.garbage_collect_files().wait() {
        Ok(gc) if !gc.failed_to_delete_files.is_empty() => eprintln!(
            "ecotokens index: could not remove {} leftover index file(s): {:?}",
            gc.failed_to_delete_files.len(),
            gc.failed_to_delete_files
        ),
        Ok(_) => {}
        Err(err) => eprintln!("ecotokens index: leftover cleanup failed: {err}"),
    }
    remove_unreferenced_delete_files(&index, &opts.index_dir);

    // Paths the previous run indexed. Kept apart from `timestamps`, which a
    // model change empties to re-embed everything: deletions are still found
    // from them, so a file deleted before the model change leaves BM25 (#174).
    let previous_timestamps = if opts.reset {
        HashMap::new()
    } else {
        load_timestamps(&opts.index_dir)
    };
    // Incremental mode: per-file timestamps to skip unchanged files
    let mut timestamps = if model_changed {
        HashMap::new()
    } else {
        previous_timestamps.clone()
    };
    let mut semantic_manifest = if opts.reset || model_changed {
        SemanticManifest {
            version: 1,
            files: HashMap::new(),
        }
    } else {
        load_semantic_manifest(&opts.index_dir)
    };
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut seen_chunk_ids: HashSet<String> = HashSet::new();

    let mut file_count = 0u32;
    let mut chunk_count = 0u32;
    let mut symbolic_chunk_count = 0u32;
    let mut embed_failed_count = 0u32;
    // Consecutive failed retries of chunks left without a vector by an earlier
    // run. Retrying stops for this run at RETRY_FAILURE_LIMIT, so a provider
    // that is down costs a few attempts per run, not one per missing chunk,
    // while a single chunk the provider always rejects does not block the rest.
    let mut retry_failures = 0u32;
    // Consecutive failures while embedding the repository for a new model. A
    // provider that hangs costs its HTTP timeout per chunk: past
    // MODEL_CHANGE_FAILURE_LIMIT the run stops calling it, and the chunks left
    // without a vector are picked up by the retries of later runs.
    let mut model_change_failures = 0u32;
    // Files whose content changed (or that were deleted) since the previous run.
    // When the previous model's index is kept, their vectors are stale.
    let mut changed_paths: Vec<String> = Vec::new();
    let embeds = matches!(
        opts.embed_provider,
        crate::config::settings::EmbedProvider::Candle { .. }
            | crate::config::settings::EmbedProvider::Ollama { .. }
    );
    // Seed with existing embeddings so unchanged chunks keep their vectors.
    // Prefer hnsw_index.bin (current format); fall back to legacy embeddings.json.
    // Vectors from a different model must not be reused for the new model.
    let mut embeddings: HashMap<String, Vec<f32>> = if opts.reset || model_mismatch {
        HashMap::new()
    } else {
        HnswIndex::load(&opts.index_dir)
            .map(|h| h.to_embeddings())
            .unwrap_or_else(|| super::embed::load_embeddings(&opts.index_dir))
    };

    let walker = ignore::WalkBuilder::new(&opts.path)
        .hidden(false)
        .git_ignore(true)
        .filter_entry(|e| e.depth() == 0 || !is_noisy_entry(e))
        .build();

    let mut interrupted = false;
    for entry in walker {
        if cancel.load(Ordering::Relaxed) {
            interrupted = true;
            break;
        }
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !is_indexable_extension(ext) {
            continue;
        }

        if let Some(p) = &opts.progress {
            p.fetch_add(1, Ordering::Relaxed);
        }

        // Skip files larger than 50 MB to avoid memory exhaustion
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if file_size > 50 * 1024 * 1024 {
            log!(
                "Skipping large file: {} ({} MB)",
                path.display(),
                file_size / 1024 / 1024
            );
            continue;
        }

        let rel_path = path
            .strip_prefix(&opts.path)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_string_lossy().into_owned());

        seen_paths.insert(rel_path.clone());

        // Skip unchanged files (incremental mode)
        let mtime = file_mtime(path);
        if !opts.reset && timestamps.get(&rel_path) == Some(&mtime) {
            let retrying =
                embedding_attempt_enabled && embeds && retry_failures < RETRY_FAILURE_LIMIT;
            if let Some(entry) = semantic_manifest.files.get(&rel_path) {
                // An unchanged file is skipped unless some of its chunks have
                // no vector: an earlier run failed to embed them (#174).
                let complete =
                    !retrying || entry.chunk_ids.iter().all(|id| embeddings.contains_key(id));
                if entry.mtime == mtime && complete {
                    seen_chunk_ids.extend(entry.chunk_ids.iter().cloned());
                    continue;
                }
            }

            let Ok(content) = std::fs::read_to_string(path) else {
                continue;
            };
            let (chunks, _) = semantic_chunks_for_file(path, &rel_path, &content);
            if retrying {
                for chunk in &chunks {
                    if retry_failures >= RETRY_FAILURE_LIMIT {
                        break;
                    }
                    if embeddings.contains_key(&chunk.id) {
                        continue;
                    }
                    match embed_text(&chunk.content, &opts.embed_provider) {
                        Some(vec) => {
                            embeddings.insert(chunk.id.clone(), vec);
                            retry_failures = 0;
                        }
                        None => {
                            embed_failed_count += 1;
                            retry_failures += 1;
                        }
                    }
                }
            }
            let chunk_ids: Vec<String> = chunks.into_iter().map(|chunk| chunk.id).collect();
            seen_chunk_ids.extend(chunk_ids.iter().cloned());
            semantic_manifest
                .files
                .insert(rel_path.clone(), SemanticManifestFile { mtime, chunk_ids });
            continue;
        }

        // Remove stale docs for this file before re-adding
        let term = Term::from_field_text(file_path_field, &rel_path);
        writer.delete_term(term);
        remove_embeddings_for_path(&mut embeddings, &rel_path);

        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        if previous_timestamps.get(&rel_path) != Some(&mtime) {
            changed_paths.push(rel_path.clone());
        }

        let (bm25_chunks, raw_symbols) = semantic_chunks_for_file(path, &rel_path, &content);
        let chunk_ids: Vec<String> = bm25_chunks.iter().map(|chunk| chunk.id.clone()).collect();
        seen_chunk_ids.extend(chunk_ids.iter().cloned());

        // ── BM25 indexing ───────────────────────────────────────────────────
        for chunk in &bm25_chunks {
            writer.add_document(doc!(
                file_path_field  => chunk.file_path.clone(),
                content_field    => chunk.content.clone(),
                kind_field       => "bm25",
                line_start_field => chunk.line_start,
                _symbol_id_field => chunk.id.clone(),
            ))?;
            chunk_count += 1;
            if chunk.is_symbolic {
                symbolic_chunk_count += 1;
            }

            // Embedding (best-effort; skips if provider unavailable)
            let gave_up = model_mismatch && model_change_failures >= MODEL_CHANGE_FAILURE_LIMIT;
            if !embeddings.contains_key(&chunk.id) && embedding_attempt_enabled && !gave_up {
                if let Some(vec) = embed_text(&chunk.content, &opts.embed_provider) {
                    embeddings.insert(chunk.id.clone(), vec);
                    model_change_failures = 0;
                } else if embeds {
                    embed_failed_count += 1;
                    model_change_failures += 1;
                }
            }
        }

        // ── Symbol-level tantivy index (for outline / lookup_symbol) ────────
        if !raw_symbols.is_empty() {
            let _ = write_symbols(&raw_symbols, &mut writer); // best-effort
        }

        timestamps.insert(rel_path.clone(), mtime);
        semantic_manifest
            .files
            .insert(rel_path, SemanticManifestFile { mtime, chunk_ids });
        file_count += 1;
    }

    if interrupted {
        log!("ecotokens index: interrupted, saving the files indexed so far");
        // The files not reached are not deleted: keep what the previous run
        // knew of them, so a deletion is still found by a later run even when
        // this one emptied `timestamps` for a model change. A file kept this
        // way without its vectors gets them back through the retry above.
        for (p, mtime) in &previous_timestamps {
            timestamps.entry(p.clone()).or_insert(*mtime);
        }
    }

    // Remove docs for files that no longer exist, including those only the
    // previous run knew about (`timestamps` starts empty on a model change).
    // An interrupted walk did not see every file: it deletes nothing.
    let deleted: Vec<String> = if interrupted {
        Vec::new()
    } else {
        timestamps
            .keys()
            .chain(previous_timestamps.keys())
            .filter(|p| !seen_paths.contains(*p))
            .cloned()
            .collect::<HashSet<String>>()
            .into_iter()
            .collect()
    };
    for p in &deleted {
        let term = Term::from_field_text(file_path_field, p.as_str());
        writer.delete_term(term);
        remove_embeddings_for_path(&mut embeddings, p);
    }
    for p in deleted {
        timestamps.remove(&p);
        semantic_manifest.files.remove(&p);
        changed_paths.push(p);
    }

    if let Err(err) = writer.commit() {
        if matches!(
            err,
            tantivy::TantivyError::OpenWriteError(OpenWriteError::FileAlreadyExists(_))
        ) {
            log!(
                "ecotokens index: commit blocked by a leftover index file; \
                 if this persists, rebuild with `ecotokens index --reset`"
            );
        }
        return Err(err);
    }
    compact_index(&index, writer);

    save_timestamps(&opts.index_dir, &timestamps);
    save_semantic_manifest(&opts.index_dir, &semantic_manifest);

    // An interrupted walk did not list the chunks of the files it did not
    // reach: their vectors stay.
    if !interrupted {
        embeddings.retain(|id, _| seen_chunk_ids.contains(id));
    }

    // The previous model's index is kept, with its metadata, when the new
    // model produced no vector in this run: its provider failed, a retry is in
    // backoff, or the run was interrupted first. Search ignores it while the
    // configured model differs; it is replaced once the new provider works.
    let keep_previous_model = model_mismatch
        && !opts.reset
        && embeddings.is_empty()
        && (embed_failed_count > 0 || interrupted || !model_changed);

    // Build HNSW index when embeddings are available.
    let (final_vector_count, final_embed_model) = if keep_previous_model {
        if embed_failed_count > 0 {
            if let Some(model_id) = current_model_id {
                record_embedding_retry(&opts.index_dir, model_id);
            }
        }
        prune_kept_index(&opts.index_dir, &changed_paths, |msg| log!("{msg}"));
        (0, None)
    } else if !embeddings.is_empty() {
        let hnsw_data: Vec<(String, Vec<f32>)> = embeddings.into_iter().collect();
        let vector_count = hnsw_data.len();
        // With embeddings disabled, every surviving vector still belongs to the stored model.
        let model_id = current_model_id
            .or(stored_model_id.as_deref())
            .unwrap_or_default()
            .to_string();
        let meta = HnswMeta {
            model_id: model_id.clone(),
            dimension: hnsw_data.iter().map(|(_, v)| v.len()).next().unwrap_or(0),
            vector_count,
            indexed_at: chrono::Utc::now().to_rfc3339(),
        };
        // Both writes are atomic. If the vectors cannot be written, the
        // previous index and its metadata stay as they were, still consistent.
        // If the metadata cannot be written after them, the new vectors would
        // sit under the previous model's name: drop both.
        match HnswIndex::build(&hnsw_data).save(&opts.index_dir) {
            Err(e) => {
                log!("ecotokens: warning: could not save HNSW index: {e}");
                (0, None)
            }
            Ok(()) => match meta.save(&opts.index_dir) {
                Err(e) => {
                    log!("ecotokens: warning: could not save HNSW metadata: {e}");
                    let _ = std::fs::remove_file(opts.index_dir.join("hnsw_index.bin"));
                    let _ = std::fs::remove_file(opts.index_dir.join("hnsw_meta.json"));
                    (0, None)
                }
                Ok(()) => {
                    let _ = std::fs::remove_file(opts.index_dir.join("embeddings.json"));
                    clear_embedding_retry(&opts.index_dir, current_model_id);
                    (vector_count as u32, Some(model_id))
                }
            },
        }
    } else {
        let _ = std::fs::remove_file(opts.index_dir.join("hnsw_index.bin"));
        let _ = std::fs::remove_file(opts.index_dir.join("hnsw_meta.json"));
        let _ = std::fs::remove_file(opts.index_dir.join("embeddings.json"));
        clear_embedding_retry(&opts.index_dir, current_model_id);
        (0, None)
    };

    Ok(IndexStats {
        file_count,
        total_file_count: timestamps.len() as u32,
        chunk_count,
        symbolic_chunk_count,
        vector_count: final_vector_count,
        embed_model: final_embed_model,
        embed_failed_count,
    })
}

/// True for a directory entry named like one of the noisy directories
/// (caches, virtualenvs, dependency trees) the walk must not descend into.
fn is_noisy_entry(entry: &ignore::DirEntry) -> bool {
    entry.file_type().is_some_and(|t| t.is_dir())
        && entry
            .file_name()
            .to_str()
            .is_some_and(super::is_noisy_dir_name)
}

/// Count files that would be considered indexable during indexing.
pub fn count_indexable_files(path: &Path) -> u64 {
    let walker = ignore::WalkBuilder::new(path)
        .hidden(false)
        .git_ignore(true)
        .filter_entry(|e| e.depth() == 0 || !is_noisy_entry(e))
        .build();

    walker
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter(|e| {
            let ext = e.path().extension().and_then(|x| x.to_str()).unwrap_or("");
            is_indexable_extension(ext)
        })
        .count() as u64
}
