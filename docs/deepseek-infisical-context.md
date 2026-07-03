# GameEditor DeepSeek Infisical Context

Updated: 2026-07-03. Latest source-of-truth verification: 2026-07-03
15:37 America/Chicago.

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

No provider key hunt: use Infisical only unless the operator explicitly asks for
provider-side rotation in the current conversation.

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
  `target\fsv\deepseek_doctrine_refresh_20260703-153744\infisical-happy\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-153745-162.json`
- SHA256:
  `6c058cf34246f499788d769ca3c9fc40334069178cd7dfea1abd37085155989e`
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
  `target\fsv\deepseek_doctrine_refresh_20260703-153744\provider-current\deepseek-api-verify-20260703-153748-649.json`
- SHA256:
  `31e9337ce1dbc66543a6248780d21306d687abca0ead23ac88cc6ac7d9deca43`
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
  `target\fsv\deepseek_doctrine_refresh_20260703-153744\missing-path-edge\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-153751-892.json`,
  SHA256 `eda59e9de7a9b9d8ff1be01509129af7ba6d4f16913c2a564ec5873d416446ae`,
  status `failed`, error `INFISICAL_VERIFY_GET_FAILED`.
- Invalid secret name:
  `target\fsv\deepseek_doctrine_refresh_20260703-153744\invalid-secret-name-edge\infisical-secret-verify-1BAD_SECRET_NAME-20260703-153753-068.json`,
  SHA256 `4615ff0f5e5f1b36c4e1c53ea6f906b2f008112d315ba2f940bc6553d9f09223`,
  status `failed`, error `INFISICAL_VERIFY_INVALID_SECRET_NAME`.
- Legacy model id:
  `target\fsv\deepseek_doctrine_refresh_20260703-153744\legacy-model-edge\deepseek-api-verify-20260703-153753-419.json`,
  SHA256 `c9938a1cfe22dba8758ac6ffe7b21ae9c7ab5a38b6020da7973dc3af53808104`,
  status `failed`, error `DEEPSEEK_VERIFY_INVALID_MODEL`.

Latest Synapse/source-of-truth readback:

- Synapse shell job `019f29b3-9c98-7c92-8006-82489b54001a` ran the current
  happy path, provider check, and edge cases. Synapse shell job
  `019f29b4-e237-7f63-b076-58c3c289e22a` then separately read the physical
  reports from disk and wrote the corrected summary
  `target\fsv\deepseek_doctrine_refresh_20260703-153744\synapse-manual-fsv-summary-corrected.json`
  with SHA256
  `97dbf1a582d014420250040f347e01e9c9cc6493897216b44d03aa13be1d03c4`.
- The current verification tree is
  `target\fsv\deepseek_doctrine_refresh_20260703-153744`. It contains one current
  Infisical happy-path report, one current provider report, and one report for
  each edge case listed above.
- Readback confirmed the current Infisical report passed with direct and
  injected value hashes matching, the provider report failed closed with HTTP
  `401`, all three edge cases started with `0` reports and ended with `1`
  persisted report, raw secret printed flags are false, and
  DeepSeek-key-shaped matches are `0` across `AGENTS.md`, `docs`, `scripts`,
  `crates`, and the current FSV tree.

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
