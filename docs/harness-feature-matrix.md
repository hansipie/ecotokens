# Feature × Harness Matrix

> Last updated: 2026-11-28

## Main table

| Feature | Claude Code | Antigravity | Codex | Hermes | Pi | Gemini CLI | Qwen Code | OpenCode |
|---|:---:|:---:|:---:|:---:|:---:|:---:|:---:|:---:|
| **Pre-tool filtering (shell)** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **Post-tool filtering (native tools)** | ✓ | — | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **MCP server** | ✓ | ✓ | ✓ | — | — | ✓ | ✓ | — |
| **Auto-watch** | ✓ | — | — | ✓ | ✓ | — | ✓ | — |
| **Session hooks (start/end)** | ✓ | — | — | ✓ | — | — | ✓ | — |
| **Secret masking** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **Metrics & Gain dashboard** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **AI summarization (optional)** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **Word abbreviations (optional)** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **Code intelligence (CLI)** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **Model router (optional)** | ✓ | — | — | — | — | — | — | — |
| **Session handoff (optional)** | ✓ | — | — | — | — | — | — | — |
| **Local-LLM rewrite (optional)** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| **Jev judgments (optional)** | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |

## Per-harness details

| Harness | Mechanism | Pre-tool hook | Post-tool hook | Intercepted native tools |
|---|---|---|---|---|
| **Claude Code** | JSON hooks `~/.claude/settings.json` | `PreToolUse` | `PostToolUse` (+ `UserPromptSubmit` for the router) | Read, Grep, Glob |
| **Antigravity** | JSON hooks `~/.gemini/config/hooks.json` + MCP `~/.gemini/config/mcp_config.json` | `PreToolUse` (`run_command`, `overwrite`) | — | — |
| **Codex** | JSON hooks `~/.codex/hooks.json` + plugin `~/.codex/plugins/ecotokens/` + MCP `~/.codex/config.toml` | `PreToolUse` (`Bash`) | `PostToolUse` (`Bash`) | `Bash` *(no native Read/Grep/Glob)* |
| **Hermes** | Python plugin `~/.hermes/plugins/ecotokens/` | `transform_terminal_output` | `transform_tool_result` | all non-terminal tools |
| **Pi** | TypeScript extension `~/.pi/agent/extensions/` | event `tool_call` | event `tool_result` | read, grep, find, ls |
| **Gemini CLI** | JSON hooks `~/.gemini/settings.json` | `BeforeTool` | `AfterTool` | read_file, search_file_content, list_directory |
| **Qwen Code** | JSON hooks `~/.qwen/settings.json` | `PreToolUse` | `PostToolUse` | read_file, search_files, list_dir |
| **OpenCode** | JS/TS plugin `~/.config/opencode/plugins/ecotokens.ts` | `tool.execute.before` | `tool.execute.after` | bash, read, grep, glob |

## Notes

- **Harness priority**: Claude Code, Antigravity, Codex, Hermes, Pi, then the others (Gemini CLI, Qwen Code, OpenCode). Columns and rows follow this order.
- **Antigravity**: covers Antigravity CLI (`agy`), Antigravity 2.0, and Antigravity IDE through the shared global `~/.gemini/config/` directory. `PreToolUse` rewrites `run_command` via `overwrite.CommandLine`; `PostToolUse` does not receive or rewrite tool output, and Antigravity exposes `SessionStart` without `SessionEnd`, so post-tool filtering and auto-watch are not supported.
- **Codex**: `PreToolUse` and `PostToolUse` hooks on `Bash` in `~/.codex/hooks.json`, plugin manifest in `~/.codex/plugins/ecotokens/`, and MCP server in `~/.codex/config.toml` under `[mcp_servers.ecotokens]`. Codex has no native Read/Grep/Glob tools, so `PostToolUse` acts as a `Bash` fallback (`additionalContext`). Session hooks (`SessionStart`/`SessionEnd`) are not wired up yet.
- **Pi**: no distinct session hooks; auto-watch is handled directly in the TypeScript extension.
- **OpenCode**: JS/TS plugin loaded at startup (restart OpenCode after install); works identically in terminal, desktop, and ACP mode. No MCP server registration, session hooks, or auto-watch yet.
- **Gemini CLI**: no native session hooks, so no automatic auto-watch.
- **MCP server**: registered automatically on install for Claude Code, Antigravity, Codex, Gemini CLI, and Qwen Code. Accessible via CLI for Hermes, Pi, and OpenCode.
- **AI summarization** and **Word abbreviations** are opt-in features enabled via `ecotokens install --ai-summary` / `ecotokens abbreviations enable`, independently of the harness.
- **Model router**: Claude Code only. It relies on the `UserPromptSubmit` hook (`ecotokens hook-prompt`) and on helper agents written to `~/.claude/agents/`. Off by default; enable with `ecotokens router on`.
- **Session handoff**: Claude Code only. It relies on the `SessionStart` hook (`ecotokens hook-handoff`) and `/handoff` skills written to `~/.claude/skills/`. Off by default; enable with `ecotokens handoff on`.
- **Local-LLM rewrite** (`ecotokens rewrite`, MCP tool `ecotokens_rewrite`) and **Jev judgments** (`ecotokens config --jev true`) are opt-in and harness-independent. Rewrite is reachable through the CLI everywhere and through MCP where the MCP server is registered. Every Jev use falls back to the existing heuristic.
