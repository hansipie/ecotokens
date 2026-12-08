# Benchmarks

Real-world token savings measured on a developer workstation running ecotokens over the **last month, from 2026-11-08 to 2026-12-07**.

## Global Results

| Metric | Value |
|--------|-------|
| Total hook executions | 14 920 |
| Tokens before filtering | 35 483 197 |
| Tokens after filtering | 7 940 002 |
| **Tokens saved** | **27 543 195** |
| **Overall reduction** | **77.6 %** |
| Avg. reduction (when active) | 60.3 % |
| Commands with savings | 6 398 / 14 920 (42.9 %) |

> Excluding the largest interception, the month's overall reduction is 77.2 %. The whole history (2026-03-06 to 2026-12-07, 68 882 executions) reaches 84.0 %, and the last three months reach 75.4 %. Hermes tool results account for 86 % of this month's savings (23.7 M tokens), Hermes terminal output for 5 % (1.5 M), and shell commands intercepted by the `PreToolUse` hook for 5 % (1.4 M).

## Savings by Command Family

| Family | Executions | Tokens before | Tokens after | Saved | Reduction |
|--------|-----------:|--------------:|-------------:|------:|----------:|
| generic | 9 846 | 18 812 579 | 5 511 836 | **13 300 743** | 70.7 % |
| fs | 1 270 | 13 000 640 | 1 115 764 | **11 884 876** | 91.4 % |
| python | 893 | 1 685 811 | 610 197 | **1 075 614** | 63.8 % |
| native_read | 655 | 971 016 | 133 916 | **837 100** | 86.2 % |
| grep | 979 | 524 570 | 289 608 | **234 962** | 44.8 % |
| git | 754 | 350 110 | 186 029 | **164 081** | 46.9 % |
| network | 30 | 42 702 | 22 815 | **19 887** | 46.6 % |
| js | 274 | 48 539 | 35 170 | **13 369** | 27.5 % |
| gh | 165 | 38 782 | 27 115 | **11 667** | 30.1 % |
| cpp | 2 | 1 666 | 771 | **895** | 53.7 % |
| cargo | 52 | 6 782 | 6 781 | **1** | 0.0 % |

The `generic` family saved the most tokens (13 300 743), and `fs` had the highest reduction (91.4 %). Across 52 executions, `cargo` saved one token, down from 3 927 in the previous published window.

## Processing Modes

| Mode | Count | Description |
|------|------:|-------------|
| summarized | 8 521 | No token reduction; builds with the `ai-summary` feature record these outputs under this label, whether or not a summary ran |
| filtered | 6 278 | Output reduced by the filtering pipeline |
| rewritten | 120 | Output transformed by the local text rewrite stage |
| passthrough | 1 | Output passed through the hook |

## Top 5 Single-Command Savings

Each command is listed once, with its best interception.

| Command | Before | After | Saved | Reduction |
|---------|-------:|------:|------:|----------:|
| Hermes `browser_exec` tool call | 616 901 | 1 015 | **615 886** | 99.8 % |
| Python script inspecting JavaScript assets in an APK archive | 43 052 | 475 | **42 577** | 98.9 % |
| `cat` of a background task log, then `git log` | 32 258 | 737 | **31 521** | 97.7 % |
| Hermes `read_file` tool call | 26 972 | 916 | **26 056** | 96.6 % |
| Series of `git grep` pattern checks over a source tree | 25 271 | 1 038 | **24 233** | 95.9 % |

The largest single interception saved **615 886 tokens**. The largest Git example (`git diff --stat` then `git diff` on three directories) saved **23 845 tokens**.

## Methodology

Metrics are recorded by the ecotokens hook in `~/.config/ecotokens/metrics.db`. Each entry captures:
- `tokens_before` / `tokens_after` - token counts estimated via character heuristic, or tiktoken when the `exact-tokens` feature is enabled
- `command_family` - detected from the command name
- `mode` - `passthrough`, `filtered`, `summarized`, or `rewritten`
- `duration_ms` - hook processing time for the interception

The benchmark uses complete UTC dates and includes all recorded modes, including `rewritten`. The current `ecotokens gain --json` rollup excludes `rewritten` entries. Total savings are the difference between summed before and after counts. Overall and per-family reductions divide that difference by the corresponding before total. Commands with savings have a lower after count, and the active average uses their recorded `savings_pct` values.

## Session handoff hook latency

Process wall time of the `SessionStart` hooks, release build, Linux, 40 runs each (see [handoff.md](handoff.md) and `docs/TEST-PLAN.md` section K):

| Scenario | p50 | p90 |
|----------|-----|-----|
| existing `session-start` hook (reference) | 3.8 ms | 4.1 ms |
| `hook-handoff`, feature on, nothing saved | 4.0 ms | 4.4 ms |
| `hook-handoff`, 200 saved files, none for this directory | 9.0 ms | 9.5 ms |
| `hook-handoff`, one handoff injected | 9.2 ms | 10.4 ms |
| `hook-handoff`, 40 pending handoffs (short list) | 10.8 ms | 12.4 ms |
| `ecotokens handoff write`, 5 MB transcript | 124 ms | n/a |

Claude Code runs matching `SessionStart` hooks in parallel, so a session start waits for the slowest of them, not their sum. When nothing is injected the new hook costs about the same as the existing one.

Injecting used to cost about 98 ms (p90 103 ms). Per-pattern compile timings showed that 4 of the 39 secret-masking patterns, all written with `\w`, took 98% of it: the regex crate reads `\w` as Unicode, which makes bounded repetitions such as `\w{82}` expensive to compile (`pypi-…` 42.7 ms, `github_pat_` 15.3 ms, `AIza` 6.5 ms, `glpat-` 3.9 ms; every other pattern is under 0.25 ms). Writing those four patterns ASCII-only (`(?-u)`) brought the cold pass over all patterns from about 73-100 ms to 1.7 ms, which every ecotokens process that masks pays once. Real credentials of these services are ASCII, so no real token stops being masked. A guard test (`tests/masking/word_class_test.rs`) fails if a pattern using `\w` loses its `(?-u)`.

## Router

Measured on 2026-10-17, Linux, release builds, against the live `api.typesafe.ai` service (see [model-router.md](model-router.md) and `docs/TEST-PLAN.md` sections I and the router rows). The **baseline** is the installed release `0.30.1`, which is the code before the task card; it was measured after the new code was written, but from the unchanged release binary, so it is the pre-change figure. **After** is the policy router. Each pair was run interleaved (old, new, new, old, …) to share the network's mood. The hook was run with `router on --timeout-ms 8000` in a throwaway `HOME`; every run delegated.

### Per message

| Scenario | Baseline p50 | Baseline p90 | After p50 | After p90 | Change (p50 / p90) |
|----------|--------------|--------------|-----------|-----------|--------------------|
| `hook-prompt` end to end, Jev included, 30 runs each | 465 ms | 526 ms | 461 ms | 546 ms | −1% / +4% |
| `hook-prompt`, private folder (gate only, no network), 200 runs | n/a | n/a | 4 ms | 5 ms | new path |
| `hook-prompt`, no API key (earliest exit), 200 runs | 5 ms | 5 ms | 4 ms | 4 ms | unchanged |

The added delay stays inside the budget of the specification (p90 within +10%, median within +15%): asking six questions instead of two in the same request does not make the answer slower, and the local gate costs about 4 ms, which is the process start. With 30 runs the network noise is larger than the difference, so read it as "no measurable change", not as a gain.

### Jev tokens per request

| | Input | Output |
|--|-------|--------|
| Baseline (2 questions) | 552–561 | 66–67 |
| After (6 questions) | 1067–1076 | 212–214 |

The request now costs about **twice the input and three times the output tokens** of the size-only request. Jev has no published price (`router price` stays blank until you set one), so this is shown in tokens: at the 800 ms default timeout the router still mostly stays out of the way, and the figures above were measured with a longer timeout.

### Other scenarios of TEST-PLAN section I

The hook path and `src/main.rs` changed, the filters did not. Same binaries, 15 runs each (3 for the index), p50 / p90 wall time:

| Scenario | Baseline | After |
|----------|----------|-------|
| `filter -- git log -p -n 40` (8.5k chars out) | 89 / 94 ms | 91 / 94 ms |
| `filter -- grep -rn fn src` (39.8k chars out) | 15 / 16 ms | 15 / 16 ms |
| `gain --json` on a copy of a 150 MB metrics store | 296 / 304 ms | 297 / 302 ms |
| initial index of `src/` (embeddings off, 3 runs) | 148 / 148 ms | 147 / 151 ms |
| incremental reindex after one changed file (3 runs) | 24 / 25 ms | 10 / 11 ms |

The incremental figure comes from only three runs on a tiny index and is not a speed-up to rely on; the point is that nothing got slower. Output sizes are identical.

### Hook-free classification quality

The reference set of 43 labelled messages (`tests/router/fixtures/card_reference.json`, run with `cargo test --test router_live_card_test -- --ignored`) gave: nature 37/43 (86%), risk 40/43 (93%). Of the 13 messages labelled sensitive, destructive or security, 7 went to an advanced helper (`router-large`, `router-hardest`, `router-analyst`), 6 were **kept by the main session** because Jev's size answer was below the 0.6 confidence threshold (the first fallback of the task card), and none went to a tiny or everyday helper. The 100% target of the specification is therefore met in the sense that no sensitive job reaches a cheaper model, not in the sense that every one is delegated.
