# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **Go, Java, shell, HTML and CSS support**: `.go`, `.java`, `.sh`, `.bash`, `.html` and `.css` files are now indexed, searched and watched, with their symbols in `outline`, `symbol` and `trace`: Go functions, methods and types; Java classes, interfaces, enums and records with their methods and constructors; shell functions; CSS rules, `@media` and `@keyframes` (named by their selectors or query); HTML elements that have an `id`. Go files are split by symbols for search, like the other code files. Java, shell, HTML and CSS files are split into line windows, since their symbols leave code out (shell commands outside any function, HTML without an `id`) or overlap (Java methods inside their class). New dependencies: `tree-sitter-go`, `tree-sitter-java`, `tree-sitter-bash`, `tree-sitter-html` and `tree-sitter-css`.

- **`OLLAMA_HOST` support**: embeddings, AI summary and rewrite now share one default Ollama URL: the configured URL, then `OLLAMA_HOST` (same syntax as Ollama), then `http://localhost:11434`. `0.0.0.0` and `::` are read as `127.0.0.1`, and AI summary and rewrite still refuse a non-local address. `ecotokens config` shows each URL with its source and hides credentials. `OLLAMA_HOST` is never written to `config.json`, and a URL already saved there keeps precedence (#182).

### Fixed

- **Private keys cut before their END line are masked**: the key lines of such a block were shown in clear (on stderr, those after the first 200 lines). They are now masked also behind line numbers, `grep` or diff prefixes and timestamps, and in JSON. Text after a cut key stays visible: an END line with another label no longer hides everything before it (#170).
- **AI summary refused `http://[::1]`**: the IPv6 loopback address is now accepted, as it already was for rewrite.
- **Symbol names holding `::` or `#` in `trace`**: the name of a symbol is now read from its ID up to the last `#`, so a CSS selector such as `a::before` or `#main` is no longer cut short when tracing callers and callees.
- **Project root misdetected under an inherited `GIT_DIR`**: git exports `GIT_DIR` to hooks and `rebase --exec` run in a linked worktree, and tools such as yadm or vcsh export it with `GIT_WORK_TREE`. The `git` that ecotokens runs to find the repository around a directory inherited them, so any directory, even a temporary one, became its own project root (or every directory mapped to `GIT_WORK_TREE`). Metrics and Jev stats could then be filed under the wrong project, the MCP server and `search` could scope the index to the wrong root, and the router dossier could diff another repository. These `git` calls now ignore the inherited repository variables and find the repository from the directory alone.
- **Auto-watch watchers outliving their sessions**: a watcher only stopped when its session count dropped to zero, but every `SessionStart` added one, including compactions, which have no matching `SessionEnd`, and a session closed without its end hook (terminal closed, crash) was never released. Watchers for projects with no open session kept running for days, holding gigabytes of memory. Sessions are now identified by the agent process that hosts them (Claude Code, Pi, Hermes, Qwen Code), or by the harness session id when the process cannot be told: a session reopened by `/clear`, compaction or resume is counted once, and one whose agent has exited is dropped. Every minute, a background watcher checks for agents that have exited and stops once none of its sessions is left. Counts written by older versions are still honoured but cannot be checked: run `ecotokens watch --stop <dir>` once for a watcher that is left over. A `/clear` no longer stops the watcher and reindexes from scratch either (#173).
- **Index stuck after an interrupted commit**: a commit cut short (watcher stopped or killed while indexing, crash) left delete files behind. The next run replays the same operations, reaches the same commit number and fails with `FileAlreadyExists("<segment>.<opstamp>.del")`. Since the file timestamps are then not saved, every later run failed the same way and the index stopped updating until `index --reset`. Each run now first removes, best effort, the files the index manages but its last commit does not reference.
- **Watcher stopped cleanly on SIGTERM**: `watch --stop`, the session-end hook and systemd stop a watcher with SIGTERM, which killed it wherever it was, possibly mid-commit or between the commit and the save of the file timestamps, semantic manifest and vector index. The first SIGTERM or SIGINT now stops the watcher through its own loop: an indexing run in progress stops at the next file, commits what it did and saves its side files, and files it did not reach are not treated as deleted. A second signal still terminates at once (#176).
- **Indexing runs on the same index no longer collide**: a manual `ecotokens index` next to the watcher failed on tantivy's writer lock, or could keep a stale list of index files and leave the other run's files on disk forever. Runs now wait for each other through a `<index dir>.lock` file taken before the index is opened (#176).
- **Unlisted leftover delete files no longer block commits**: a `<segment>.<opstamp>.del` file missing from the index's managed-file list (power loss, index copied without it) escaped the cleanup above and kept every commit failing with `FileAlreadyExists`. Each run now also removes the delete files the last commit does not reference, and a commit that still fails this way suggests `ecotokens index --reset` (#176).
- **Watcher restart messages in the watch log**: "binary replaced on disk" and "restart failed" are now written with a timestamp on a line of their own, like the other entries. A failed restart is also reported on stderr (the systemd journal), since the watch log is removed when the watcher exits.
- **Chunks left without a vector are now retried**: a chunk whose embedding failed (provider down, partial failure during a model change) stayed BM25-only until its file was edited again or the index was reset, because unchanged files were skipped. The next index run now re-embeds the missing chunks of unchanged files. While the provider is still down, a run stops retrying after 3 failures in a row, so the watcher does not hammer it on every change (#174).
- **Deleted files no longer survive a model change in the BM25 index**: switching `embed_provider` to another model reset the per-file timestamps before deleted files were detected, so a file deleted before the switch stayed searchable for good, until `index --reset`. Deletions are now detected from the previous run's file list (#174).
- **Watchers running a replaced binary**: after `cargo install` or `ecotokens update`, running watchers kept the old code until they were stopped. A background watcher now notices within a minute that its binary was replaced and restarts on the new one in place, keeping its PID, systemd unit and sessions (#173).

### Documentation

- **When not to use ecotokens**: a new README section lists the cases where ecotokens is the wrong tool or should be bypassed (exact raw output, few large outputs, debugging, data-protection needs, unsupported agents, no local binaries) and how to bypass it. `docs/configuration.md` now documents the `exclusions` setting, including that excluded commands are not secret-masked (#82).

## [0.34.0] - 2026-12-11

### Added

- **`ecotokens setup`**: reconfigures an existing installation in the setup assistant. It opens on the current state (installed harnesses, features, models), applies only what changed, and uninstalls ecotokens from a harness that is unticked, announced in the summary first. Confirming without a change or quitting writes nothing; without a terminal it exits with an error. `ecotokens install` is unchanged.
- **Antigravity support**: `ecotokens install --target antigravity` (also part of `--target all` and the setup assistant) covers Antigravity CLI (`agy`), Antigravity 2.0 and Antigravity IDE through the shared `~/.gemini/config/` directory. It adds a `PreToolUse` hook on `run_command` in `hooks.json` (new `ecotokens hook-antigravity` command) and registers the MCP server in `mcp_config.json`. `uninstall --target antigravity` removes both and keeps third-party entries, `doctor` checks them, and `gain` records the savings under the `antigravity` agent. Native file-tool results are not filtered and auto-watch is not available, because Antigravity does not expose the hooks they need.
- **Heartbeat for long-running commands**: while a command wrapped by `ecotokens filter` runs, a one-line status (elapsed time, lines of output, error lines, last line with secrets masked) is written to stderr every `stream_heartbeat_secs` seconds (new setting, default `20`; `0` turns it off). Commands that finish within the interval print nothing extra.

### Changed

- **Live stderr in `ecotokens filter`**: stderr is now forwarded line by line while the command runs, instead of all at once when it ends, so long builds, test runs and pushes no longer look stuck (#89). Secrets are still masked: a line that opens a secret spanning a line break is held back until the secret is complete, and a private key block that never ends is replaced by a redaction notice. stdout is still captured whole and filtered at the end, so the filtered result, the exit code and the metrics are unchanged.
- **Gemini CLI detection in the setup assistant**: Gemini CLI is now detected from `~/.gemini/settings.json` rather than the `~/.gemini` directory, which Antigravity also uses.
- **Auto-watch only watches projects**: a session no longer starts a watcher when it runs in the home directory, in a hidden directory under it (`~/.hermes`, `~/.config`, …) or outside any git repository. A harness such as Hermes that runs its sessions from its own state directory used to leave a watcher re-indexing browser caches and scratch copies non-stop (one wrote about 1 TB in two days). Run `ecotokens watch --path <dir>` to watch such a directory on purpose. With `debug` on, the session start says why a directory was skipped. A watcher an older version started for such a directory is still stopped when its last session ends.
- **Dependencies**: bumped notify 9, ratatui 0.30, reqwest 0.13, rusqlite 0.44, tree-sitter 0.27, rmcp 3, tiktoken-rs 0.12, tantivy 0.27, candle 0.11 and tokenizers 0.23. `hf-hub` is dropped: the embedding model is read straight from the Hugging Face cache (`$HF_HOME/hub` or `~/.cache/huggingface/hub`). `bincode` is dropped: `hnsw_index.bin` keeps the same byte layout, so existing indexes stay readable, and truncated or corrupt files are now rejected before allocating.

### Fixed

- **More private key formats are masked**: a private key block was masked only when `PRIVATE KEY` came after a type word made of capital letters, such as `RSA` or `EC`. Untyped PKCS#8 keys (`-----BEGIN PRIVATE KEY-----`), types with digits (`SSH2 ENCRYPTED PRIVATE KEY`) and PGP keys (`PGP PRIVATE KEY BLOCK`) were left in clear in filtered output, stderr and saved raw outputs. They are now masked; public keys and certificates are still left as is (#162, thanks @jay23606).
- **HTTP clients build without system certificates**: reqwest 0.13 trusts only the system certificate store and failed to build any client when it was empty, as in minimal containers. The bundled Mozilla roots are now added to every client, alongside the system ones.
- **Hugging Face token pattern no longer masks identifiers**: the `hf_` pattern accepted underscores, so long snake_case names such as `hf_cache_lookup_finds_the_main_snapshot` were shown as `[HF_TOKEN]` in command output. It now needs `hf_` followed by 34 or more letters and digits, which still masks real tokens, also when followed by `_suffix`.
- **Caches and dependency trees are never indexed**: indexing, `count_indexable_files` and the watcher now skip `.git`, `node_modules`, `__pycache__`, `.venv`, `venv`, `.cache`, `.mypy_cache`, `.pytest_cache`, `.ruff_cache`, `.tox`, `.next` and `.gradle` at any depth, even outside a git repository where `.gitignore` is not applied. A change inside them no longer triggers a re-index.

### Documentation

- Added `search`, `outline` and `duplicates` screenshots to the README, `docs/code-intelligence.md` and `docs/mcp-server.md`.

## [0.33.0] - 2026-11-20

### Added

- **Setup assistant for `ecotokens install`**: run with no option on a terminal, `install` opens a full-screen, coloured assistant in three steps (harnesses, features, summary). Passing any option (`--target`, `--ai-summary`, …) or running without a terminal keeps the previous behaviour, with `claude` as the default target.
  - **Harnesses**: the seven harnesses as checkboxes, with badges for those detected on the machine or already installed (preselected).
  - **Features**: only those the chosen harnesses support: auto-watch (Claude Code, Qwen, Pi, Hermes), model router and session handoff (Claude Code), plugin activation in `config.yaml` (Hermes), and for every harness Jev judgments with line selection, AI summary, text rewrite and semantic search. Every switch starts from the current state.
  - **Jev API key**: the Jev row shows where `TYPESAFE_API_KEY` comes from (shell or `~/.config/ecotokens/.env`) and lets you type or paste a key, never displayed. It is saved to that `.env` file with mode 600: the content goes to a mode-600 temporary file that replaces the target, so the key is never readable by others, and an existing file with looser rights is tightened to 600. The router and Jev warn while no key is available.
  - **Ollama**: checked before the screen opens (server at `ai_summary_url`, then the `ollama` binary on `PATH`). When it runs with pulled text models, AI summary is proposed on with one of them and `m` cycles through the others. When Ollama is stopped, missing, has no model, or lacks the chosen model, a badge and a warning give the command to run (`ollama serve`, `ollama pull <model>`, or the install link).
  - **Text rewrite**: sets `rewrite_model` (by default the AI summary model) and the automatic rewrite stage of the filter pipeline.
  - **Semantic search**: switches between Candle (local) and Ollama, cycles through the embedding models Ollama has pulled, or turns embeddings off (BM25 only), and reminds that `ecotokens index` must run again after a change. Embedding models are only offered here, never for AI summary or rewrite.
  - **Summary**: shows what turns on, off or changes before anything is written; `q` (or `Esc` on the first step) quits without changing anything.
- **`doctor` lists every harness**: Pi, Hermes, Codex and OpenCode are now checked alongside Claude Code, Gemini and Qwen, so `ecotokens doctor` shows which harnesses ecotokens is installed for. The Hermes line names each profile (`root`, `profiles/<name>`) that still holds the plugin.

### Fixed

- **`uninstall --target hermes` cleans every profile**: the plugin was only removed from the root Hermes home, so a copy left in `~/.hermes/profiles/<name>/plugins/ecotokens` kept starting `ecotokens watch` on each Hermes session. Uninstall now goes through the root home and each profile, deletes the plugin directory and drops `ecotokens` from `plugins.enabled` in each `config.yaml` (other entries, `disabled:` lists and comments are left untouched).
- **`doctor` no longer reports an error for a harness that is simply not installed**: Gemini and Qwen showed `ERROR partial setup detected` when none of the hooks or the MCP entry were present. That state is now reported as `OK not installed`.

## [0.32.0] - 2026-11-17

### Added

- **GDScript support**: Godot `.gd` files are now indexed and watched. `tree-sitter-gdscript` extracts top-level functions (including `static func`), inner classes, `class_name`, enums and signals, so `search`, `outline`, `symbol` and `trace` work on Godot projects. Signals use the new `signal` symbol kind.

### Fixed

- **`.markdown` files are indexed**: the extension was handled by the Markdown extractor but missing from the indexable list, so these files were skipped by `index` and `watch`. The extension lists are now defined once in `src/search/mod.rs` and shared by `index`, `outline` and `watch`.

## [0.31.1] - 2026-11-04

### Fixed

- **Stale delegated router jobs expire**: a delegated router job still unjudged after two days (`PENDING_MAX_AGE_DAYS`) is now marked `expired` in `router_outcomes` instead of piling up in `router outcome --pending` and the session reminders. Its decision, cost and duration stay in the statistics. The new `expired` column is added by the existing outcomes migration, so existing databases are migrated on open. See PR #146.

## [0.31.0] - 2026-10-20

### Added

- **Policy-based model router**: the router now answers six questions in the same single Jev request (`size`, `needs_conversation`, plus the new `nature`, `risk`, `ambiguity` and `verifiability`) and applies an ordered list of rules to the resulting task card. Eight default rules ship in the binary (policy `2026.1`); with no custom rules and no sensitive, design or research trait the route is exactly the size-only route of the previous release. An unreliable `risk` raises the size-only route by one tier; an unreliable `nature` only disables the rules that need it.
- **`ecotokens router rules [--json]`** lists the rules in evaluation order with their source (`user` or `default`) and the reason an invalid rule was dropped. Custom rules go in `~/.config/ecotokens/router_rules.toml` and are evaluated first; each rule is validated on its own and the policy version becomes `2026.1+u<hash>`.
- **Private locations and strict mode**: `ecotokens router private add|remove|list|check`, `ecotokens router allow add|remove|list` and `ecotokens router strict on|off|status` (all with `--json`). A private folder, a subfolder, a symlink into it, another worktree of the repository, an unresolvable working directory or an unreadable settings file never reaches Jev, the statistics or the network; the database keeps only a timestamp and the kind. Nothing is written inside a project.
- **Two read-only helpers**: `router-analyst` (options, trade-offs, sourced research) and `router-reviewer` (verdict from the diff and test output). Their read-only status comes from an explicit `tools` allowlist in the agent file. `ecotokens router on` now writes six agents.
- **Stopping a loop**: every helper file carries the standing rules (stop after `router_max_attempts` attempts, environment failures are not reasoning failures, ask on contradictory criteria, never raise permissions). `ecotokens router dossier [--json]` writes a masked six-item handoff dossier (goal, constraints, the real `git diff HEAD`, commands, exact errors, discarded hypotheses).
- **Review and approval** lines in the injected guidance, driven by the matched rule (`review = required|suggested`, `approval = irreversible`).
- **Outcomes**: `ecotokens router outcome [ID] [--pending] [--success yes|no] [--correction none|minor|major] [--regressions N]`. Cost, tokens, helper time and the number of helper runs are measured at `SessionEnd` from the session transcript; the judgment is manual. A `SessionStart` line reminds of unjudged jobs once. New hook entry point `ecotokens hook-router-session start|end`, installed by `router on`.
- **Helper tokens and cost per tier**: `ecotokens router status` now splits the measured tokens into input and output (`avg in→out`) and adds a `usage (totals)` table with the total input tokens, output tokens and cost of each route, `measured N/M` (how many delegated jobs were measured; unmeasured jobs never count as zero) and a `total` line. `router status --json` gains, per route and per category, `measured`, `priced`, `tokens_in`, `tokens_out`, `cost_usd`, `avg_tokens_in` and `avg_tokens_out`, plus top-level `totals` and `prices` objects; existing keys are unchanged. Tokens are measured from the transcript; the cost is those tokens times the price you configured, and no saving against a bigger model is computed.
- **Per-tier helper prices**: `ecotokens router price --tier tiny|everyday|large|hardest [--input X] [--output Y] [--clear]` sets, shows or clears the price of one tier (new setting `router_tier_prices`, unset by default: no price is built in). Each helper run is priced at its tier (the analyst and the reviewer on `large`); a part left unset falls back to the global `ecotokens gain price`. `router price` without `--tier` still sets the Jev price. Costs already stored are not recomputed.
- **New settings**: `router_private`, `router_allowed`, `router_strict`, `router_max_attempts`, `router_card_min_confidence`, `router_ambiguity_min_prob`, `router_verifiable_min_prob`.

- **`ecotokens clear --scrub-secrets [--dry-run] [--yes]`** masks the secrets that versions before the stored-data masking fix left in clear in `metrics.db` (`command`, `git_root`, `content_before`, `content_after`), updating only the values that change in one transaction. With `secure_delete` on, then `wal_checkpoint(TRUNCATE)`, `VACUUM` and a second checkpoint, the old bytes are removed from `metrics.db` and `metrics.db-wal`, including those left by earlier `clear` runs. `--dry-run` reports the rows and columns that would change and writes nothing. It asks for confirmation and refuses without a terminal unless `--yes` is given; there is deliberately no backup option. A busy database fails with a clear error instead of hanging. Copies outside ecotokens (backups, snapshots) and a legacy `metrics.jsonl.migrated` file are not touched; the latter is pointed out.

- **`ecotokens config --rewrite-model <MODEL>`** sets the model used by `ecotokens rewrite`, the `ecotokens_rewrite` MCP tool and the rewrite pipeline stage, without editing `config.json` by hand. An empty value resets it. `ecotokens config` now prints the `rewrite_model` line.
- **Savings per Claude Code subagent**: the hooks now read `session_id`, `agent_id` and `agent_type` from the Claude Code hook input and store them (plain identifiers only, otherwise empty) in three new nullable columns of the metrics store, added in place to existing databases. `ecotokens gain --json` gains a `by_subagent` object (one bucket per subagent type plus `[main]` for everything else; the buckets add up to the totals), the plain-text `gain` output a `By subagent` section and the TUI a `Subagents:` figure. `by_agent` is unchanged. Inside a subagent, the Bash rewrite passes `--agent-type` / `--agent-id` to `ecotokens filter`; main-session commands are rewritten as before. MCP tool calls are still not recorded in the metrics.

### Changed

- **Embedding model fallback**: an Ollama embedding provider configured without a model (`ecotokens config --embed-provider ollama` without `--embed-model`, or an `ollama` provider without `model` in `config.json`) now falls back to the built-in Candle provider with all-MiniLM-L6-v2, instead of `qwen3-embedding:latest`; `config` prints a warning. Every default embedding model is now Candle's all-MiniLM-L6-v2. A model set explicitly is unchanged. The default lives in `DEFAULT_CANDLE_EMBED_MODEL`.
- **Default local model**: when neither `ai_summary_model` nor `rewrite_model` is set, AI summaries and `rewrite` now fall back to `llama3.2:latest` instead of `llama3.2:3b`, so the default matches the tag `ollama pull llama3.2` installs. A model set explicitly keeps being used as is. The fallback lives in one constant, `DEFAULT_LOCAL_MODEL`.
- **`router status --json`** gains the additive keys `private_skipped`, `not_allowed_skipped`, `private_locations`, `allowed_locations`, `strict`, `session_hooks_installed`, `policy_version`, `by_route`, `by_category`, `by_policy` and `outcomes`; `summary` gains `by_policy`. Existing keys keep their meaning. `router status` counts `private`, `not_allowed` and `no_route` decisions separately, and rows written before this release show as the `legacy-size` policy.
- **`router try --json`** gains `message_index`, `card` (with the reliability of each answer), `rule`, `rule_source`, `route`, `raised` and `policy_version`; `agent` now names the routed helper. In a private or not-allowed folder it reports the gate and asks nobody.
- **`router.db`** gains ten nullable columns on `router_decisions` and a `router_outcomes` table, migrated additively on first use (tolerant of concurrent first opens). Older binaries keep working.
- **`ecotokens doctor`** reports the helper agents, the session hooks, the custom rules file and the location counts of the router.
- **Version**: bumped the crate to `0.31.0`.

### Fixed

- **Secrets on the command line stored in clear in `metrics.db`**: the output of a command was masked, but the command line itself (`ecotokens filter -- echo AKIA…`, `filter-output --command`, the Codex post-hook command, the auto-rewrite row) and, for post-hook rows, the file path, working directory and outline were written as given, then shown by `ecotokens gain`. The metrics store now masks the `command`, `git_root`, `content_before` and `content_after` columns just before every insert, and the `--debug` line of `filter` / `filter-output` masks the command. Rows already stored by earlier versions are not rewritten.
- **Large chunks left without a vector (Ollama)**: embeddings now go through `/api/embed` with `truncate: true`, so a chunk longer than the model's context is cut instead of rejected (the legacy `/api/embeddings` answered HTTP 500 "exceeds the available context size" and the chunk was silently indexed without a vector). Ollama older than 0.1.26, which has no `/api/embed`, still falls back to `/api/embeddings`.
- **Embedding failures visible in the watch log**: a re-indexation that could not embed some chunks is now reported as `re-indexed (N chunks without vector)` and written to the watch log even when `debug` is off, as errors are. `IndexStats` gains `embed_failed_count`.
- **Watch logs no longer grow without bound**: "ignored" events (every file touched under `target/` or `.git/`, 99.6% of a 177 MB log) are no longer written, and a watch log over 10 MiB is rotated to `<name>.log.1`. An existing oversized log is rotated on its next write. The "ignored" count is still shown in the watch TUI.
- **Tests no longer write to the real config directory**: the test helpers point `XDG_CONFIG_HOME` at a throwaway directory, so spawned binaries stop leaving their config, metrics, debug log and index entries in `~/.config/ecotokens`.

## [0.30.1] - 2026-10-16

### Fixed

- **Secrets on stderr** (#127): `ecotokens filter` now masks the stderr of the command it runs before forwarding it, as it already did for stdout. A secret a command printed on stderr (a verbose `curl -v`, an auth error, a debug log) used to reach the model in clear, under every hook and plugin.
- **Nested filter wrappers** (#124): the PreToolUse hook, the OpenCode plugin and the Pi extension no longer wrap a command that is already an `ecotokens filter … -- bash -c '…'` wrapper into another one. Models copy their already-wrapped calls out of the transcript, which grew chains of up to 9 layers with exponentially escaped quotes. Every exact wrapper layer is now peeled back to the original command, which is wrapped exactly once. A layer that cannot be peeled without changing what runs (a trailing `&& …`, a `$(…)` in double quotes, tokens split by a newline, a quoted option value glued to the next word, a NBSP or CR glued to the quoted command) is wrapped whole, so its output still goes through masking. A layer `ecotokens filter` itself would reject (a repeated `--agent`/`--cwd`, a missing, empty or `-`-prefixed value, a value bash would expand such as `{x,y}` or `f*`) is not peeled either, so its inner command does not run where the original never would have. A bare `bash -c '…'` layer (as the hooks emit for an excluded or bare call) is peeled the same way, so resubmitting it is stable too.
- **Exclusions inside wrappers**: in the Claude Code, Codex, Gemini and Qwen hooks, an excluded command resubmitted inside wrappers now runs unfiltered under `bash -c '…'`, as the exclusion asks, instead of running the wrapped original. Resubmitting that `bash -c '…'` rewrite keeps it excluded instead of wrapping and filtering it.
- **Trailing bytes kept**: the hooks and the plugins no longer trim the command they wrap, so a trailing `\` + newline (a line continuation) or `\ ` runs as written.
- **Empty working directory**: the hooks and the plugins no longer emit `--cwd ''` (or a `-`-prefixed value) when the agent reports an empty working directory. `ecotokens filter` rejected that wrapper and the peel could not undo it, so every resubmission grew a new layer and the command never ran.
- **Unicode spaces**: the hooks and the plugins only treat a space or a tab as the separator after `ecotokens`, as bash does, so the Rust hook and the TypeScript plugins agree on commands containing U+0085 or U+FEFF.
- **Pi extension quoting**: the wrapped command is quoted for the shell with single quotes instead of `JSON.stringify`, which let `$` and backticks expand.

### Changed

- **Bare `ecotokens` calls**: a simple `ecotokens filter`, `filter-output`, `show` or `gain` call (no operator, substitution or newline) now runs bare instead of under another `ecotokens filter` (still under `bash -c '…'` when it was peeled out of wrappers, so the caller's shell options and aliases do not apply to it), in the Claude Code, Codex, Gemini and Qwen hooks as in the plugins. Every other subcommand — notably `search` and `symbol`, which print indexed source without masking it — is wrapped as before; the OpenCode plugin now wraps them too, where it used to run every command starting with `ecotokens` bare.
- **Version**: bumped the crate to `0.30.1`.

## [0.30.0] - 2026-10-06

### Added

- **Handoff cleanup of consumed files**: new setting `handoff_consumed_retention_hours` (default `48`) deletes a consumed handoff that long after it was injected, instead of keeping it for the full `handoff_retention_days`; new flag `ecotokens handoff clean --consumed` removes every consumed handoff at once. `handoff status --json` gains the additive key `consumed_retention_hours`.
- **Per-project Jev and gain views**: `ecotokens jev --project <PATH>` and `ecotokens gain --project <PATH>` keep only the calls and interceptions of one project, in `--json`, plain and interactive output alike (switching between the two screens keeps the filter). A directory inside a repository stands for its git root. Jev calls now record their project (the git root of the session's working directory, as `git_root` does for interceptions) in a new `project` column of `jev_calls`, added automatically to existing databases; calls recorded before this version have no project and are left out of a filtered view.

### Changed

- **Handoff retention**: consumed handoffs are now deleted 48 hours after they were consumed instead of 30 days after they were written; pending handoffs and session records keep the 30-day retention.
- **Version**: bumped the crate to `0.30.0`.

## [0.29.0] - 2026-10-04

### Added

- **Session handoff** (Claude Code): `/handoff` saves the objective, problem, key files, failed attempts and next steps of a session in a short Markdown file; after `/clear` or a compaction a `SessionStart` hook loads it back. New commands `ecotokens handoff on|off|status|write|set|list|load|clean` and hook `ecotokens hook-handoff`, new settings `handoff_enabled`, `handoff_max_chars`, `handoff_stale_hours`, `handoff_retention_days` and `handoff_inject_startup`, new `ecotokens doctor` check. All JSON output is new and additive; no existing schema changes. See [docs/handoff.md](docs/handoff.md).

### Changed

- **Faster secret masking**: the GCP API key, GitHub fine-grained token, GitLab token and PyPI token patterns are now ASCII-only (`(?-u)`). They made the first call to the masking function take about 95 ms, because the regex crate compiles a Unicode `\w{n}` very slowly; it now takes under 2 ms, for every command and hook that masks. Real tokens of these services are ASCII and are masked as before; text made only of non-ASCII look-alike letters is no longer treated as a credential.
- **Handoff id list**: when `ecotokens handoff load` finds no pending handoff, or an unknown id, it now lists the saved handoffs on several lines with their age, status and objective.
- **Version**: bumped the crate to `0.29.0`.

## [0.28.0] - 2026-10-02

### Added

- **OpenCode plugin support** (#116).
- **Raw output recovery**: `ecotokens show <id>` prints the full unfiltered output of a filtered command (#119).

### Fixed

- **Hermes install**: the Hermes CLI call is now bounded by a timeout and the hermes tests are hermetic (#120).

### Changed

- **Docs**: the README is split into focused documents (#121).
- **Router model labels**: the helper agents' model labels no longer carry a version number (`Claude Haiku`, `Claude Sonnet`, `Claude Opus`, `Claude Fable`), so they stay accurate when an alias moves to a newer model. Re-run `ecotokens router on` to refresh installed agents.
- **Version**: bumped the crate to `0.28.0`.

## [0.27.1] - 2026-10-01

### Added

- **`ecotokens jev` router hook warning**: the Jev usage view header now shows a red `router hook missing: run \`ecotokens router on\`` notice when the model router is enabled but its `UserPromptSubmit` hook is not installed (in that state the router never runs).

### Changed

- **Version**: bumped the crate to `0.27.1`.

## [0.27.0] - 2026-09-23

### Added

- **Model router for Claude Code (optional, off by default)**: `ecotokens router on|off|status|try|price`. A new `UserPromptSubmit` hook (`ecotokens hook-prompt`) asks Jev to size each Claude Code message (tiny / everyday / large / hardest) and whether it is a follow-up that only makes sense in the conversation, in one request. When the size confidence is at least `router_min_confidence` (0.6), the main session is told to hand the job to one of four helper agents written to `~/.claude/agents/` (`router-tiny` → haiku, `router-everyday` → sonnet, `router-large` → opus, `router-hardest` → fable). Each helper ends its reply with a line naming its model.
  - Fail-open: when the router is off, has no key, gets a slash or `!` command, hits an error, or is past its `router_timeout_ms` (default 800 ms), the hook prints nothing. Timeouts and transport failures write an on-disk marker that pauses Jev calls for 5 minutes. Claude Code's hook `timeout` follows the setting.
  - `router status` shows messages per size and per decision, Jev requests, input/output tokens, average latency, and a cost estimate once `jev_usd_per_mtok_input/output` are set with `router price`. Decisions are logged in `~/.config/ecotokens/router.db`, and message text is never stored.
  - Only agent files carrying the ecotokens marker are written or removed. `ecotokens uninstall` also removes the hook and the helpers. `ecotokens doctor` gains a **Router** line.
  - The Jev client now reads `usage.input_tokens/output_tokens` (`Judge::ask_with_usage`, `client::parse_usage`).
- **Jev judgments (optional, off by default)**: TypeSafe's Jev model can replace fragile heuristics with fast typed judgments. Every use falls back to the existing heuristic when Jev is disabled, unconfigured, unreachable, times out, errors, or omits an answer.
  - Rewrite gate: one Choice request classifies prose / code / stack trace / structured data / mixed and, for `translate`, detects the source language. It replaces the regex/ratio classifier and stopword language detection. Exact signals (JSON, diffs, Python tracebacks, Rust panics) never reach Jev.
  - Rewrite output verification: Nouls check faithfulness and target language, and detect first/last-line model commentary in any language. A failed check falls back to the original text. The structural truncation and sentinel checks always run.
  - Generic filter line selection (`jev_line_select_enabled`, separate opt-in): keeps the error-bearing lines that plain head+tail truncation would drop.
  - Privacy: every string sent is masked with the existing secret patterns and capped at `jev_max_input_chars`. The API key is read only from `TYPESAFE_API_KEY`. `jev_url` must use https.
  - Process-wide circuit breaker with a single stderr warning after the first transport failure.
  - `ecotokens doctor` reports whether Jev is active. It never prints the key and makes no network call.
  - New `jev` Cargo feature (in `default`) and 11 additive `jev_*` configuration keys, all with `#[serde(default)]`. No new crates.
  - `ecotokens config --jev true|false` and `--jev-line-select true|false` toggle `jev_enabled` and `jev_line_select_enabled` without editing `config.json`.
- **`ecotokens jev` — detailed Jev usage view**: a TUI (also `--json`, and plain text when not a terminal; `--period all|today|week|month`) showing calls, success and heuristic-fallback rates, average and p95 latency, tokens, cost estimate, calls by purpose (`filter_lines`, `classify`, `code_gate`, `verify`, `router`), failures by kind/HTTP status, a calls-over-time sparkline and the recent call log. Press `v` in `ecotokens gain` to open it.
  - Every request to the Jev service (filter, rewrite, router) is now logged as one row in the `jev_calls` table of `~/.config/ecotokens/router.db` (purpose, outcome, latency, tokens; never the content). `ECOTOKENS_JEV_DB` overrides the file. Test doubles do not write to it.
- **`~/.config/ecotokens/.env`**: optional `KEY=VALUE` file loaded into the process environment at startup (comments, `export`, and quoted values supported). Variables already set in the real environment win.
- **`ecotokens doctor` auto-watch check**: warns when `auto_watch` is enabled but the Claude Code session hooks are missing (in that state `SessionStart` never fires and the watcher silently never starts).
- **Shell completion post-install / post-uninstall steps**: `ecotokens install` now installs or refreshes the completion script for the shell in `$SHELL` (bash: `$XDG_DATA_HOME/bash-completion/completions/ecotokens`, zsh: `$XDG_DATA_HOME/zsh/site-functions/_ecotokens`, fish: `$XDG_CONFIG_HOME/fish/completions/ecotokens.fish`); `ecotokens uninstall` removes ecotokens completion scripts for all three shells. Idempotent, leaves non-ecotokens files untouched, and failures only warn.


### Changed

- **Version**: bumped the crate to `0.27.0`.
- **`ecotokens config --embed-provider`**: the value is now validated at parse time (`candle`, `ollama`, or `none`) and offered by shell completion, instead of accepting any string.
- **Dependencies**: refreshed `Cargo.lock` (about 200 crates updated, including `rmcp` 1.5 → 1.8, `clap` 4.6.1 → 4.6.7 and `tokio` 1.52 → 1.53). No new direct dependencies.
- **Debug log** (`debuglog = true`): string fields are now truncated to 4000 characters (`… [truncated N chars]`), so a single large filtered output can no longer bloat `debug.log`.
- **BREAKING: cost calculation no longer uses a model price list.** The built-in model catalog, `ecotokens config --model`, `ecotokens gain --model`, the `default_model` setting and `~/.config/ecotokens/pricing.json` are removed (old keys in `config.json` are ignored). Enter the price yourself with `ecotokens gain price --input X --output Y` (USD per million tokens). Without a price, `gain` shows cost avoided as `n/a` and `gain --json` reports `cost_avoided_usd: null`. `model_ref` is dropped from `gain --json`.
- `ecotokens router price` (and `gain price`) now reject negative, NaN and infinite values.
- **Shell completion**: `ecotokens rewrite --mode` now completes `paraphrase`, `tone`, `reading-level` and `translate` and lists them in `--help`. The values are only advertised, not enforced by clap, so an unknown mode still exits with code 1 (not clap's 2) as the CLI contract requires.
- **`--json` help text**: every `--json` flag now has a description (`Output as JSON`) in `--help` and in generated completion scripts.

### Fixed

- **Debug log self-pollution**: events whose data references `ecotokens/debug.log` are no longer logged, so reading the log through ecotokens no longer makes it grow.
- **Auto-watch after reinstall**: `ecotokens uninstall` removes the Claude Code session hooks, but `ecotokens install` did not restore them, so auto-watch stayed enabled yet never started. `install` now reinstalls the session hooks whenever `auto_watch` is enabled.
- **`ecotokens jev` recent calls**: router calls the main session kept are now labelled `-> self (unsure)` or `-> self (followup)` instead of being left blank; only delegated calls showed a target before.

### Documentation

- Added `docs/test-audit.md` and `docs/test-audit.csv`: a per-function inventory of the test suite (execution status, assessment, first assertion).
- Added `docs/TUI.md`: reference for the terminal views (gain, jev, game, outline, trace, watch) with launch commands, layouts, keybindings and empty-data behavior.

## [0.26.0] - 2026-08-16

### Added

- **Local text rewrite**: `ecotokens rewrite` paraphrases, retones, adjusts reading level, or translates prose using your already-configured local model, entirely on-machine. Available identically from the CLI (`--mode`, `--to`, `--file`, `--model`, `--json`), as the `ecotokens_rewrite` MCP tool, and — opt-in only — as an automatic pipeline stage.
  - Fenced code, inline code, URLs, emails, numbers, and dates are preserved byte-identically via sentinel extract/restore; code-shaped input is refused rather than transformed.
  - Fails open on every model failure (unreachable, timeout, empty/truncated/corrupted response): the original input is emitted unchanged and the command still exits `0`.
  - Long documents are split on structure-aware boundaries (paragraph → sentence → whitespace; fenced code, tables, and list groups are never split) and reassembled; any chunk failure falls back to the whole, untouched document rather than emitting a partial mix.
  - Optional masked-diff audit trail (`--save-diff`/`--no-save-diff`/`rewrite_save_diff`) — existing secret-masking rules are applied to both sides before diffing, diffs are written `0600`, and old diffs are pruned to a configurable retention count.
  - Optional automatic pipeline stage (`rewrite_auto_enabled`, off by default): rewrites qualifying prose flowing through the normal interception pipeline, gated by content classification (only prose — never code, stack traces, diffs, or structured data), a minimum token threshold, and secret-content exclusion, with its own stricter timeout and a once-per-session (not per-interception) unreachable-model warning.
  - 13 new additive `rewrite_*` configuration keys, all with `#[serde(default)]` — existing config files load unchanged.
  - New `rewrite` Cargo feature, enabled in `default`.
- **Metrics**: new `FilterMode::Rewritten` interception mode. Local (`Cli`/`Mcp` origin) rewrites are recorded but excluded from savings aggregation — this feature transforms text rather than compressing it. Automatic-pipeline rewrites, which do add a real token cost, are surfaced separately as `rewrite_overhead_tokens` in `ecotokens gain` and `ecotokens gain --json`, never hidden inside the ordinary savings figures. MCP-originated rows use a new `mcp` hook type.

### Changed

- **Version**: bumped the crate to `0.26.0`.
- **Configuration validation**: `config.json` is now validated at load time and every violation is reported as a single stderr warning (previously `validate()` was never called). New checks: `rewrite_url` must point to localhost, `rewrite_truncation_ratio` must be in `(0.0, 1.0)`, and `rewrite_auto_enabled` requires `rewrite_auto_mode` (plus `rewrite_auto_target` for modes that need one).

## [0.25.2] - 2026-07-29

### Changed

- **Model catalog**: refreshed the built-in Anthropic, OpenAI, and Google models and their pricing; added `claude-fable-5`, replaced the GPT entries with the `gpt-5.6` family, and updated the Gemini 3 models.
- **Default model**: changed the model used for cost calculations from `claude-sonnet-4-6` to `claude-sonnet-5`.
- **Version**: bumped the crate to `0.25.2`.

### Fixed

- **Project-scoped duplicate detection**: `ecotokens_duplicates` now excludes symbols from unrelated repositories stored in the shared index and only reports duplicate groups from the caller's current project.

## [0.25.1] - 2026-07-29

Follow-up to the 0.25.0 review: a second full-codebase pass that found the native-tool masking gap left open by the previous round. All fixes ship with `cargo fmt`, `cargo clippy -- -D warnings`, and the full test suite green.

### Security

- **Native tool masking**: `Read`/`Grep`/`Glob` results reached the model and the metrics store completely unmasked — unlike the Bash path, no code path applied `masking::mask` to them. A `Read` of a `.env`/`.pem` file, or a `grep` matching a credential line, leaked verbatim into both the injected context and the persisted `content_before`. Masking now runs at the post-hook dispatcher, the single choke point for those tools (and, for Gemini, whose `deny` + `reason` replaces the tool result outright, this keeps the secret out of the model's context entirely).
- **MCP path traversal**: `ecotokens_outline` built a path straight from client input with no containment check, so `{"path": "/etc"}` or `../../../../.ssh` returned file contents from outside the indexed project. Paths are now canonicalized (resolving `..` *and* symlinks) and rejected unless they sit under the project root, matching the scoping `ecotokens_search` already applied.
- **Debug log**: logged hook payloads are masked per JSON string (masking the serialized line would let `[^\s\n]+` patterns run past a closing quote and corrupt neighbouring fields), and the file is created `0600` — a pre-existing world-readable log is tightened on next write.
- **Codex stderr**: `codex_bash_output_text` read only `output`/`stdout`, so a secret surfacing solely on stderr never entered `run_filter_pipeline_with_cwd` — the only place masking runs for that agent — and was never redacted.
- **Debug tracing**: `--debug` printed the original command to stderr before any masking; both the original and the rewritten form (which embeds it shell-quoted) are now masked, closing the one path where a secret passed as a literal argument could leak.

### Fixed

- **Search crash on `top_k=0`**: tantivy's `TopDocs::with_limit` asserts `limit >= 1`, so `--top_k 0` (or an MCP client sending `top_k: 0`) panicked and took down the whole process, including the long-lived MCP server. Returns an empty result set instead, which is what the final truncation produced anyway.
- **Game crash on short terminals**: `group_bounds()` returned the raw playfield when no formation enemy was alive, and `field()` has zero height on a terminal two rows tall — `spawn_snake`'s modulo then divided by zero. Both extents are now clamped to the same minimum the computed branch already guaranteed.
- **`ecotokens clear` data loss**: pruning read every row, filtered in memory, then replaced the whole table — so any interception appended by a concurrent session between the read and the write (a window spanning the interactive confirmation prompt) was silently destroyed. Rows are now deleted by primary key via `delete_ids`, leaving concurrently written rows untouched.

### Changed

- **Semantic search (HNSW)**: the 0.25.0 `OnceLock` only helped a *reused* index instance, but `search_index()` reloaded from disk on every call — so the MCP server, which handles one call per request, still deserialized the vector file and rebuilt the graph on every single query. Indices are now cached per process, keyed on index directory and invalidated on the mtime of `hnsw_index.bin`.
- **Docs**: `README.md` and `docs/hook-filter-metrics-flow.md` now state that excluding a command opts out of secret masking as well as filtering (ecotokens never sees that output, so it cannot mask it), and that exclusions match by prefix.
- **Version**: bumped the crate to `0.25.1`.

## [0.25.0] - 2026-07-11

Broad code-review hardening pass across the codebase. All fixes ship with `cargo fmt`, `cargo clippy -- -D warnings`, and the full test suite green.

### Added

- **`ecotokens game`**: a Space Invaders mini-game where every filtered command spawns an enemy whose strength scales with the tokens it saved. Commands present at startup form the classic marching formation; commands filtered live while the game runs spawn as free-roaming snakes.

### Security

- **Secret masking**: fixed five broken patterns in `src/masking/patterns.rs` that let real secrets leak through unmasked — AWS access keys now use `[A-Z0-9]{16}` (was base32 `[A-Z2-7]`), Anthropic API keys drop the unstable `AA` suffix anchor, HuggingFace tokens accept variable length (`{34,}`), Bearer tokens keep `=` mid-token, and `.env` matching allows spaces around `=`. Added word boundaries to the Twilio pattern and relaxed the Azure AD client-secret 4th-character constraint to cut false negatives/positives.
- **Self-update**: `ecotokens update` now passes a version reconstructed from parsed integers to `cargo install --version`, so a spoofed GitHub API response cannot inject arguments.
- **Watcher teardown**: `session-end` verifies a stored watcher PID still belongs to an ecotokens process (via `/proc/<pid>/cmdline`, `ps` fallback) before sending `SIGTERM`, avoiding killing a recycled PID.
- **Model cache**: `CandleProvider` sanitizes user-supplied model IDs into a single safe path component (neutralizing `..` and other path-unsafe characters) before building the cache directory.

### Fixed

- **Semantic search (HNSW)**: the ANN graph is now built once per index instance (cached in a `OnceLock`) instead of being rebuilt on every `search()` call, and a dimension guard rejects heterogeneous/zero-length vectors instead of feeding them to `DistCosine`.
- **`outline` traversal**: directory walking now uses the `ignore` crate, so it no longer follows symlink cycles into a stack overflow and respects `.gitignore` (no more descending into `node_modules`, `.git`, build artifacts).
- **`trace` line numbers**: `find_callers`/`find_callees` report real file line numbers (offset by the symbol's start line) instead of a 0-based index into comment-stripped source; added an identifier-boundary check so short symbol names (`f`, `get`) no longer produce false-positive matches.
- **Duplicate detection**: union-find uses iterative path compression plus union-by-size (no stack overflow on large inputs), and a length-based pre-filter skips pairs that provably cannot reach the similarity threshold.
- **Crash safety**: `tokens/counter.rs` falls back to the character heuristic instead of `expect()`-panicking (and poisoning the static) when the exact tokenizer fails to load; `tui/gain.rs` no longer panics on zero-width columns or multi-byte path truncation.
- **Command filters**: corrected several dispatch/parsing bugs — `docker run psql-image` is no longer misrouted to the `ps` filter (exact-token matching), `cargo +nightly build` and absolute-path invocations are recognized, `gh pr list` reads `STATE` from the correct column, cargo-test failure sections reset between suites, and false-positive markers were tightened for cpp (`linking`), go subtests, vitest (`×`), and curl progress lines. Git status now surfaces merge-conflict/`typechange` entries; `diff` keeps git headers; markdown ToC skips headings inside fenced code blocks; `ls -l` symlink lines filter by entry name.
- **Hooks**: removed the permanently-dead symbol-enrichment path in the grep post-hook; `read` handler falls back to the target file's directory when the working directory was deleted; consistent newline framing on passthrough output.
- **Session store**: `cleanup_dead` keeps entries with live sessions during the `increment → register_watcher` window, and `is_pid_running` treats Linux zombie processes as not running.
- **Config integrity**: `install` refuses to overwrite settings files that contain invalid JSON (instead of silently replacing them with `{}`); `atomic_write` uses a per-process counter to guarantee unique temp names; `debug.log` rotates at 10 MB.
- **Metrics**: post-hook agent→hook-type mapping records dedicated `Gemini`/`Qwen`/`Codex` PostToolUse variants; date-bounded reports exclude items with unparseable timestamps; SQLite connections set `busy_timeout` for multi-process contention; `by_family` aggregation uses a stable `CommandFamily::as_str()` key.
- **Atomic writes**: the search module (`hnsw`, `index`, `embed`) now uses `atomic_write` for all index metadata files.

### Changed

- **MCP server**: settings are cached at construction instead of reloaded from disk on every tool call; numeric parameter deserialization uses `TryFrom` so out-of-range values error instead of silently truncating on 32-bit targets.
- **Embeddings**: L2 normalization clamps the norm away from zero to prevent NaN vectors from entering the index; the Ollama embedding client is reused per thread.
- **Watcher**: a debounce batch triggers at most one project reindex (instead of one per changed file), and log timestamps now include the date.
- **`.env`/legacy config**: only legacy externally-tagged embed providers migrate to Candle at load time — an explicit `"type": "none"` is preserved.
- **Version**: bumped the crate to `0.25.0`.

## [0.24.1] - 2026-06-29

### Changed

- **CLI completion**: refactored `Period` enum to derive `clap::ValueEnum` and `Default`, enabling shell completion support for the `--period` option (values: `all`, `today`, `week`, `month`).
- **Version**: bumped the crate to `0.24.1`.

## [0.24.0] - 2026-06-18

### Added

- **Semantic manifest**: added `semantic_manifest.json` to track `{mtime, chunk_ids[]}` per file, enabling exact pruning of orphaned HNSW vectors during incremental reindexing. Includes one-time bootstrap for existing indexes without a manifest.

### Changed

- **Model pricing**: updated pricing for `gpt-5.5` ($2.50→$5.00 input, $10.00→$30.00 output), `gemini-2.5-flash` ($0.10→$0.30 / $0.40→$2.50), `gemini-3-flash-preview` ($0.10→$0.50 / $0.40→$3.00), and `mistral-medium-3.5` ($0.50→$1.50 / $1.50→$7.50); `docs/models.md` resynced with the 12 models currently defined.

### Fixed

- **User config**: added `atomic_write()` (temp file + rename) in `src/config/mod.rs` and switched `settings.rs`, `session_store.rs`, and `install.rs` to use it, preventing config file truncation on crash mid-write.

## [0.23.1] - 2026-06-19

### Added

- **Semantic index**: added `semantic_manifest.json` to precisely track `chunk_ids` per file and remove orphaned HNSW vectors during incremental reindexing.

### Changed

- **Version**: bumped the crate to `0.23.1`.
- **Model pricing**: updated pricing for `gpt-5.5`, `gemini-2.5-flash`, `gemini-3-flash-preview`, and `mistral-medium-3.5`; `docs/models.md` is resynced with the models actually defined.
- **Watcher / indexing**: `watch_directory` now receives `EmbedProvider` explicitly and delegates to `index_directory` through `IndexOptions`, removing ad hoc schema and symbol writes.
- **Install / uninstall**: normalized CLI output per target with grouped sections (`Install ...`, `Uninstall ...`) and aligned `ok`, `removed`, `skip`, and `note` rows.
- **Documentation**: the README now shows the grouped output from `ecotokens install` and `ecotokens uninstall`.

### Fixed

- **User config**: replaced non-atomic `fs::write` calls with `atomic_write` in settings, the session store, and installation code to avoid truncating config files if the process stops during a write.
- **Codex PostToolUse**: the bash post-hook now accepts Codex responses as direct JSON strings while preserving compatibility with legacy object fields `output` and `stdout`.

## [0.23.0] - 2026-06-15

### Added

- **Ollama embedding provider**: new `ollama` provider for semantic search that delegates embedding computation to a local or remote Ollama instance via `POST /api/embeddings`; compatible with all Ollama models including `qwen3-embedding:latest` (2560 dim), `nomic-embed-text`, etc.
  - `ecotokens config --embed-provider ollama` enables the provider with the default model `qwen3-embedding:latest`
  - `ecotokens config --embed-url URL` configures the base URL (default: `http://localhost:11434`)
  - `ecotokens config --embed-model MODEL` changes the model without changing the provider
  - Vectors returned by Ollama are L2-normalized automatically (Ollama does not normalize)
  - Silent failure if Ollama is unreachable -> BM25 fallback, consistent with the Candle provider
  - Provider or vector-dimension changes -> automatic HNSW index rebuild (existing behavior, now functional for Ollama)
- **`--embed-url`**: new CLI flag on `ecotokens config` to configure the Ollama provider URL

## [0.22.0] - 2026-06-15

### Added

- **`ecotokens doctor`**: new diagnostic command that checks the local setup without mutating any file — reports PATH availability, config readability, hook and MCP registration status for Claude Code, Gemini CLI and Qwen Code, and metrics database reachability; human-readable output by default, machine-readable with `--json` (closes #84, co-authored by @Chris79OG)
  - No hooks at all (`pre=false, post=false`) is classified as `Error`; partial hook presence as `Warning`
  - Gracefully handles a missing home directory for each agent path

### Fixed

- **Codex plugin manifest**: `shortDescription` and `longDescription` in `CODEX_PLUGIN_MANIFEST` incorrectly claimed a `SessionStart` hook was installed — corrected to reflect actual behaviour (PreToolUse/PostToolUse only); the auto-watch comment and user-facing message now accurately state that Codex has no `SessionEnd` equivalent, so the start/stop cycle cannot be completed (closes #97)

## [0.21.0] - 2026-05-29

### Added

- **Codex support**: `ecotokens install --target codex` installs a plugin in `~/.codex/plugins/ecotokens/` and registers the MCP server in `~/.codex/config.toml` under `[mcp_servers.ecotokens]` — Codex joins Claude Code, Gemini CLI, and Qwen Code with an automatically configured MCP server (auto-watch hook not implemented yet)
- **Hermes Agent support**: generated Python plugin in `~/.hermes/plugins/ecotokens/` via `ecotokens install --target hermes` — intercepts the `transform_terminal_output` and `transform_tool_result` hooks and calls `filter-output` as a subprocess
  - **`--enable-plugin`**: Hermes install flag that adds `ecotokens` directly to `plugins.enabled` in `~/.hermes/config.yaml` (no dependency on the `hermes` CLI) — creates the file if missing, preserves existing keys, idempotent
  - **Hermes auto-watch**: the plugin's `on_session_start` and `on_session_end` hooks automatically start and stop `ecotokens watch --background` for each Hermes session — same behavior as Claude Code and Qwen Code; enable with `ecotokens auto-watch enable`
  - **Per-family filtering for Hermes tools**: `hermes-tool:<name>` labels are automatically mapped to the appropriate filter family — `read_file`/`list_directory` -> `fs`, `search_files`/`find_files` -> `grep`, `browser_snapshot`/`web_fetch` -> `network`, `run_python_code` -> `python`, others -> `generic`
  - **Hermes plugin environment variables**: `ECOTOKENS_BIN`, `ECOTOKENS_HERMES_MIN_CHARS` (minimum threshold, default 2000 chars), `ECOTOKENS_HERMES_TIMEOUT` (subprocess timeout, default 10 s)
  - **Separate Hermes metrics**: `HermesTransformTerminalOutput` and `HermesTransformToolResult` types in `HookType` — the `--hook-type` flag on `filter-output` lets the plugin attribute them correctly; visible separately in `ecotokens gain`
- **`filter-output` subcommand**: new subcommand that reads captured tool output from stdin, applies filtering, and records metrics — enables post-hoc processing for agent outputs such as Hermes
- **Per-agent metrics**: new `by_agent` field in `Report` — metrics are aggregated by agent (`claude`, `gemini`, `qwen`, `pi`, `hermes`, `codex`, `cli`) in addition to the global total

### Changed

- **`model_pricing` externalized to `pricing.json`**: pricing is no longer serialized in `config.json`. Only user overrides (entries missing from or modified relative to the built-in catalog) are persisted in `~/.config/ecotokens/pricing.json`. Transparent migration: overrides present in an old `config.json` are automatically carried over on the next `save()`.
- **`filter-output`**: renamed the internal `returncode` parameter to `exit_code` for consistency with the CLI and Hermes plugin

### Fixed

- **`ecotokens gain`**: commands launched from a temporary path outside a git repository are now grouped under `[undefined]` instead of appearing as `/tmp/...` projects; git repositories created in a temporary directory remain attributed to their git root
- **`HnswIndex::search`**: replaced `parallel_insert` (non-deterministic, parallel threads) with sequential insertions — fixes the `hnsw_build_search_cosine` test that intermittently failed on `x86_64-unknown-linux-musl`

## [0.20.1] - 2026-05-11

### Fixed

- **Pi extension**: `spawnSync` used the process current directory instead of the watched project directory — `ctx.cwd` is now passed correctly to the `session-start` and `session-end` hooks
- **`auto-watch`**: the confirmation message now mentions Pi alongside Claude Code and Qwen Code
- Silent cleanup: removed four pre-existing compilation warnings (unused fields and imports)

## [0.20.0] - 2026-05-08

### Added

- **Shell completions**: new `ecotokens completions SHELL` subcommand — generates a native completion script for `bash`, `zsh`, `fish`, `powershell`, or `elvish` via `clap_complete`

### Changed

- **`ecotokens gain` — improved diff view**:
  - Visual BEFORE/AFTER header with an inline progress bar and savings percentage
  - Numbered section separators (`--- section 1/3  l.N ---`) replacing unreadable `@@ @@` markers
  - Automatic truncation of homogeneous sequences longer than 15 lines (`... +N lines omitted ...`) to avoid 800-line red diffs
  - New **SplitRaw** mode (`[d]` cycles `Details -> Diff -> SplitRaw`): 50/50 split panel view — BEFORE in red (o/l) / AFTER in green (Shift+O / Shift+L) — useful for radical transformations where the unified diff is noisy

## [0.19.0] - 2026-05-02

### Added

- **Semantic search (feature 009)**: dual BM25+vector retrieval with score fusion (`0.4 x BM25 + 0.6 x cosine`) — results now indicate their source through the `retrieval_source` field (`bm25` | `vector` | `both`)
- **`EmbedProvider::Candle`**: zero-config local embedding provider based on [Candle](https://github.com/huggingface/candle) — `sentence-transformers/all-MiniLM-L6-v2` model (384 dim) downloaded automatically via HuggingFace Hub; becomes the only embedding provider (replaces Ollama and LmStudio)
- **Optional GPU support for Candle**: building with `--features cuda` (NVIDIA) or `--features metal` (Apple Silicon) automatically enables GPU acceleration; CPU is used by default when no GPU feature is enabled or the device is unavailable
- **HNSW index** (`hnsw_index.bin`): ANN vector index persisted with bincode and rebuilt in memory on each search (< 1 s for < 20 k vectors); metadata stored in `hnsw_meta.json` (model, dimension, vector count, date)
- **Symbolic chunking**: Rust/Python/JS/TS/C/C++ files are split into tree-sitter symbol chunks (one function = one chunk); files without tree-sitter support fall back to 50-line windows
- **Incremental embedding**: unchanged chunks keep their vectors between indexing runs; only new or modified chunks are submitted to the provider
- **Model-change detection**: the HNSW index is automatically rebuilt when the embedding model changes, without rebuilding the BM25 index
- **Automatic migration** `embeddings.json` -> `hnsw_index.bin`: runs silently on first launch after the update

### Fixed

- **Watcher — `.gitignore` support**: `reindex_single_file` ignored `.gitignore` during incremental reindexing of modified files; files excluded by `.gitignore` are now ignored just like during full indexing

### Changed

- **`EmbedProvider`**: removed the `Ollama` and `LmStudio` variants — Candle is now the only embedding backend; existing configs with `"type": "ollama"` or `"type": "lm_studio"` are automatically migrated to Candle on load through the internal `Legacy` variant
- **CLI `ecotokens config`**: `--embed-provider` now accepts only `candle` and `none` (removed `ollama`, `lmstudio`); `--embed-url` is removed (Candle does not use an external service)
- `EmbedProvider`: the default variant changes from `None` to `Candle { model: "sentence-transformers/all-MiniLM-L6-v2" }` — existing configs without `embed_provider` automatically inherit the Candle provider
- `SearchResult`: added optional `line_end` and `retrieval_source` fields; `file_path` is now extracted directly from the tantivy document instead of derived from the chunk key

## [0.18.0] - 2026-04-30

### Added

- **Expanded LLM pricing**: price table expanded from 5 to 36 models covering Anthropic (Claude Haiku/Sonnet/Opus 4.x-4.7), OpenAI (GPT-4o, GPT-4.1, GPT-5, o1, o3, o4-mini), Google (Gemini 2.0/2.5), DeepSeek (V3, V4), Mistral (Large/Small), Meta Llama (3.3/4), and Alibaba Qwen (qwen3.5/3.6) — input and output prices per million tokens
- **`claude-haiku-4-5`**: updated price from 0.80 -> 1.00 $/1M input, 4.00 -> 5.00 $/1M output
- **`claude-opus-4-7`**: new model added (5.00 $/1M input, 25.00 $/1M output)
- **`ecotokens config --model MODEL`**: new CLI option to set the default model used in gain reports; shows the list of available models when the value is empty or unknown
- **`ecotokens config`**: now displays `default_model` in text output
- **`ecotokens gain`**: now uses `settings.default_model` as fallback (instead of the hardcoded `"sonnet"` constant)

## [0.17.0] - 2026-04-28

### Added

- **MCP stdio server**: exposes the search, outline, symbol, and trace engines as an MCP server (`rmcp`, stdio transport) via `ecotokens mcp-server`; `ecotokens install` automatically registers the server in `~/.claude/settings.json`
- Background logging is now conditional on the global `--debug` flag

### Fixed

- `ecotokens uninstall` now removes all ecotokens traces from `~/.claude/settings.json`: PreToolUse, PostToolUse, SessionStart, and SessionEnd hooks plus the MCP server entry
- Post-filter steps replace output only when the token count actually decreases; generic byte truncation respects UTF-8 boundaries; settings JSON parsing fallback is hardened; numeric MCP deserializers are deduplicated

## [0.16.0] - 2026-04-26

### Added

- **Configurable embedding model**: `--embed-model` CLI flag lets you choose any model supported by your provider (e.g. `mxbai-embed-large`, `all-minilm`). The model can be set independently of the provider with `ecotokens config --embed-model <name>`. Default values are preserved (`nomic-embed-text` for Ollama, `nomic-embed-text-v1.5` for LM Studio); existing configs without a `model` field are automatically upgraded to the default on load.
- **Gemini CLI AfterTool hook**: intercepts `read_file`, `search_file_content`, and `list_directory` tool results via the `AfterTool` hook using deny+reason substitution — routes through the existing read/grep/glob handlers for the same token savings as Claude Code
- **Qwen Code PostToolUse hook**: intercepts `read_file`, `search_files`, and `list_dir` tool results via the `PostToolUse` hook using `additionalContext` — same compression pipeline as above
- `ecotokens install --target gemini` and `--target qwen` (and `--target all`) now also install the respective post-hooks; `uninstall` removes them
- **`search` — line numbers + context around the match**: results now show `file:line (score)` where the line number points to the first line matching a query term inside the chunk, with `--context N` lines of context above and below (default: 2) instead of the chunk start ([#62](https://github.com/hansipie/ecotokens/issues/62))
- **`search --include` / `--exclude`**: glob flags to restrict or skip results by file type (e.g. `--include "*.rs"`, `--exclude "*.md"`); repeatable; no new dependency ([#63](https://github.com/hansipie/ecotokens/issues/63))
- **`search` — automatic trace augmentation**: when the query matches a symbol name, callers are automatically appended after the BM25 results; opt out with `--no-trace`; JSON output includes a `"callers"` array ([#64](https://github.com/hansipie/ecotokens/issues/64))
- **`search` — project scoping**: when using the global index (no explicit `--index-dir`), results are silently restricted to files that exist under the current git root, preventing hits from other indexed projects

### Changed

- **`search`** — duplicate chunks (same file, same 50-line window, score delta < 0.5) are now deduplicated before display

## [0.15.2] - 2026-04-24

### Fixed

- Hook rewrite: commands containing shell builtins or operators (e.g. `cd /path && …`, `source .env`) no longer fail with `ENOENT` — the rewritten command is now wrapped as `ecotokens filter -- bash -c '…'` so shell builtins, `&&`, `||`, pipes and redirections are all handled by a shell rather than by direct `exec` ([#65](https://github.com/hansipie/ecotokens/issues/65))
- Hook rewrite: commands that redirect output to a file (e.g. `cmd --json > /tmp/out.json`) no longer have ecotokens annotation text injected into the redirect target — `bash -c` handles the redirection internally so ecotokens stdout never reaches the file ([#52](https://github.com/hansipie/ecotokens/issues/52))
- Hook rewrite: heredoc commands (e.g. `python3 << 'EOF'\n…\nEOF`) no longer produce silent empty output — the heredoc stdin was previously consumed by `ecotokens filter` instead of the target interpreter; `bash -c` now handles the heredoc internally ([#54](https://github.com/hansipie/ecotokens/issues/54))

## [0.15.1] - 2026-04-22

### Fixed

- `ecotokens filter`: commands invoked via absolute path (`/usr/bin/git`), venv (`.venv/bin/pytest`), version managers (`~/.cargo/bin/cargo`) or wrappers (`poetry run`, `pipx`) no longer fall back to `Generic` — basename is now extracted from the first token before family matching, aligning with the existing `is_cpp_command()` behaviour
- Added `poetry`, `pipx` → Python ; `jest`, `mocha`, `yarn` → JavaScript family mappings
- Search: results are now restricted to BM25 chunk docs only — symbolic index entries are excluded via a `BooleanQuery` `Must kind=bm25` filter, preventing spurious hits from non-textual documents

## [0.15.0] - 2026-04-17

### Added

- Word abbreviation pass for narrative text, logs and tool-result messages — replaces full words with shorter forms (e.g. `function`→`fn`, `configuration`→`config`, `directory`→`dir`) after masking and family filtering to squeeze extra tokens out of every interception
- Built-in dictionary of 41 safe pairs; users can extend or override via `~/.config/ecotokens/abbreviations.json` (separate from `config.json` which keeps only the feature flag)
- `SessionStart` hook now injects an `additionalContext` instruction listing the active dictionary when abbreviations are enabled, nudging the model to adopt the same abbreviations in its own responses
- New CLI: `ecotokens abbreviations enable | disable | list`
- `ecotokens config` output now reports `abbreviations_enabled`
- New doc: `docs/abbreviations-pipeline.md` — describes the three trigger points (SessionStart, filter cmd, hook-post)

### Changed

- `cmd_session_start` auto-watch logs routed to stderr so stdout stays reserved for the hook JSON payload
- Custom abbreviation pairs moved from `abbreviations_custom` key in `config.json` to a dedicated `~/.config/ecotokens/abbreviations.json` file; legacy `config.json` entries are migrated automatically on next `enable`
- TUI gain panel: `render_detail` and `render_project_detail` refactored into shared `render_detail_inner` to eliminate duplication

### Fixed

- AI summary: structured JSON output (objects and arrays) is now preserved as-is instead of being replaced by a natural-language summary — fixes automation breakage when CLI commands return large JSON payloads (e.g. `--json` flags) above the `ai_summary_min_tokens` threshold (#53)
- Integration tests that assert on filtered output strings now isolate `HOME`/`XDG_CONFIG_HOME` to avoid abbreviation side-effects (e.g. `cpp_test`)

## [0.14.5] - 2026-04-15

### Fixed

- `ecotokens watch`: when a session starts in a subdirectory already covered by an existing watcher, the parent watcher is reused instead of launching a duplicate background watch — a clear skip message is surfaced instead

## [0.14.4] - 2026-04-08

### Fixed

- `ecotokens filter`: commands run outside a git repository (e.g. `cat`, `g++` in `/tmp`) no longer appear under `[undefined]` in the gain dashboard — the working directory is used as project key when `git rev-parse` finds no repo
- `ecotokens filter`: when `--cwd` is not passed (hook without cwd context), falls back to the process working directory for git root detection

## [0.14.3] - 2026-04-08

### Fixed

- Hook handler: `cwd` field from hook input and `ShellToolPayload` is now forwarded to `ecotokens filter --cwd` so project association works correctly for all hook sources

## [0.14.2] - 2026-04-05

### Fixed

- Pi extension: bash commands now pass `--cwd` to `ecotokens filter`, enabling correct `git_root` detection and project association in `ecotokens gain`
- `ecotokens filter` now accepts `--cwd <path>` to set the working directory for git root detection
- `ecotokens gain`: interceptions with `git_root = None` (e.g. bash commands without cwd context) now appear in the `[undefined]` project bucket instead of being silently dropped from the project view

## [0.14.1] - 2026-04-05

### Fixed

- Pi extension: `read` tool results now correctly processed — `tool_response.output` and `tool_response.content` accepted as fallbacks to `tool_response.file.content`
- Pi extension: `read` tool input field `path` accepted as fallback to `file_path` for file path extraction and metrics command naming
- Pi extension: `find` tool results (mapped to Glob) now correctly processed — `tool_response.output` accepted as fallback to `tool_response.filenames`
- Without these fixes, `NativeRead` and `Fs` interceptions from Pi were silently dropped and never visible in `ecotokens gain`

## [0.14.0] - 2026-04-05

### Added

- Pi coding agent support via TypeScript extension installed at `~/.pi/agent/extensions/ecotokens.ts`
- `bash` tool calls intercepted in-process: `event.input.command` rewritten to pipe through `ecotokens filter` (equivalent to Claude Code PreToolUse)
- `read`/`grep`/`find`/`ls` tool results piped through `ecotokens hook-post` for outline-based compression (equivalent to PostToolUse)
- `session_start` / `session_shutdown` hooks wired to auto-watch lifecycle
- `/gain` and `/eco-search` slash commands exposed via `registerCommand`
- `ecotokens install --target pi` and `ecotokens uninstall --target pi`
- Extension source embedded in the binary via `include_str!("pi_extension.ts")`

## [0.13.1] - 2026-04-05

### Fixed

- `CONN_INIT_LOCK` (`OnceLock<Mutex>`) serializes `open_conn` to avoid `SQLITE_BUSY` on `PRAGMA journal_mode=WAL` during concurrent migrations
- `read_to_string` now treats `NotFound` as "already migrated" to handle the TOCTOU window between the `migrating_path.exists()` check and the actual read

## [0.13.0] - 2026-04-02

### Added

- SQLite metrics backend (`metrics.db`) via `rusqlite` with bundled SQLite

### Changed

- Metrics storage migrated from JSONL to SQLite with schema/index initialization on open
- Default metrics path changed from `metrics.jsonl` to `metrics.db`
- Legacy `metrics.jsonl` is migrated automatically and preserved as `metrics.jsonl.migrated`

### Fixed

- Read paths now trigger legacy migration too: `ecotokens gain` can migrate existing JSONL data even when no SQLite file exists yet
- Integration/performance tests updated for SQLite-backed metrics store

## [0.12.0] - 2026-04-02

### Security

- Secret scanner expanded from 9 to 41 patterns — now covers GCP, Azure AD, DigitalOcean, Anthropic, OpenAI, HuggingFace, GitHub (fine-grained PAT, app token, OAuth, refresh), GitLab (PAT, deploy token), Slack app-token, Twilio, SendGrid, npm, PyPI, Databricks, HashiCorp TF, Pulumi, Postman, Grafana (API key, cloud token, service account), Sentry (user + org), Shopify (access token + shared secret)
- AWS pattern extended to cover `ASIA`, `ABIA`, `ACCA`, `A3T…` prefixes in addition to `AKIA`
- Stripe pattern extended to cover `rk_` keys and `prod` environment

### Docs

- Secret redaction reference table moved from README to [`docs/secret-patterns.md`](docs/secret-patterns.md)
- Added `docs/self-interference-analysis.md` (since moved out of the repository) — analysis of the race condition between ecotokens hooks and the pre-commit hook when developing ecotokens itself

## [0.11.0] - 2026-04-01

### Added

- `ecotokens update` command — checks GitHub Releases for the latest version and installs it via `cargo install ecotokens`; supports `--check` flag to report availability without installing

## [0.10.0] - 2026-03-28

### Added

- Slack token (`xox[bpoa]-…`) and Stripe secret key (`sk_live/test_…`) masking patterns — redacted before any content reaches the model

### Security

- Hook handlers now cap stdin at 10 MB (`MAX_STDIN_BYTES`) — oversized payloads are passed through unchanged instead of consuming unbounded memory
- Ollama AI summary URL is validated to point to localhost only (SSRF guard)
- Indexer skips files larger than 50 MB to prevent memory exhaustion

### Changed

- Gain TUI: `DetailMode` simplified from a 3-cycle (Split / Diff / Log) to a 2-cycle toggle (Details / Diff)
- Gain TUI: view switching is now contextual — `p` switches to the project view (from family), `f` switches back to the family view (from project); the generic `b` toggle is removed
- Gain TUI: log-panel selection index is clamped to the actual item count via `log_item_count`
- Gain TUI: key-repeat events filtered out (only `KeyEventKind::Press` is handled)

## [0.9.0] - 2026-03-26

### Added

- Claude Code `PostToolUse` hook support for native tool result optimization
- Specialized handlers for `Read`, `Grep`, and `Glob` native tool results
- `ecotokens hook-post` command for tool result interception
- `CommandFamily::NativeRead` for tracking Read tool interceptions in metrics

## [0.8.0] - 2026-03-23

### Added

- Qwen Code support (PreToolUse, MCP, session hooks)
- `ecotokens install qwen` and `ecotokens uninstall qwen` commands
- `tiktoken-rs` integration (cl100k_base) for exact token counting (feature-flagged `exact-tokens`, falls back to heuristic by default)
- Co-authored by Qwen-Coder for Alibaba Cloud Qwen-Coder ecosystem support

### Fixed

- TUI cleanup order: `disable_raw_mode` now executed after `LeaveAlternateScreen` to prevent terminal corruption
- Clear terminal and restore cursor around symbol selection view

### Docs

- Added Product Hunt featured badge to README (#30)
- Fixed malformed del tags in auto-watch section of README (#29)

## [0.7.0] - 2026-03-22

### Added

- C/C++ indexing support: `.c`, `.h`, `.cpp`, `.cc`, `.cxx`, `.hpp`, `.hh`, `.hxx` files are now indexed and watched
- Symbol extraction for C/C++: functions, structs, enums, typedefs, classes, and namespaces via `tree-sitter-c` and `tree-sitter-cpp`

## [0.6.0] - 2026-03-21

### Added

- `ecotokens auto-watch enable|disable` command — starts/stops `watch --background` automatically on Claude Code session open/close (Claude Code only)
- Multi-watcher support: one independent watcher per watched directory, tracked in `sessions.json`
- Parallel Claude sessions on the same path share a single watcher; sessions on different paths get independent watchers
- Per-path log files (`watch_<sanitized_path>.log`) replacing the single `watch.log`
- Log files are deleted automatically when their watcher stops
- "Since N days" indicator in gain stats panel (#22)

### Changed

- Replaced `BackgroundState` / `watch-bg.json` with `SessionStore` / `sessions.json` for watcher state management
- `watch --stop` and `watch --status` now operate on all active watchers (or a specific path via `--path`)
- Negative token gains (filter output larger than raw input) now fall back to masked raw content, eliminating `--X%` display artifacts
- Gain history displays `+X%` instead of `--X%` for negative savings

### Fixed

- Filter pipeline no longer records negative savings: if `tokens_after > tokens_before`, masked content is returned instead
- Scroll in Diff mode and history_scroll clamped to content bounds (#24)

### Docs

- Reorganized assets and docs into dedicated directories (#21)
- Added Benchmarks section with key indicators to README (#20)
- Added CHANGELOG and BENCHMARKS files (#19)

## [0.5.0] - 2026-03-19

### Added

- `ecotokens clear` command to reset metrics, with `--project "(unknown)"` support (#16)

### Changed

- Updated `Cargo.toml` description to mention Gemini CLI
- Added `gemini` keyword for crates.io discoverability
- Limited keywords to 5 for crates.io compliance (#18)

### Docs

- Added CI, crates.io version and MIT license badges to README
- Added Contributing section linking to `CONTRIBUTING.md`

## [0.4.0] - 2026-03-17

### Added

- `--history` flag for the `gain` command (#15)

### Fixed

- Period filtering in the TUI gain view (#15)
- Family savings now computed from token counts instead of averaging percentages

## [0.3.0] - 2026-03-14

### Changed

- Removed MCP server and VS Code support — CLI-only architecture (#12)

### Docs

- Clarified CLI-only architecture in hook-flow documentation (#13)

## [0.2.0] - 2026-03-14

### Added

- Code duplicate detection tool (#11)
- Banner and project images in README (#10)
- Demo GIF in README (#9)
- Quick install and hook flow guide in README (#8)

## [0.1.0] - 2026-03-12

### Added

- Initial release: hook-based token filtering for Claude Code and Gemini CLI
- Specialized filters for git, cargo, python (pytest, pip, ruff, uv), C/C++
- TUI dashboard (`ecotokens gain`) with sparkline and by-project view
- Vector search with embeddings (Ollama / LMStudio)
- `ecotokens install` / `uninstall` / `config` commands
- MIT license
