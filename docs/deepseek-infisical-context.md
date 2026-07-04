# GameEditor DeepSeek Infisical Context

Updated: 2026-07-04. Latest source-of-truth verification: 2026-07-04
01:40 -05:00. Latest doctrine refresh: 2026-07-04 01:40 -05:00.

## Source Of Truth

Infisical is the only source of truth for the GameEditor DeepSeek key. The key
is already settled there; future agents must not return to the DeepSeek
provider/API-key pages to find, copy, compare, or replace it unless the operator
explicitly asks for provider-side rotation in the current conversation.

On 2026-07-03, the operator-provided key was rotated to the same Infisical
source of truth. Later operator-provided values, including the 2026-07-04
value, were written through the same wrapper and matched the existing stored
hash. The post-rotation direct-read, injected-process read, and real DeepSeek
provider reports all pass. Treat Infisical storage/injection and provider
acceptance as settled unless a future verification run regresses.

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
issue text. Put the value in a process environment variable for that owned run
and call `scripts\set-infisical-secret-from-env.ps1`; it writes the value to
Infisical through a named pipe and persists only a sanitized report. This
Infisical CLI version can echo the raw secret in `secrets set` output, so do
not call raw `infisical secrets set KEY=value` or capture unsanitized set
output. Then immediately run `scripts\verify-infisical-secret.ps1` and
`scripts\verify-deepseek-api.ps1`. Update #1343 or the active issue only with
sanitized report paths, hashes, status codes, request ids, model ids, and error
codes.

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
7. Update #1343 or the active issue with sanitized report paths, hashes, HTTP
   status, request id, model, and failure code. Never include raw key material.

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
6. If DeepSeek returns HTTP 401, update #1343 or the active issue with
   sanitized evidence. Do not hunt for a different key or open provider key
   pages unless the operator explicitly asks for rotation.

## Verification Commands

Run the presence and injection check first:

```powershell
scripts\verify-infisical-secret.ps1
```

For an explicit operator-requested rotation, place the new value in a process
environment variable for that owned shell and run the named-pipe wrapper:

```powershell
scripts\set-infisical-secret-from-env.ps1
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
  `target\fsv\deepseek_rotation_20260704-014038\after-infisical\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260704-014044-288.json`
- SHA256:
  `6cd53183c9a75af8ca1e5460133c4465d2087e814e5478c66ae54337b7a83adf`
- Status: `passed`
- Secret source: project id `c2d7e44c-d7d1-4b27-aa23-2ed5a97fa0b5`,
  environment `prod`, path `/gameeditor`, name
  `GAMEEDITOR_DEEPSEEK_API_KEY`
- Sanitized readback: present, non-empty, direct Infisical read and injected
  process value hashes match, value length `35`, hash prefix `539228bca0bb`,
  and neither the direct read nor injected process printed the raw secret
- CLI readback: `infisical version 0.43.96`

Latest Infisical write readback:

- Report:
  `target\fsv\deepseek_rotation_20260704-014038\infisical-set-wrapper\infisical-secret-set-GAMEEDITOR_DEEPSEEK_API_KEY-20260704-014043-323.json`
- SHA256:
  `0708aeabc0523674ab896e5a8e53a2f76ec522c2ae81f82346128b4b19db0621`
- Status: `passed`
- Sanitized readback: wrapper set exit code `0`, value length `35`, hash prefix
  `539228bca0bb`, raw key not in command line, the submitted value matched the
  stored Infisical value, and Infisical CLI set output contained the raw value
  but the wrapper sanitized it and did not persist it. The Infisical CLI
  reported `SECRET VALUE UNCHANGED`.

Latest DeepSeek provider acceptance readback:

- Report:
  `target\fsv\deepseek_rotation_20260704-014038\provider-after-rotation\deepseek-api-verify-20260704-014046-621.json`
- SHA256:
  `92fc37caa31614df47b3707aec395d0d43471c51438b20f7f4c23b7b5e942d0d`
- Status: `passed`
- Error: none
- HTTP status: `200`
- Endpoint: `https://api.deepseek.com/chat/completions`
- Model: `deepseek-v4-flash`
- Sanitized provider readback: exact sentinel `GAMEEDITOR_DEEPSEEK_OK`,
  response schema accepted, positive token usage, and `raw_secret_printed=false`.
- Interpretation: Infisical is settled, injection works, and DeepSeek accepts
  the stored operator-provided key.

Latest fail-closed edge readbacks:

- Missing Infisical path:
  `target\fsv\deepseek_rotation_20260704-014038\missing-path-edge\infisical-secret-verify-GAMEEDITOR_DEEPSEEK_API_KEY-20260704-014050-163.json`,
  SHA256 `85bb8453b8aa66d6f7bd7bdde2fc0b3ee09cedbfebd7f570890849ae681e7a57`,
  status `failed`, error `INFISICAL_VERIFY_GET_FAILED`.
- Invalid secret name:
  `target\fsv\deepseek_rotation_20260704-014038\invalid-secret-name-edge\infisical-secret-verify-1BAD_SECRET_NAME-20260704-014050-978.json`,
  SHA256 `31535d7272da4fad6b0ac7759a9d4d1530e3d5c21428d32cadda27ac0a0848db`,
  status `failed`, error `INFISICAL_VERIFY_INVALID_SECRET_NAME`.
- Legacy model id:
  `target\fsv\deepseek_rotation_20260704-014038\legacy-model-edge\deepseek-api-verify-20260704-014050-997.json`,
  SHA256 `182238107f3a58f8ec7a2da642f8aa0cf3ff76d661cf01a3d538265ce6ab6ca3`,
  status `failed`, error `DEEPSEEK_VERIFY_INVALID_MODEL`.

Latest Synapse/source-of-truth readback:

- Synapse shell job `019f2bdb-93f8-7be2-85ae-f98e94b680b5` ran the latest
  before/write/after/provider checks and all three fail-closed edge cases. The
  job metadata recorded only `GAMEEDITOR_DEEPSEEK_ROTATION_KEY` as an
  environment variable name, redacted the long PowerShell command argument, and
  persisted command/status evidence under Synapse shell-job storage.
- The current verification tree is
  `target\fsv\deepseek_rotation_20260704-014038`. It contains before/after
  Infisical reports, the wrapper set report, one provider report, one report
  for each edge case listed above, and the manual summary.
- Manual source-of-truth summary:
  `target\fsv\deepseek_rotation_20260704-014038\manual-rotation-fsv-summary.json`
  with SHA256
  `390de262564fc3f865029ee73a8df435618dc1057ff07122da2abd5d34c49f1a`.
- Readback confirmed the latest submitted value hash is `539228bca0bb`, direct
  and injected value hashes match, the provider report passed with HTTP `200`
  and exact sentinel `GAMEEDITOR_DEEPSEEK_OK`, the three edge reports persisted
  expected fail-closed error codes, raw secret printed flags are false, and
  DeepSeek-key-shaped matches are `0` across tracked source/docs/scripts plus
  the current FSV tree.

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
does not prove DeepSeek accepted the key. The latest provider verification now
passes. A future DeepSeek HTTP 401 must fail closed and be tracked with
sanitized evidence until a provider-valid key is explicitly rotated into the
same Infisical source of truth.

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
