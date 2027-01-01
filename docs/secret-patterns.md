# Secret Redaction Patterns

Sensitive values are detected and replaced before any content reaches the model.

| Pattern | Replaced by |
|---|---|
| AWS Access Key (`AKIA…`, `ASIA…`, `ABIA…`, `ACCA…`, `A3T…`) | `[AWS_KEY]` |
| GCP API Key (`AIza…`) | `[GCP_KEY]` |
| Azure AD Client Secret | `[AZURE_SECRET]` |
| DigitalOcean PAT (`dop_v1_…`) / OAuth token (`doo_v1_…`) | `[DIGITALOCEAN_TOKEN]` |
| Anthropic API Key (`sk-ant-api03-…`) | `[ANTHROPIC_KEY]` |
| Anthropic Admin Key (`sk-ant-admin01-…`) | `[ANTHROPIC_KEY]` |
| OpenAI API Key (`sk-proj-…`, `sk-svcacct-…`, `sk-…T3BlbkFJ…`) | `[OPENAI_KEY]` |
| HuggingFace token (`hf_` + 34 or more letters and digits, no underscore) | `[HF_TOKEN]` |
| GitHub PAT (`ghp_…`) | `[GITHUB_TOKEN]` |
| GitHub Fine-Grained PAT (`github_pat_…`) | `[GITHUB_TOKEN]` |
| GitHub App/Installation token (`ghu_…`, `ghs_…`) | `[GITHUB_TOKEN]` |
| GitHub OAuth token (`gho_…`) | `[GITHUB_TOKEN]` |
| GitHub Refresh token (`ghr_…`) | `[GITHUB_TOKEN]` |
| GitLab PAT (`glpat-…`) | `[GITLAB_TOKEN]` |
| GitLab Deploy token (`gldt-…`) | `[GITLAB_TOKEN]` |
| Slack token (`xox[bpoa]-…`, `xapp-…`) | `[SLACK_TOKEN]` |
| Twilio API Key (`SK…`) | `[TWILIO_KEY]` |
| SendGrid API token (`SG.…`) | `[SENDGRID_KEY]` |
| npm Access token (`npm_…`) | `[NPM_TOKEN]` |
| PyPI Upload token (`pypi-AgEI…`) | `[PYPI_TOKEN]` |
| Databricks token (`dapi…`) | `[DATABRICKS_TOKEN]` |
| HashiCorp TF Cloud token (`….atlasv1.…`) | `[TF_TOKEN]` |
| Pulumi token (`pul-…`) | `[PULUMI_TOKEN]` |
| Postman API token (`PMAK-…`) | `[POSTMAN_TOKEN]` |
| Grafana API Key / Cloud token / Service Account (`eyJrIjoi…`, `glc_…`, `glsa_…`) | `[GRAFANA_KEY]` |
| Sentry User token (`sntryu_…`) / Org token (`sntrys_…`) | `[SENTRY_TOKEN]` |
| Stripe key (`sk_…`, `rk_…` — test/live/prod) | `[STRIPE_KEY]` |
| Shopify Access token (`shpat_…`) / Shared Secret (`shpss_…`) | `[SHOPIFY_TOKEN]` |
| Bearer token | `[BEARER_TOKEN]` |
| PEM private key or PGP private key block (one cut before its END line: its key lines) | `[PRIVATE_KEY]` |
| `.env` secrets (`SECRET=`, `TOKEN=`, `API_KEY=`…) | `[REDACTED]` |
| JWT token | `[JWT_TOKEN]` |
| URL credentials (`user:pass@host`) | `[CREDENTIALS]` |

The implementation lives in [`src/masking/patterns.rs`](../src/masking/patterns.rs), private key blocks in [`src/masking/private_key.rs`](../src/masking/private_key.rs).

## Stored data

The same patterns apply to what ecotokens stores in `metrics.db`, not only to the output sent to the model. The metrics store (`insert_one` in [`src/metrics/store.rs`](../src/metrics/store.rs)) masks every free-text column before it is written: the command line or tool input (`command`, e.g. `Read <path>` for a post-hook row), the working directory (`git_root`) and the before/after content snapshots. `ecotokens gain` therefore shows `echo [AWS_KEY]`, never the key typed on the command line. The `--debug` line of `ecotokens filter` and `ecotokens filter-output` masks the command too.

Rows written by earlier versions are not rewritten automatically: a secret already stored in clear in an existing `metrics.db` stays there until you run the one-off scrub:

```bash
ecotokens clear --scrub-secrets --dry-run   # report the rows and columns that would change, write nothing
ecotokens clear --scrub-secrets             # asks for confirmation when rows would change; --yes when stdin is not a terminal
```

The scrub reads every row, applies the same masking as new rows to `command`, `git_root`, `content_before` and `content_after`, and updates only the values that change, in one transaction. It enables `PRAGMA secure_delete` before writing, so replaced cell content and freed overflow pages are zeroed, then runs `PRAGMA wal_checkpoint(TRUNCATE)`, `VACUUM` and a final `wal_checkpoint(TRUNCATE)`: the file is rebuilt from its live rows only and the `-wal` file is emptied. This also purges the bytes left by an earlier `ecotokens clear`, which is a plain `DELETE`: run the scrub after a `clear` to drop them from the file. A second run reports 0 rows changed. If another ecotokens process holds the database, the scrub stops with a "busy" error instead of waiting forever; if the rows were masked but the purge could not finish, it says so and a second run completes it.

No backup is made, and the command offers none: a backup would keep the secrets. Copies made outside ecotokens are not affected: file backups, filesystem snapshots (Btrfs, ZFS, Time Machine), synced folders, and blocks the filesystem or SSD has not reused yet. The scrub covers `metrics.db` only. A legacy `metrics.jsonl.migrated` file, left next to it by the JSONL to SQLite migration, can hold commands in clear: the scrub points it out but does not touch it, delete it if you no longer need it. Secrets that none of the patterns above recognise are not masked.

The GCP, GitHub fine-grained, GitLab and PyPI patterns match ASCII characters only (`(?-u)`): the credentials they target are ASCII, and a Unicode `\w` makes the first masking call about 95 ms slower. `tests/masking/word_class_test.rs` keeps it that way.
