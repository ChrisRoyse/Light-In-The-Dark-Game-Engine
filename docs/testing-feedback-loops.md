# Testing feedback loops

The development loop has two deliberate test boundaries:

- Every commit runs formatting/ratchet checks and only the default-feature unit
  tests for directly changed packages listed in
  `scripts/default-unit-test-packages.txt`.
- Every push runs production compilation, golden paths, ordinary integration
  targets, selected FSV example checks, Clippy, and cargo-deny. The exhaustive
  edge-case suites are available through `scripts/pre-push-gate.ps1 -FullTests`.

The unit-test registry is enforced by `scripts/check-unit-test-boundary.ps1`.
Adding an un-gated `#[test]` or `#[tokio::test]` module outside the registry is
intentional work: either add it to the small commit surface, or gate it behind
the package's `full-tests` feature. This keeps edge coverage available without
silently making every commit compile the monolithic editor/engine test graph.

The editor-MCP crate keeps `litd-engine` optional and enables it only for
`full-tests`; an unconditional dev-dependency would make a small unit test pull
Wasmtime, Candle, and the full engine graph.

Useful commands:

```powershell
pwsh -File scripts/test-unit-commit.ps1
pwsh -File scripts/check-unit-test-boundary.ps1
pwsh -File scripts/pre-push-gate.ps1 -ChangedOnly -BaseRef origin/main
pwsh -File scripts/pre-push-gate.ps1 -FullTests
```
