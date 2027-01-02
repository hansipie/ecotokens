# ecotokens Test Plan

## Goal

Validate that ecotokens reduces token-heavy tool output without losing critical debugging information, leaking secrets, or breaking agent integrations.

## Success criteria

A release candidate is acceptable when all of the following are true:

1. `cargo test` passes on a clean checkout.
2. `cargo clippy -- -D warnings` passes.
3. Core end-to-end scenarios succeed for Claude Code and any target touched by the release.
4. No regression is observed in filtering quality, metrics collection, install or uninstall behavior, indexing, or MCP output.
5. Sensitive values remain masked in all tested paths.
6. Performance remains within expected bounds for interactive use.

## Current baseline

As of this plan, the repository already contains broad automated coverage across filters, hooks, install flow, search, duplicates, masking, TUI, metrics, watcher, and integration tests.

Reference commands:

```bash
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

## Scope

### In scope

- PreToolUse and PostToolUse filtering behavior
- Native tool result compression for Read, Grep, Glob and equivalent integrations
- Metrics collection and gain reporting
- Secret masking and failure safety
- Hook installation and removal
- Search, outline, symbol, trace, duplicates, watch, and MCP features
- TUI rendering and navigation behavior
- Performance for common interactive workflows

### Out of scope

- Third-party agent bugs outside ecotokens control
- Network availability of remote services unrelated to core functionality
- Long-running benchmarks on every PR

## Risks to control

- Important error lines removed by compression
- Secret redaction gaps
- Hook install or uninstall corrupting existing agent settings
- Metrics drift: savings shown but not actually representative
- Search index becoming stale or inconsistent after file changes
- TUI regressions on small terminal sizes
- Feature interactions, for example abbreviations plus filter assertions

## Test levels

### 1. Unit tests

Purpose: verify deterministic logic in isolation.

Primary areas:
- Filter family behavior by command type
- Token counting
- Secret masking patterns
- Search ranking helpers, vector similarity, chunking, symbol extraction
- TUI rendering helpers
- Config validation and defaults

Key rule:
- Every new public behavior gets at least one focused test near the relevant module family.

### 2. Integration tests

Purpose: validate command-level behavior and cross-module flows.

Primary areas:
- CLI commands
- Install and uninstall
- Filter fallbacks on malformed input
- Watch daemon lifecycle
- Semantic search and MCP JSON output
- Gain history and JSON reports

Key rule:
- Use hermetic temp directories and isolated config homes.

### 3. End-to-end manual QA

Purpose: validate real agent behavior that automated tests cannot fully prove.

Primary areas:
- Claude Code installation
- Hook execution from real agent sessions
- Native tool result interception in actual workflows
- Multi-target compatibility for Antigravity, Gemini CLI, Qwen Code, Pi, and OpenCode when changed by the release

## Test environment matrix

### Platforms

Minimum release gate:
- Linux x86_64

Recommended before tagged release:
- Linux x86_64
- macOS
- Windows or WSL for install and path behavior sanity checks

### Agent targets

Test according to release impact:

- Claude Code: always
- Antigravity: when install, hook, or MCP behavior changes
- Gemini CLI: when install, hook, MCP, or native tool behavior changes
- Qwen Code: when install, hook, MCP, or native tool behavior changes
- Pi: when extension or post-tool behavior changes
- OpenCode: when install, hook, MCP, native tool, or plugin behavior changes

### Build variants

- Default build
- `exact-tokens` feature build when token-counting code changes
- `--no-default-features` build when `src/rewrite/` or its `mcp`/`filter` integration changes (the `rewrite` feature is default-on; the crate must still compile with it off)

Suggested commands:

```bash
cargo build
cargo test
cargo test --features exact-tokens
cargo build --features exact-tokens
cargo build --no-default-features
```

## Release test checklist

### A. Smoke checks

Run on every change before merge:

```bash
cargo fmt --check
cargo clippy -- -D warnings
cargo test
```

Expected result:
- All commands exit with code 0.

### B. Filter quality regression suite

Objective: ensure compression keeps the useful signal.

Representative commands to exercise with `ecotokens filter --`:
- `git diff`
- `git status`
- `cargo build`
- `cargo test`
- `python -m pytest`
- `ruff check .`
- `npm test`
- `tsc --noEmit`
- `docker images`
- `kubectl get pods -A`
- `grep -R TODO src`
- `find .`
- `ls -R`
- `curl <json-endpoint>`

Verify for each:
- Short outputs pass through unchanged or nearly unchanged
- Long outputs are materially smaller
- Error messages, assertion failures, and stack traces remain visible
- Structured summaries still include file names, counts, and critical identifiers
- UTF-8 text is not corrupted

### C. Native post-tool hook validation

Objective: ensure tool-result interception still works.

Scenarios:
- Read a large source file through the agent and confirm outline-style compression
- Run grep through the agent and confirm result trimming
- Run glob or list-directory through the agent and confirm noisy directories are removed
- Repeat with malformed or empty tool results and confirm safe passthrough
- Run a Bash command and a Read inside a Claude Code subagent: the Bash rewrite carries `--agent-type` / `--agent-id`, both rows record the subagent type, and main-session rewrites are unchanged

Verify:
- Output is filtered only when appropriate
- Metrics are recorded under the expected family
- Unknown tool payloads do not panic

Model router, hook side (`hook-prompt`, `hook-router-session`):
- Hostile stdin (empty, not JSON, wrong types, over the 10 MiB limit) prints nothing and exits 0
- A route whose helper agent is missing or shadowed by a user-owned file is recorded as `no_route` and prints nothing
- A private or not-allowed folder prints nothing and sends nothing; the `UserPromptSubmit` guidance never contains the message text

### D. Install and uninstall safety

Objective: ensure target settings are edited safely and idempotently.

Scenarios:
- Fresh install
- Repeated install
- Uninstall after install
- Uninstall when settings already lack ecotokens
- Install with pre-existing third-party hooks and MCP entries

Verify:
- ecotokens hook entries appear exactly once
- Third-party entries remain intact
- MCP server registration is added and removed correctly
- Session hooks or post hooks are not duplicated

Model router:
- `ecotokens router on` writes the `UserPromptSubmit`, `SessionStart` and `SessionEnd` entries and six agent files; a second run leaves `settings.json` and the agents directory byte-identical
- Third-party entries on the same three events survive `router on` and `router off`; a user-owned agent of a managed name is kept by both
- `ecotokens uninstall` removes the router's session hooks as well
- Also run the install and uninstall idempotence checks for Antigravity, Gemini CLI, Qwen Code, Pi and OpenCode, since `src/install.rs` is shared by every harness

Setup assistant (`ecotokens install` with no option):
- On a terminal it opens; with any option, or with stdin/stdout not a terminal, it does not and `install` behaves as before (default target `claude`)
- `q`, `Ctrl-C`, and `Esc` on the first step leave every file byte-identical
- Only the features of the chosen harnesses are offered; a feature that does not apply is never changed
- A key typed on the Jev row never appears on screen, in the summary or in the output; `~/.config/ecotokens/.env` ends up at mode 600 (also when it was 644 before), with its other lines kept and a single `TYPESAFE_API_KEY` line
- With Ollama running, stopped, and absent: the badges, warnings and proposed models match; embedding models are offered only for semantic search
- After the semantic search setting changes, the output reminds to run `ecotokens index`

Reconfiguration (`ecotokens setup`):
- Only installed harnesses are ticked and every feature shows its current state; confirming without a change, or quitting, leaves every file byte-identical
- Unticking a harness removes only its ecotokens entries; third-party entries, the other harnesses and the shell completions survive
- Turning auto-watch on adds the session hooks to the installed Claude Code and Qwen Code
- With stdin or stdout not a terminal it exits 1 and writes nothing

Hermes profiles:
- `ecotokens uninstall --target hermes` removes the plugin from the root home and from every `profiles/<name>/`, and `ecotokens` from each `plugins.enabled`; other plugins and `disabled:` entries survive
- `ecotokens doctor` names each profile that still holds the plugin, and reports harnesses with nothing installed as `OK not installed`

### E. Metrics and gain reporting

Objective: ensure savings data is trustworthy and readable.

Scenarios:
- Record a few filtered commands
- Check `ecotokens gain`
- Check `ecotokens gain --history`
- Check `ecotokens gain --json`
- Check period filters: `today`, `week`, `month`

Verify:
- Totals increase after filtered runs
- By-family and by-project grouping looks correct
- JSON output is valid and stable enough for automation
- Cost avoided is non-negative when savings exist
- `by_subagent` buckets add up to `total_tokens_before` / `total_tokens_after`; main-session, non-Claude and pre-existing rows land in `[main]`; `by_agent` still groups by host tool
- A metrics database created before subagent tracking opens without error and reports the same totals

Model router (`ecotokens router status`, `outcome`):
- `router status --json` keeps every pre-existing key and only adds keys; rows written before the policy router are reported as `legacy-size`
- An empty store renders `No messages routed yet.` and empty `by_route` / `by_category` maps
- Judge a job with `router outcome ID --success yes|no`; success rates leave out unknown outcomes and are `null` when nothing is judged
- Cost, tokens and helper time come from the transcript at `SessionEnd`; an unreadable transcript leaves them unknown, never zero
- `router status` shows input and output tokens apart (`avg in→out`) and a `usage (totals)` table with `measured N/M` per route and a `total` line; unmeasured jobs are left out of totals and averages, and a route with none measured shows `-`
- `router status --json` exposes `measured`, `priced`, `tokens_in`, `tokens_out`, `cost_usd`, `avg_tokens_in`, `avg_tokens_out` per route and category, a `totals` object and a `prices` object; no savings figure appears anywhere
- `router price --tier T --input X --output Y` sets only that tier (the Jev price is untouched); an unset part falls back to the global `gain price`; `--clear` unsets the tier; a price change leaves stored costs as they are

### F. Search and code-intelligence features

Objective: ensure indexed workflows remain reliable.

Scenarios:
- `ecotokens index`
- `ecotokens search <query>`
- `ecotokens outline <path>`
- `ecotokens symbol <id>`
- `ecotokens trace callers <symbol>`
- `ecotokens trace callees <symbol>`
- `ecotokens duplicates`
- `ecotokens watch`
- `ecotokens mcp-server`

Verify:
- Index builds on a clean repo
- Search returns relevant snippets and file paths
- Search on unindexed directories fails cleanly with a useful error
- Outline and symbol IDs are stable enough for follow-up lookup
- Trace output includes meaningful caller or callee edges
- Duplicate detection returns expected groups and valid JSON when requested
- Watch reindexes changed files and ignores excluded or binary files
- MCP responses remain valid JSON

### G. Security and resilience

Objective: confirm ecotokens fails safely.

Test inputs:
- AWS, GitHub, OpenAI, Anthropic, Stripe, Slack, bearer, JWT, URL credential patterns
- Invalid JSON that looks almost valid
- Huge outputs
- Empty outputs
- Binary files
- Missing files
- Unreadable commands
- Commands failing with non-zero exit codes

Verify:
- Secrets are always redacted
- Secrets the wrapped command prints on stderr are redacted too: `ecotokens filter -- sh -c 'echo <secret> >&2'` forwards the line with the secret masked
- Failures never cause panic
- Original or safe fallback content is returned when filtering fails
- Large outputs are handled within threshold and timeout expectations

Long-running commands (`ecotokens filter`, issue #89):
- stderr reaches the terminal while the command runs: `ecotokens filter -- sh -c 'echo early >&2; sleep 5'` shows `early` before the command ends
- A command running longer than `stream_heartbeat_secs` prints `[ecotokens] still running (...)` on stderr at each interval; a quicker command prints nothing extra
- The heartbeat never appears on stdout, and the filtered stdout, exit code and `gain` metrics match a run with `stream_heartbeat_secs: 0`
- A private key block, `Bearer` + token, or `PASSWORD=` + value split over two stderr lines is masked as when the whole stream is masked; the key lines of an unterminated key block are redacted, however many there are, and the lines after them stay visible
- The heartbeat's last line is masked and never shows a line from inside a private key block

Raw output recovery (`ecotokens show`):
- A filtered output that saved >= 20% tokens ends with `ecotokens show <id>`; short or unreduced outputs have no hint
- `ecotokens show <id>` prints the saved text; an unknown id exits 1 with a clear message
- Ids that are not 8 lowercase hex characters (for example `../x`) are rejected before any file is read
- Saved files are `0600` and contain the masked text: a secret in the raw output appears as `[REDACTED]`, never in clear
- Entries older than `raw_recovery_retention_days` and entries beyond `raw_recovery_max_entries` are pruned; `0` disables a rule
- `raw_recovery_enabled: false` writes nothing and prints no hint
- `ecotokens clear --all` also removes saved outputs; other `clear` filters leave them alone
- An unwritable config directory does not change the filtered output

Stored data scrub (`ecotokens clear --scrub-secrets`), on a temporary `XDG_CONFIG_HOME` only:
- Legacy rows written in clear (plain SQL, bypassing `insert_one`) are masked; only the secret is replaced and rows without a secret are byte-identical
- A byte search of `metrics.db` and `metrics.db-wal` finds neither the secret nor a fragment of it afterwards, including a secret only in the WAL and bytes left by an earlier `clear`
- `--dry-run` leaves both files byte-identical; a second run changes 0 rows; without `--yes` and without a terminal it exits 1 and changes nothing
- A missing database is reported and not created; a busy database fails with a "busy" error instead of hanging

Model router:
- A secret placed in any field of `ecotokens router dossier` input, or in the working-tree diff, is masked on stdout and on disk
- No secret, path, project name or message text reaches `router.db`, `router status`, `router outcome --pending` or `doctor` (byte search of the database and its WAL after private messages)
- `router.db` migration: an old database gains the columns without losing rows, and concurrent first opens never fail
- A private folder: nothing in the project directory is created or modified by any `router private|allow|strict` command

### H. TUI checks

Objective: ensure user-visible terminal screens stay usable.

Screens:
- Gain
- Watch
- Outline
- Trace
- Progress

Verify:
- Screen renders without panic on empty data
- Headers and key labels appear
- Scrolling behaves correctly
- Narrow terminal widths remain readable enough to diagnose state

Model router:
- `router status` and `router status --json` render on an empty store and on a populated one
- `router rules` and `router outcome --pending` render an actionable empty state

### I. Performance checks

Objective: keep ecotokens interactive.

Minimum scenarios:
- Large `git diff`
- Large grep result
- Gain report with a populated metrics store
- Initial index on a medium repository
- Incremental reindex after one file change

Measure:
- End-to-end filter latency
- Gain report latency
- Initial indexing time
- Incremental update time
- Output size reduction percentage

Suggested lightweight gate:
- Track p50 and p90 latency for filter flows during perf tests
- Flag regressions if they materially worsen interactive feel

### J. Local text rewrite

Objective: confirm `ecotokens rewrite` (CLI, MCP tool, and the opt-in automatic pipeline stage)
transforms text correctly and never corrupts, leaks, or hangs on failure.

Fail-open:
- Provider unreachable (bad port), connection reset, request timeout, and an unparseable response
  each return the input byte-identical on stdout with exit `0` and a reason on stderr (or
  `status: "fallback"` in `--json`/MCP output)
- Chunked runs fall back **whole-document** on any single chunk's failure — never a partial mixture
  of transformed and untransformed text

Verbatim preservation:
- Fenced code, inline code, URLs, emails, numbers, and dates survive a full extract → prompt →
  cleanup → restore round trip unchanged, across `paraphrase`/`tone`/`reading-level`/`translate`
- A response missing or duplicating a sentinel is treated as a failure (fail-open), never silently
  substituted or dropped

Chunk reassembly:
- Concatenating a document's chunks in order reproduces the source byte-for-byte, including
  blank-line structure — the single strongest invariant in this feature
- Fenced code blocks, tables, and list groups are never split across a chunk boundary even when
  individually oversized
- `chunk_count` in `--json` output matches the number of chunks actually produced

Diff masking:
- With `--save-diff`/`rewrite_save_diff` enabled, secrets from the masking corpus (AWS, GitHub,
  Anthropic, Stripe, etc.) appear masked on **both** the original and transformed side of the saved
  diff — never in the clear, including as a removed line
- Saved diffs are `0600`-permissioned and pruned oldest-first to `rewrite_diff_retention`
- A diff write failure (unwritable directory) degrades to a stderr warning only — stdout and the
  exit code are unaffected
- Default config (`rewrite_save_diff = false`) writes zero files outside the config directory

Automatic pipeline stage (`rewrite_auto_enabled`, off by default):
- Disabled (default): zero provider calls, pipeline behavior byte-identical to rewrite not existing
- Content classified as code, a stack trace, an error, a diff, or structured data always passes
  through untouched, regardless of `rewrite_auto_enabled`
- Content carrying a masked secret is never sent to the model
- Content below `rewrite_auto_min_tokens`, or a stage exceeding `rewrite_auto_timeout_ms`, passes
  through unchanged with no hang
- An unreachable model warns at most once per session, not once per interception
- An *expanding* transformation survives the pipeline (the anti-expansion clamp used by the
  compression path runs strictly before this stage, never after) and its token delta appears as a
  non-zero `rewrite_overhead_tokens` in `ecotokens gain --json` — never folded into ordinary savings

Metrics integrity:
- `ecotokens gain --json` output is byte-identical, field for field, before and after any number of
  `Cli`/`Mcp`-origin rewrites are recorded — local rewrites must never move `total_savings_pct`

### K. Session handoff

Objective: confirm `ecotokens handoff`, the `/handoff` and `/handoff-load` skills and the
`ecotokens hook-handoff` `SessionStart` hook save and restore a session state without ever blocking a
session, leaking a secret or touching anything outside their own directory. Touching this feature also
triggers sections C, D and G (hooks, install, security); the masking module is only called, not changed.

Install and uninstall (section D rules apply):
- `handoff on` twice leaves one `SessionStart` entry (no matcher, `timeout` 5) and two managed skills
- Third-party `SessionStart` entries and the existing `ecotokens session-start` entry survive `on`, `off`
  and the full `ecotokens uninstall`
- A skill file the user wrote under the same name is never overwritten or removed
- `ecotokens doctor` reports `Handoff` as a warning when it is on and the hook or skills are missing

Save and restore:
- `/handoff` then `/clear` loads the objective, the failed attempt and the next step into the new session
  without restating them; `/compact` adds the same state after the native summary
- After injection the file is `status: consumed` and is not injected again; `/handoff-load <id>` still loads it
- Two pending handoffs for one directory give a short list only, and nothing is consumed
- A handoff older than `handoff_stale_hours` is injected with the stale line
- `startup`, `resume` and `fork` inject nothing unless `handoff_inject_startup` is set
- A handoff written for another working directory is never injected

Security and resilience (section G rules apply):
- A planted secret (token in a failing command, in the text the model writes, or added by hand to the file)
  is absent from the file, the injected text and every `--json` field
- A hostile session id (`../x`, an absolute path, NUL) creates and reads nothing outside the handoff directory
- The handoff directory is `0700` and its files `0600`
- Garbage, empty, non-UTF-8 and oversized (over 10 MB) stdin, a read-only handoff directory, a corrupted
  handoff file and a deleted transcript each end in a normal session start (exit `0`)
- The injected text never exceeds 10,000 characters, whatever the file holds

Performance (section I rules apply):
- `hook-handoff` with nothing saved stays within 10% of the existing `session-start` hook (about 4 ms)
- `hook-handoff` injecting a handoff stays under 20 ms at p90 (about 10 ms measured); a jump to about 100 ms
  means a masking pattern with a Unicode `\w` was added (`tests/masking/word_class_test.rs` guards this);
  record p50 and p90 with the script in `specs/011-session-handoff/quickstart.md`
- `handoff write` on a 5 MB transcript stays under 2 s (`cargo test --release --test handoff_perf_test -- --nocapture`)

Manual end-to-end (cannot be automated: needs a real Claude Code session): the 13 steps of
`specs/011-session-handoff/quickstart.md`, in particular that `${CLAUDE_SESSION_ID}` is substituted inside the
skill and whether the session id changes across `/clear` (the design does not depend on it).

## Priority matrix

### P0: must test before every release

- `cargo test`
- `cargo clippy -- -D warnings`
- Install and uninstall safety for affected targets
- Filter quality on core command families
- Secret masking regressions
- Gain JSON and history output
- Search and watch if code-intelligence modules changed
- Rewrite fail-open behavior and diff masking (section J)
- Handoff secret masking and fail-open behavior (section K)

### P1: test when related code changes

- Antigravity, Gemini CLI, Qwen Code, Pi, OpenCode integrations
- Duplicates detection
- Abbreviations feature
- MCP server behavior
- TUI interaction details
- Exact-token feature build
- Rewrite chunk reassembly and the automatic pipeline stage (section J)
- Session handoff save and restore, install and uninstall (section K)

### P2: periodic or pre-major-release checks

- Cross-platform validation
- Large real-world corpus testing
- Extended latency benchmarking
- Compatibility testing against multiple agent versions

## Test data strategy

Maintain a small, reusable corpus for regression tests:

1. Source files with rich symbol structure
2. Large diffs with both signal and noise
3. Build logs containing warnings plus errors
4. Test outputs with tracebacks and summaries
5. JSON payloads, including large arrays and large objects
6. Directory listings with noisy paths like `node_modules` and `target`
7. Secret-containing fixtures covering every redaction family
8. Binary or non-indexable files

Prefer fixtures that are:
- small enough for fast CI
- realistic enough to reproduce real filtering tradeoffs
- stable enough to avoid snapshot churn

## Suggested manual QA script

Run this before a tagged release or after hook-related changes:

1. Build and install the current binary locally.
2. Install ecotokens into Claude Code.
3. Open a real agent session in a temp repo.
4. Trigger:
   - a large file read
   - a grep with many matches
   - a noisy directory listing
   - a failing build or test command
5. Confirm filtered output quality in the actual agent conversation.
6. Inspect `ecotokens gain --history`.
7. Uninstall and verify settings are clean.
8. Repeat on any additional target touched by the release.
9. Model router (when `src/router/*` changed): in a real Claude Code session run `ecotokens router on`, send a delegable message and check the guidance and the helper's final model line; mark a project private (`router private add`) and confirm nothing reaches Jev from it, also from a second worktree and a subfolder; try strict mode; then check that `router off` leaves third-party hooks and user-owned agents alone.
10. Manual check, **SessionEnd `systemMessage` display**: end a session that delegated a job and note whether Claude Code shows a `systemMessage` printed by a `SessionEnd` hook. The router does not depend on it (the reminder is printed at the next `SessionStart`), but if it is shown the same line could also be printed at session end (research R4 of spec 012).

## Exit criteria for release

Ship only when:
- automated gates pass
- required manual QA for impacted targets passes
- no P0 defect remains open
- documentation stays consistent with the shipped behavior

## Reporting template

Use this simple template for release QA notes:

```text
Release candidate:
Commit:
Tester:
Date:

Automated checks:
- cargo fmt --check: PASS/FAIL
- cargo clippy -- -D warnings: PASS/FAIL
- cargo test: PASS/FAIL
- exact-tokens build/tests: PASS/FAIL or N/A

Manual checks:
- Claude Code install/uninstall: PASS/FAIL
- Post-tool Read/Grep/Glob: PASS/FAIL
- Gain dashboard/history/json: PASS/FAIL
- Search/index/watch: PASS/FAIL
- Secret masking spot-check: PASS/FAIL
- Other affected targets: PASS/FAIL or N/A

Notes:
- Regressions found:
- Follow-up actions:
```

## Future improvements

- Add golden-file regression fixtures for real command outputs
- Add cross-platform CI for install-path validation
- Add automated end-to-end harnesses against supported agent targets where feasible
- Track benchmark history over time instead of ad hoc perf checks
