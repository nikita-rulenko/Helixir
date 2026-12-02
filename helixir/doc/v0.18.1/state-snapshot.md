# v0.18.1 candidate snapshot

> Unreleased preparation snapshot, 2026-12-02. Not a completed release verdict.

## Candidate surface

- Full-host package: `helixir` 0.18.1
- Agent-only package: `helixir-client` 0.18.1
- MCP: 23 tools, two prompts and three resources
- Maintained engine: HelixDB v2.3.5 with vendored LMDB lifecycle correction
- Persistence: 22 node types, five vectors, 30 edge types, 193 HQL queries
- Permanent graph-backed RBAC and memory charter retained
- Default generation route unchanged; test/bookkeeping budget remains
  DeepSeek-only with fallback disabled

## Release checklist

- [x] Inventory existing changes on an isolated release branch; preserve them.
- [x] Align server/client/web manifest and lockfile package versions.
- [x] Fresh model-free helper checks: 128 plus twelve ONNX-fetcher tests pass;
  ignored-E2E inventory: 61.
- [x] Fresh maintained-engine native regression: 1431 library tests, ten
  ownership regressions, three writer-handoff integrations, selected arena
  doctest, CLI/index/gateway checks and twelve fresh stress processes pass.
- [x] Fresh native application/client/mock matrix: 23 stages pass; 415 library,
  30 CLI, eleven client and 38 unique emulator tests plus gateway recovery.
  Application/client/mock formatting, all-target checks, strict Clippy and
  rustdoc pass. This does not claim clean inherited engine-fork lint/doctests.
- [x] Structural follow-up #197: all 419 library and 30 CLI tests pass.
  The first full live run is retained as 62/63 passes; its failed fixture
  assumed that any two facts provided independent structural endpoints.
  The corrected live fixture requires an independent target fact and checks
  physical endpoint direction. Fresh live successor acceptance is pending.
- [x] Fresh release-built maintained CLI 2.3.5 validates and compiles exactly
  193 HQL handlers using owned arenas. Collection/scalar UPDATE serialization
  is checked against the generated code.
- [ ] Full applicable isolated E2E and package/service acceptance.
- [x] Operator selected DeepSeek-only validation; schema-2 evidence now
  requires explicit matching provider/model coverage in primary and repeat.
  Diagnostics are not silently relabelled, and memory/identity guards remain.
- [ ] Fresh source-bound primary/repeat memory evidence and public aggregate.
- [ ] Secret/private-artifact review and clean reviewed commits.
- [x] Candidate branch CI, including native macOS/Ubuntu, frontend/browser,
  strict Clippy, documentation, MSRV and package contracts, passes.
  This is the earlier candidate; the #197 successor still needs fresh CI.
- [ ] Green non-publishing release-validation workflow.
- [ ] Immutable tag, release assets, backend descriptor/source archive and
  package-channel publication verified.

## Existing evidence and limitations

The November local deployment passed five isolated release E2E cases, 31
natural semantic assertions, persistence/RBAC checks and a continuous
600-second diagnostic read-pressure observation. The final anonymous database
memory was 40,460,288 bytes after 200 large reads. This bounded result does not
prove every workload or replace the public release memory gate.

The 2026-12-02 readiness check found production available with zero recorded
OOMs/unexpected restarts; that point-in-time check is not a continuous soak.
The old v0.18.0 public evidence is stale and cannot certify this candidate.
No v0.18.1 public memory aggregate exists yet.

Issue #161 is triaged as P2: the old local schema drift is resolved and its
57 census fields were rechecked; optional UI/doctor acceptance remains open
and explicitly deferred. P2 issues #188/#190 remain visible exclusions, not
silently passing checks.
