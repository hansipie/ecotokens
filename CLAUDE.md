# ecotokens Development Guidelines

Auto-generated from all feature plans. Last updated: 2026-12-10

## Active Technologies
- Rust stable ≥ 1.91 + tantivy 0.27 (index read), similar 2.x (diff/similarity ratio), clap 4 (CLI), rmcp (MCP server), serde/serde_json (serialisation) (002-duplicate-detection)
- Tantivy on-disk index (read-only for this feature); no new storage introduced (002-duplicate-detection)
- Rust stable ≥ 1.91 (no nightly) + serde_json (parsing JSON stdin/stdout), clap 4 (nouvelle sous-commande), tantivy 0.27 (lookup index pour Read), existing filter modules (008-posttooluse-native-tools)
- JSONL existant (`~/.config/ecotokens/metrics.jsonl`) — extension par nouveau champ `hook_type` avec `#[serde(default)]` (008-posttooluse-native-tools)
- Rust stable ≥ 1.91 (no nightly) + tantivy 0.27 (BM25), hnsw_rs 0.3.x (ANN index), candle (embedding), tree-sitter 0.27 (chunking), rmcp (MCP server) (009-semantic-search-embeddings)
- Index tantivy sur disque + `hnsw_index.bin` (bincode 1 layout, hand-written in `search::hnsw`) + `hnsw_meta.json` (009-semantic-search-embeddings)
- Rust stable ≥ 1.91, edition 2021 + no new crates — reuses reqwest 0.13 (blocking), similar 2 (diff), clap 4, rmcp 3 (010-local-text-rewrite)
- Existing SQLite metrics store + plain-text diff files in a configurable directory (010-local-text-rewrite)
- Optional TypeSafe Jev judgments via `src/jev/` (HTTPS, reqwest blocking; `jev` feature) — no new crates; every use falls back to the existing heuristic
- Rust stable ≥ 1.91 (no nightly), edition 2021 + no new crates — reuses clap 4 (subcommands), serde/serde_json (hook I/O, transcript lines), chrono, dirs, rusqlite and `masking::patterns::mask` (011-session-handoff)
- Plain Markdown files under `~/.config/ecotokens/handoff/` plus per-session JSON records; small SQLite table for injection statistics (011-session-handoff)
- Rust stable ≥ 1.91 (no nightly), edition 2021 + existing only: `clap` 4 (subcommands), `serde`/`serde_json`, `toml` 1 (policy files), `globset` 0.4 (path patterns), `rusqlite` 0.44 (`router.db`), `chrono`, `dirs`, `regex`; internal: `jev` (Question/Answers), `handoff` (store, format, transcript), `masking::patterns::mask`. **No new crates.** (012-policy-based-router)
- `~/.config/ecotokens/router.db` (additive columns on `router_decisions`, new `router_outcomes` table); user settings JSON gains list/flag fields; new optional `~/.config/ecotokens/router_rules.toml`; dossiers as Markdown under the existing handoff directory. No project file is ever written. (012-policy-based-router)

- Rust stable (≥ 1.91, no nightly) (001-token-companion)

## Project Structure

```text
src/
├── embed/
│   ├── mod.rs           # Module embed (009)
│   └── candle.rs        # CandleProvider — inference locale all-MiniLM-L6-v2 (009)
├── search/
│   ├── hnsw.rs          # HnswIndex + HnswMeta — index vectoriel ANN (009)
│   ├── embed.rs         # embed_text (Candle/Ollama/LmStudio), cosine_similarity
│   ├── index.rs         # index_directory, SemanticChunk, chunk_file_by_symbols/lines
│   └── query.rs         # search_index, SearchResult (+ line_end, retrieval_source)
tests/
├── unit/                # Tests unitaires rapides (sans réseau)
│   ├── hnsw_test.rs
│   ├── embed_candle_test.rs
│   └── chunking_symbol_test.rs
└── integration/
    └── semantic_search_test.rs   # Tests end-to-end (#[ignore] pour tests réseau)
```

## Commands

`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`

## Code Style

Rust stable (≥ 1.91, no nightly): Follow standard conventions

## Recent Changes
- 012-policy-based-router: Added Rust stable ≥ 1.91 (no nightly), edition 2021 + existing only: `clap` 4 (subcommands), `serde`/`serde_json`, `toml` 1 (policy files), `globset` 0.4 (path patterns), `rusqlite` 0.44 (`router.db`), `chrono`, `dirs`, `regex`; internal: `jev` (Question/Answers), `handoff` (store, format, transcript), `masking::patterns::mask`. **No new crates.**
- 011-session-handoff: Added `src/handoff/` — manual `/handoff` skill + SessionStart hook that saves and re-injects a structured session state around `/clear` and compaction, no new crates
- 010-local-text-rewrite: Added `src/rewrite/` — local-LLM text transformation (CLI + MCP + opt-in pipeline stage), no new crates


<!-- MANUAL ADDITIONS START -->
## Test plan: mode opératoire condensé
1. Avant toute PR, exécuter `cargo fmt --check`, `cargo clippy -- -D warnings`, puis `cargo test`.
2. Si la modification touche `src/filter/*`, appliquer le TEST-PLAN sections B et G.
3. Si la modification touche `src/hook/*` ou `src/install/*`, appliquer les sections C, D et G.
4. Si la modification touche `src/metrics/*` ou `src/tui/gain.rs`, appliquer les sections E et H.
5. Si la modification touche `src/search/*`, `src/trace/*`, `src/daemon/*` ou `src/mcp/*`, appliquer les sections F et I.
6. Si la modification touche `src/masking/*`, traiter la section G comme bloquante.
7. Vérifier que les sorties courtes restent lisibles et que les grosses sorties sont réellement réduites.
8. Vérifier que les erreurs, échecs de tests, tracebacks et identifiants utiles restent visibles après filtrage.
9. Vérifier qu'aucun secret n'apparaît en clair dans les sorties testées.
10. Vérifier que les installs et uninstalls restent idempotents et ne cassent pas les entrées tierces.
11. Vérifier que `ecotokens gain` et `ecotokens gain --json` restent cohérents après des runs filtrés.
12. Si le changement touche l'indexation ou la recherche, valider `index`, `search`, `outline`, `trace`, `watch` et `mcp-server`.
13. Si le changement touche le TUI, vérifier le rendu sur données vides et le comportement de navigation de base.
14. Avant une release, exécuter tous les tests P0 du fichier `docs/TEST-PLAN.md` puis la QA manuelle ciblée.
15. Ne livrer que si les critères de sortie du `docs/TEST-PLAN.md` sont satisfaits et sans régression connue.
<!-- MANUAL ADDITIONS END -->
