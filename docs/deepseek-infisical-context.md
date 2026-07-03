# GameEditor DeepSeek Infisical Context

Updated: 2026-07-03. Latest source-of-truth verification: 2026-07-03
16:03 America/Chicago. Latest doctrine refresh: 2026-07-03 17:36 -05:00.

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

## Explicit Rotation Only

The current key is already stored in Infisical. Future agents must not rotate it,
search for another key, or ask the operator for the key again unless the
operator explicitly requests provider-side rotation in that same conversation.

If explicit rotation is requested, keep the same Infisical project id,
environment, path, and secret name. Do not put the raw key in command-line
arguments, shell history, repo files, screenshots, persisted temporary files, or
issue text. Use an operator-approved secure Infisical write path for that run,
then immediately run `scripts\verify-infisical-secret.ps1` and
`scripts\verify-deepseek-api.ps1`. Update #1343 only with sanitized report
paths, hashes, status codes, request ids, model ids, and error codes.

## Future Agent Contract

For any future GameEditor DeepSeek work, use this exact operating model:

1. Treat Infisical as the source of truth. The secret is already stored at the
   project id, environment, path, and name above.
2. Do not ask the operator for the key again and do not open DeepSeek provider
   key pages unless the operator explicitly asks for provider-side rotation in
   the current conversation.
3. Verify secret-manager state with `scripts\verify-infisical-secret.ps1`
   before wiring, testing, or debugging code that needs DeepSeek.
4. Run every key-consuming command through the documented `infisical run`
   command so `GAMEEDITOR_DEEPSEEK_API_KEY` exists only in that child process.
5. Use only the documented OpenAI-compatible DeepSeek chat-completions contract:
   bearer auth, base URL `https://api.deepseek.com`, endpoint
   `/chat/completions`, and model id `deepseek-v4-flash` or
   `deepseek-v4-pro`.
6. Verify provider acceptance separately with `scripts\verify-deepseek-api.ps1`.
   A passing Infisical check is not provider proof.
7. Update #1343 with sanitized report paths, hashes, HTTP status, request id,
   model, and failure code. Never include raw key material.

Implementation must fail closed. Missing/empty env var, Infisical failure,
non-2xx provider response, non-JSON provider body, missing response id/model,
missing `choices[0].message.content`, missing token usage, or sentinel mismatch
must produce explicit structured errors and sanitized logs. Do not add local
fallback text, alternate providers, `.env` discovery, mock keys, fake responses,
legacy model ids, or tests that pass without the real Infisical-injected key
when the behavior under test requires DeepSeek.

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
  `target\fsv\deepseek_doctrine_refresh_20260703-160334\infisical-happy\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-160334-506.json`
- SHA256:
  `44e70a893d592a1080310b3e55acdaec2284049e0264bff08947d476c851abf2`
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
  `target\fsv\deepseek_doctrine_refresh_20260703-160334\provider-current\deepseek-api-verify-20260703-160339-418.json`
- SHA256:
  `357fb301bf4a1643fc5111d6cc4952b4de24d2f36a663245002380b2d51e5a10`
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
  `target\fsv\deepseek_doctrine_refresh_20260703-160334\missing-path-edge\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260703-160353-541.json`,
  SHA256 `b2842a61273592a94dddd09420824510acc1f3f2e959d43fb72893598429431f`,
  status `failed`, error `INFISICAL_VERIFY_GET_FAILED`.
- Invalid secret name:
  `target\fsv\deepseek_doctrine_refresh_20260703-160334\invalid-secret-name-edge\infisical-secret-verify-1BAD_SECRET_NAME-20260703-160408-109.json`,
  SHA256 `1d1a95f15b3d0e2903c6f7fa761578188f73f229210e4bfe99a8f6e8a0ede47d`,
  status `failed`, error `INFISICAL_VERIFY_INVALID_SECRET_NAME`.
- Legacy model id:
  `target\fsv\deepseek_doctrine_refresh_20260703-160334\legacy-model-edge\deepseek-api-verify-20260703-160413-893.json`,
  SHA256 `de2fb6c4319ab7cb97140c56e606a0c842a995e585fc492d043cd2c1ea6cb441`,
  status `failed`, error `DEEPSEEK_VERIFY_INVALID_MODEL`.

Latest Synapse/source-of-truth readback:

- Synapse shell job `019f29cb-417d-75e0-a740-b4274ce43cf6` ran the current
  Infisical happy path and provider check. Synapse jobs
  `019f29cb-8bce-75e1-9cfb-066a76123c04`,
  `019f29cb-c49e-7ae0-883c-12338e807a70`, and
  `019f29cb-db56-7420-8387-39905a533387` ran the fail-closed edge cases.
  Synapse job `019f29cd-10b5-77b3-bb82-a7cda7d31fc6` then separately read
  the physical reports from disk and wrote
  `target\fsv\deepseek_doctrine_refresh_20260703-160334\synapse-manual-fsv-summary.json`
  with SHA256
  `702616802394fca62b996924db1ba824dde81d177324814f4bff22cd8a48aaf1`.
- The current verification tree is
  `target\fsv\deepseek_doctrine_refresh_20260703-160334`. It contains one current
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
