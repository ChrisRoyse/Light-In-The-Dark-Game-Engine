# ADR 1670: Stable Content Identities And Atomic Canon Generations

Status: proposed

Issues: #1670, #1630, #1455

## Context

The first Ashen Reach area corpus used source-history names in identifiers,
display fields, and cross-area references. A rename therefore changed identity,
could strand references, and had no complete ledger that proved every graph
node was originalized. The corpus also remains compiled under `cfg(test)`, so a
test-store round trip is not a production editor source of truth.

## Decision

- Every world, area, region, and named road receives an opaque immutable ID.
  Display names, canonical slugs, and original lore are mutable attributes;
  references use only the immutable ID.
- Entry lifecycle is explicit. Active entries exactly cover the current source
  inventory. Removed source identities remain as tombstones with empty
  player-facing fields so IDs can never be silently reused.
- One closed, versioned ledger must exactly equal the source inventory. Unknown
  fields, missing/extra identities, duplicates, normalized presentation-name
  collisions, empty lore, and source-corpus names in player-facing fields are
  hard errors with record and field diagnostics.
- Publication stages a content-addressed immutable generation, reads it back
  independently, and switches one active-manifest row last. Every generation
  embeds and is content-addressed with its exact source-inventory and
  forbidden-name validation context. Historical generations remain readable
  under their own closed context while the candidate must match the publisher's
  current context, so additions and tombstone removals remain possible.
  Persisted bytes are semantically revalidated on every read, not merely hash
  checked. A bounded cross-process lock and expected-generation check serialize
  publishers. Failed staging or a stale publisher cannot expose partial state.
- The canonical Calyx Aster engine-content-panel vault is the runtime/editor
  source of truth. Checked-in JSON is migration input and Markdown is derived
  review evidence; neither supersedes the active manifest and referenced rows.
- Schema upgrades require an explicit migration. Deserialization defaults,
  legacy-name lookup, inferred identities, and fallback generations are
  forbidden.

## Rationale

Godot's ResourceUID design demonstrates why references should survive resource
renames and moves. JSON Schema 2020-12 and Serde closed-object controls prevent
typos from becoming silently ignored data. Unicode NFC supplies one binary form
for canonically equivalent strings; schema v1 restricts identity slugs to ASCII
kebab-case and display names to a closed printable ASCII grammar. Unicode names
require a future explicit normalization schema rather than silent folding. These
sources inform the boundary without becoming runtime dependencies:

- <https://docs.godotengine.org/en/stable/classes/class_resourceuid.html>
- <https://json-schema.org/draft/2020-12/draft-bhutton-json-schema-01>
- <https://serde.rs/container-attrs.html>
- <https://www.unicode.org/reports/tr15/>

## Verification

Manual #800 FSV must bind Synapse to the live editor, print the active manifest
before and after publication, independently read every referenced Aster row,
and inspect the content browser. Empty input, one missing plus one extra source
identity, a normalized name collision, a forbidden source name, and a stale
expected generation must all leave the prior manifest and active rows
unchanged. A valid rename must preserve the immutable ID while changing the
generation, fingerprint, persisted display name, and live UI readback.
