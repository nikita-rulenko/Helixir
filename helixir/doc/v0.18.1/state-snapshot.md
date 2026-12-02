# v0.18.1 release snapshot

> Prepared 2026-12-02. Publication status is recorded by the tagged Release workflow.

## Candidate surface

- Full-host package: `helixir` 0.18.1
- Agent-only package: `helixir-client` 0.18.1
- MCP: 23 tools, two prompts and three resources
- Maintained engine: HelixDB v2.3.5 with vendored LMDB lifecycle correction
- Persistence: 22 node types, five vectors, 30 edge types, 193 HQL queries
- Permanent graph-backed RBAC and memory charter retained
- Default generation route unchanged; test/bookkeeping budget remains
  DeepSeek-only with fallback disabled

## Completed source qualification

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
  physical endpoint direction. The fresh successor passes all 63 executions
  (61 unique tests), including that stronger case on its first attempt.
- [x] Fresh release-built maintained CLI 2.3.5 validates and compiles exactly
  193 HQL handlers using owned arenas. Collection/scalar UPDATE serialization
  is checked against the generated code.
- [x] Full applicable isolated E2E: 63/63; optimized MCP: 2/2.
- [x] Operator selected DeepSeek-only validation; schema-2 evidence now
  requires explicit matching provider/model coverage in primary and repeat.
  Diagnostics are not silently relabelled, and memory/identity guards remain.
- [x] Owner decision recorded: long memory primary/repeat and idle observation
  checks are waived for this tag. No fresh memory-pass aggregate is claimed;
  see `memory-check-waiver.json`. Extended #177 verification remains open.
- [x] Secret/private-artifact review and clean reviewed commits; release PR #194
  is merged into `main`.
- [x] Candidate branch CI, including native macOS/Ubuntu, frontend/browser,
  strict Clippy, documentation, MSRV and package contracts, passes.
  The #197 successor ed5be18 also passes all ten CI jobs.

## Package and publication record

The tagged [Release workflow](../../../.github/workflows/release.yml) validates
all five native targets, Homebrew lifecycle on both Mac architectures, APT
client/RBAC behavior and the Linux systemd gateway before publishing. The same
run binds server archives to the maintained backend image/source and publishes
package channels. Its completed status and artifacts are the authoritative
publication record; this source snapshot precedes that run.

Earlier non-publishing qualification attempts retained their failed status:
GitHub could not allocate hosted Mac runners, while allocated native jobs
completed successfully. These infrastructure failures are not relabelled as
successful full package acceptance. Native architecture assertions are retained.

## Existing evidence and limitations

The November local deployment passed five isolated release E2E cases, 31
natural semantic assertions, persistence/RBAC checks and a continuous
600-second diagnostic read-pressure observation. The final anonymous database
memory was 40,460,288 bytes after 200 large reads. This bounded result does not
prove every workload or replace the public release memory gate.

The 2026-12-02 readiness check found production available with zero recorded
OOMs/unexpected restarts; that point-in-time check is not a continuous soak.
The old v0.18.0 public evidence is stale and cannot certify this candidate.
No v0.18.1 memory acceptance run was performed. The owner explicitly waived
that gate; the checked-in exception binds the current source and successful
functional report digests without presenting them as memory evidence.

Issue #161 is triaged as P2: the old local schema drift is resolved and its
57 census fields were rechecked; optional UI/doctor acceptance remains open
and explicitly deferred. P2 issues #188/#190 remain visible exclusions, not
silently passing checks.
