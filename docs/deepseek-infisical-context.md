# GameEditor DeepSeek Infisical Context

Updated: 2026-07-03. Latest manual FSV: 2026-07-03 14:23 America/Chicago.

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
  `target\fsv\deepseek_context_refresh_20260703-142044\infisical-happy\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-142346-770.json`
- SHA256:
  `300d1488352ee1eab758b87bfc8d5b11e189024d3fc43dc05a1c9f5af4bf9457`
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
  `target\fsv\deepseek_context_refresh_20260703-142044\provider-current\deepseek-api-verify-20260703-142351-428.json`
- SHA256:
  `0052a3a1ba189cf21f9711089641e8b7a89363b6fa2dd34d266a66bdae1f2951`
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
  `target\fsv\deepseek_context_refresh_20260703-142044\missing-path-edge\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-142354-262.json`,
  SHA256 `8722aeb39f9bc017ad959b1b20a00d317aaf095fd59641c53816e90a26fa9816`,
  status `failed`, error `INFISICAL_VERIFY_GET_FAILED`.
- Invalid secret name:
  `target\fsv\deepseek_context_refresh_20260703-142044\invalid-secret-edge\infisical-secret-verify-1BAD_SECRET_NAME-20260703-142354-877.json`,
  SHA256 `296ac58445e341967a397d31762a74d6344d8a61c3859cf3627f8effd7147ed3`,
  status `failed`, error `INFISICAL_VERIFY_INVALID_SECRET_NAME`.
- Legacy model id:
  `target\fsv\deepseek_context_refresh_20260703-142044\legacy-model-edge\deepseek-api-verify-20260703-142354-906.json`,
  SHA256 `cad79b85b5037a180a293faea068c9d7a994d585e5c62c1904102453a6d6f4f1`,
  status `failed`, error `DEEPSEEK_VERIFY_INVALID_MODEL`.

Latest Synapse/source-of-truth readback:

- Synapse session `dd4956d1-b40b-43a9-8469-aa420547e0da` ran the verification
  commands, read the physical reports from
  `target\fsv\deepseek_context_refresh_20260703-142044`, and wrote
  `target\fsv\deepseek_context_refresh_20260703-142044\synapse-manual-fsv-summary.json`
  with SHA256
  `ffd20d0682b8a919b57b1eec5fefeea6cf984aed1f049511314ffa57aa53d56a`.
- Readback confirmed each case created exactly one additional persisted report,
  every expected status/error code was observed, the Infisical run command is
  documented, the no-provider-key-hunt rule is documented, raw secret printed
  flags are false, and DeepSeek-key-shaped matches are `0` across `AGENTS.md`,
  this context file, and the new FSV report tree.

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
