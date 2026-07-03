# GameEditor DeepSeek Infisical Context

Updated: 2026-07-03. Latest manual FSV: 2026-07-03 12:35 America/Chicago.

## Source Of Truth

Infisical is the only source of truth for the GameEditor DeepSeek key. The key
is already settled there; future agents must not return to the DeepSeek
provider/API-key pages to find, copy, compare, or replace it unless the operator
explicitly asks for provider-side rotation in the current conversation.

On 2026-07-03, the operator-provided key was written to the same Infisical
source of truth through `infisical secrets set`. The sanitized set report and
the pre/post direct-read reports show the value already matched what Infisical
stored. Treat Infisical storage and injection as settled; provider acceptance is
separate and remains tracked in #1343 when the DeepSeek API returns 401.

Do not store the key in repo files, issue comments, screenshots, shell history,
Codex memory, local env files, command transcripts, test fixtures, temporary
files, or ad hoc command arguments.

- Infisical project: `leapable-aiwonder-prod`
- Project id: `c2d7e44c-d7d1-4b27-aa23-2ed5a97fa0b5`
- Environment: `prod`
- Secret path: `/gameeditor`
- Secret name: `GAMEEDITOR_DEEPSEEK_API_KEY`

Use Infisical injection for any command that needs the key:

```powershell
infisical run --projectId=c2d7e44c-d7d1-4b27-aa23-2ed5a97fa0b5 --env=prod --path=/gameeditor -- <command>
```

Code that needs DeepSeek must read only `GAMEEDITOR_DEEPSEEK_API_KEY` from the
process environment after that injection. Do not add `.env` loading, alternate
secret names, provider-page scraping, backup providers, fake keys, or fallback
model paths.

## Agent Runbook

1. Read this file and the `AI Provider Secrets` section in `AGENTS.md`.
2. Run `scripts\verify-infisical-secret.ps1` before any DeepSeek work.
3. Run the real command through `infisical run ... -- <command>`.
4. For provider/API behavior, run `scripts\verify-deepseek-api.ps1` and trust
   only its sanitized persisted report plus readback.
5. If Infisical verification fails, fix Infisical access/path/config; do not
   continue with local env values.
6. If DeepSeek returns HTTP 401, update #1343 with sanitized evidence. Do not
   hunt for a different key or open provider key pages unless the operator
   explicitly asks for rotation.

## Verification Commands

Run the presence and injection check first:

```powershell
scripts\verify-infisical-secret.ps1
```

Run the provider check before wiring or debugging DeepSeek behavior:

```powershell
scripts\verify-deepseek-api.ps1
```

Both scripts write sanitized readback reports under `target\fsv\...`; these
reports may include secret name, path, value length, hashes, request ids, HTTP
status, model, and response schema evidence. They must never include the raw
secret value.

Latest Infisical source-of-truth readback:

- Report:
  `target\fsv\deepseek_context_refresh_current\infisical-happy\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-123452-766.json`
- SHA256:
  `455e4cf8907db1459e93e8295bc6bb677be7e35ac29e81ab0b391fb5771925a7`
- Status: `passed`
- Secret source: project id `c2d7e44c-d7d1-4b27-aa23-2ed5a97fa0b5`,
  environment `prod`, path `/gameeditor`, name
  `GAMEEDITOR_DEEPSEEK_API_KEY`
- Sanitized readback: present, non-empty, direct Infisical read and injected
  process value hashes match, value length `35`, hash prefix `b75bddb21d8b`,
  and neither the direct read nor injected process printed the raw secret
- CLI readback: `infisical version 0.43.96`

Latest Infisical write readback:

- Report:
  `target\fsv\deepseek_rotation_set\infisical-secret-set-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-074644-493.json`
- SHA256:
  `d02d74ce12eb98be4a79183c4b571b4515185c336d972a79cb4bd03c0752571f`
- Status: `passed`
- Sanitized readback: CLI set exit code `0`, value length `35`, raw secret not
  printed, and post-set direct/injected readback still passed.

Latest DeepSeek provider acceptance readback:

- Report:
  `target\fsv\deepseek_context_refresh_current\provider-current\deepseek-api-verify-20260703-123500-035.json`
- SHA256:
  `2f68a8615438330e45fe34599a7494c8cb4df418d285558701890f1112f2f497`
- Status: `failed`
- Error: `DEEPSEEK_VERIFY_HTTP_FAILED`
- HTTP status: `401`
- Endpoint: `https://api.deepseek.com/chat/completions`
- Model: `deepseek-v4-flash`
- Sanitized provider body: authentication failure with the key fingerprint
  redacted and `raw_secret_printed=false`
- Interpretation: Infisical is settled and injection works, but DeepSeek
  currently rejects the stored operator-provided key. Keep this tracked in
  #1343. Do not search for another key or open provider key pages unless the
  operator explicitly asks for provider-side rotation in the current
  conversation.

Latest fail-closed edge readbacks:

- Missing Infisical path:
  `target\fsv\deepseek_context_refresh_current\missing-path-edge\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-123509-678.json`,
  SHA256 `bb256ad1a37e3c028aebb85e8e9a6dadf3ee976aa85af657a131d5c90d54e9ad`,
  status `failed`, error `INFISICAL_VERIFY_GET_FAILED`.
- Invalid secret name:
  `target\fsv\deepseek_context_refresh_current\invalid-secret-edge\infisical-secret-verify-1BAD_SECRET_NAME-20260703-123509-488.json`,
  SHA256 `1516bfce7547fbf8e95bf521a34af332ff38ec8a83e4df531e39946c79afb3a8`,
  status `failed`, error `INFISICAL_VERIFY_INVALID_SECRET_NAME`.
- Legacy model id:
  `target\fsv\deepseek_context_refresh_current\legacy-model-edge\deepseek-api-verify-20260703-123509-862.json`,
  SHA256 `f41ca83355144825ccb786beb7c11be58b677f2b28321d84fbea075e346ca300`,
  status `failed`, error `DEEPSEEK_VERIFY_INVALID_MODEL`.

Latest Synapse/source-of-truth readback:

- Synapse session `dd4956d1-b40b-43a9-8469-aa420547e0da` read the physical
  doc and all `target\fsv\deepseek_context_refresh_current` JSON reports from
  disk.
- Readback confirmed every listed artifact exists, every listed hash matches,
  the Infisical run command is documented, the no-provider-key-hunt rule is
  documented, and raw DeepSeek-key-shaped matches are `0` in the source docs
  and `0` in the new FSV reports.

## API Contract

DeepSeek uses an OpenAI-compatible chat-completions API:

- Base URL: `https://api.deepseek.com`
- Chat endpoint: `/chat/completions`
- Authentication: HTTP bearer token from `GAMEEDITOR_DEEPSEEK_API_KEY`
- Current model ids: `deepseek-v4-flash` and `deepseek-v4-pro`
- Recommended deterministic verification request: `temperature: 0`,
  `stream: false`, `thinking: { "type": "disabled" }`, low `max_tokens`, and a
  sentinel response that must match exactly.

Do not add new GameEditor integrations using `deepseek-chat` or
`deepseek-reasoner`; DeepSeek documents them as compatibility aliases scheduled
for deprecation on 2026-07-24 15:59 UTC.

The API contract above was rechecked against the official DeepSeek and
Infisical documentation on 2026-07-03 before this context block was refreshed.

## Failure Rules

DeepSeek integrations must fail closed when:

- Infisical CLI is unavailable or unauthenticated.
- Infisical direct read fails, injection fails, or direct/injected hashes differ.
- `GAMEEDITOR_DEEPSEEK_API_KEY` is missing or empty.
- DeepSeek returns non-2xx, non-JSON, missing `choices[0].message.content`,
  missing `id`, missing `model`, or missing positive token usage.
- A verification report cannot be written and read back from disk.

Log provider, endpoint, model, status code, request id, response id, sanitized
error body, secret name, Infisical project id, environment, and path. Never log
the authorization header or raw key.

Provider verification is separate from secret-manager verification. Infisical
passing proves the project has a persisted secret and that injection works; it
does not prove DeepSeek accepted the key. A DeepSeek HTTP 401 must fail closed
and remain tracked in #1343 until a provider-valid key is explicitly rotated
into the same Infisical source of truth.

## References

- DeepSeek API quickstart: https://api-docs.deepseek.com/
- DeepSeek chat-completions reference:
  https://api-docs.deepseek.com/api/create-chat-completion
- DeepSeek authentication reference:
  https://api-docs.deepseek.com/api/deepseek-api
- DeepSeek error codes:
  https://api-docs.deepseek.com/quick_start/error_codes
- Infisical CLI quickstart: https://infisical.com/docs/cli/usage
- Infisical secrets command reference:
  https://infisical.com/docs/cli/commands/secrets
- Infisical run command reference:
  https://infisical.com/docs/cli/commands/run
- OWASP Secrets Management Cheat Sheet:
  https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html
