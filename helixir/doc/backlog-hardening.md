# Backlog hardening worklist

Updated: 2026-12-02. This is an execution checklist, not a release verdict.

## Current status: v0.18.1 preparation (2026-12-02)

The operator has authorized preparation and management of the public patch
release on `codex/release-0.18.1`, including reviewed commits and publication
after the release checks pass. Server, client and web package versions are
aligned to 0.18.1. The candidate notes and status live in `v0.18.1/`.

The November 7 local rollout is complete: the 193-query backend and patched
native pair passed isolated functional/quality checks, a final bounded
diagnostic memory observation, a verified fresh backup/old-engine restore,
and actual installed-native/fresh-gateway MCP acceptance. A Codex restart
subsequently restored the existing chat connection after the gateway restart.
Moodmeter remains stopped until a separate operator request. Old rollback
artifacts are retained. The dated sections below preserve earlier preparation
states and failed attempts; they are not current claims that rollout is pending.

Public publication is still pending. Fresh model-free helper tests pass;
engine/application/package and source-bound memory checks are being refreshed.
All generative tests and bookkeeping remain DeepSeek-only with fallback off.
On 2026-12-02 the operator confirmed Cerebras funds are exhausted and requested
Cerebras-as-speed/DeepSeek-as-budget guidance in the README and documentation.
The v0.18.1 criterion therefore permits explicitly declared DeepSeek coverage,
with fallback disabled and unchanged resource/identity protections. New schema-2
public evidence binds the same provider/model to both primary and repeat;
earlier diagnostic reports are not relabelled as fresh acceptance.
Existing loopback service-environment edits are retained, but comprehensive
corporate-proxy acceptance and control-plane feature work remain deferred.

## Historical grooming and verification record

Release preparation found and corrected a separate emulator contract drift
tracked in #193: the count guard expected 192, collection updates were
misclassified as objects, and nested `ToN` predicates were mistaken for outer
projections. The guard remains strict at 193. Golden and HTTP tests now cover
pair-response arrays, active-controversy node arrays, scalar updates,
missing-source errors, idempotence and preservation of other directed pairs.
The corrected native matrix passed all 23 stages; earlier failed/interrupted
runs remain preserved. A stale local compiler binary was rebuilt from current
fork source before accepting the separate 193-query generation/Cargo check.

The current objective is to stabilize the existing product. Training-dataset
export needs a separate research stage after this work; no dataset format or
generation pipeline is being introduced here. Corporate proxy remediation and
control-plane alignment remain deferred at the operator's request.

## Active order

**Security prerequisite — [#183](https://github.com/nikita-rulenko/Helixir/issues/183):
disable upstream payload-bearing telemetry.** Engine and CLI exporters are
removed behind inert compatibility hooks; legacy settings cannot reactivate
them, and gateway request bodies are no longer collected for reporting.
Model-free policy and maintained-fork tests pass. Live old/new replica
acceptance passed on a checksummed cold copy: a local TCP-only detector
received 10 connections from the old image and zero from the patched image,
including successful and deliberately failing queries with legacy
`metrics=true`. The detector never read payload bytes; the database's internal
Docker network had no external route. A fixed-destination ingress relay
provided host access without adding an external network to the database.
One DeepSeek-only MCP write increased memory count from 6715 to 6716; both
direct lookup and semantic search found it after planned database/gateway
restarts. RBAC remained enabled/active with an unchanged policy hash, and
all 57 scalar schema-census counts were nondecreasing. Resource guards,
OOMs and unexpected restarts were zero; only the test environment was stopped,
with volumes, backup and private evidence preserved.
Two original release/LTO backend builds hit the
85% compiler-memory guard (2.5 and 3 GiB builder caps); both are failed build
evidence, not OOMs or runtime-test results. A separately labelled no-LTO
diagnostic build passed functional replica acceptance, not a
release or #177 memory verdict. Production image and start time remained
unchanged during those replica checks. On 2026-11-05 the operator subsequently
authorized a backup-first production rollout and manual MCP acceptance;
deployment and release remain pending their safety gates. Historical successful disclosure and
a causal link to #177 are not established.

1. **Implementation verified; integration pending — [#180](https://github.com/nikita-rulenko/Helixir/issues/180):
   reject invalid FastThink indices atomically.** Validate all parent/support
   indices before graph or lifecycle mutation, including a vacant slot that
   would alias the next inserted node. Return MCP INVALID_PARAMS; cover add,
   recall, conclude, unchanged state and a subsequent valid request. Verified:
   pre-fix regression failure, two focused regression passes, all 390 library
   tests, all-target check, strict Clippy and diff whitespace check. Source
   changes remain uncommitted and undeployed; keep the issue open until
   integration and publication.
2. **Automated recovery covered; integration pending — [#179](https://github.com/nikita-rulenko/Helixir/issues/179): complete
   gateway boot-recovery evidence.** Review the existing uncommitted
   transport-first patch and initialization guard. Automate backend-down
   discovery followed by backend recovery in the same process. The new
   `make test-gateway-boot` exercises actual HTTP discovery, auth, failed
   reads, recovery in the same MCP session, background bootstrap completion
   and malformed FastThink requests. It runs in `make test` and both CI test
   jobs. Existing hot-reload and single-ingest-worker tests remain applicable.
   Full all-target tests, strict Clippy, four Python probe/HTTP regressions,
   documentation lint and diff checks pass. Actual client-before-Docker reboot
   and release integration remain separate acceptance items.
3. **In progress — [#177](https://github.com/nikita-rulenko/Helixir/issues/177): attribute
   retained HelixDB heap.** Use PROFILING.md: checksummed restored volume,
   independent disposable daemon, identical trace, original allocator, 85%
   abort, cold/post-workload/ten-minute-idle measurements. Startup index
   buffering is a hypothesis, not an established cause. Fix only the measured
   owner and add a quiescent-memory regression; a watchdog restart is recovery,
   not proof of a fix. The harness now supports a guarded 600–3600-second
   quiescent phase and rejects anonymous retention above
   `max(2 * cold_baseline, 512 MiB)` before reset. Model-free harness tests pass.
   A fresh checksummed copy was measured on a separate loopback daemon:
   6715 memories; cold + 600s idle stayed at 21.13 MiB anon. A full daemon pass
   (910 queries, two successful DeepSeek trial writes) + 600.13s idle finished
   at 91.49 MiB anon, below the 512 MiB bound. Peak database current was
   128.53 MiB; workload measured RSS peak was 253.27 MiB. Three census routes
   stayed below 32 MiB anon. One admin graph snapshot peaked at 195.75 MiB
   anon and settled at 48.97 MiB after 30s. All probes had zero OOMs, restarts
   and guard aborts; checksums and clean restores were verified. The temporary
   daemon was stopped without deleting backup, volume or private evidence.
   The 1.6–2 GiB retained mapping was NOT reproduced. Trial writes
   must use DeepSeek only, with Cerebras fallback disabled.
   Model-substituted diagnostic measurements do not constitute production-model
   release evidence. Those measurements preceded the ownership attribution
   and implementation described below; they did not establish a root cause.
4. **Implementation verified locally; integration pending — [#167](https://github.com/nikita-rulenko/Helixir/issues/167): report
   watchdog ownership correctly.** Installed launchd/systemd watchdogs must
   not appear stopped merely because a detached-process PID file is absent.
   Seven deterministic tests cover managed, detached, stale, missing and
   service-manager failure states. The old installed CLI reported stopped;
   the new CLI identifies the active launchd owner without a PID file or a DB
   connection. No service changes were made. Source is uncommitted and
   undeployed; Linux live acceptance and release integration remain pending.
5. **Closed — [#172](https://github.com/nikita-rulenko/Helixir/issues/172): verify
   the existing backup-directory fix and reconcile its issue.** Source already
   shares the resolver and the live health projection reports backup age.
   Default/explicit-directory and archive-age tests pass in the full suite.
   Commit 3001899 is an ancestor of published v0.18.0. Live health reports a
   numeric backup age. Evidence is posted on the issue; GitHub confirms
   `state=closed`, `state_reason=completed` on 2026-11-05.

## Ownership and transaction stabilization (#177, #189)

Local branch: `codex/helixdb-property-leak-fix`; uncommitted and undeployed.
The specific property-value leak is attributed: heap-backed values survived
the raw bump lifetime. Request `Arena` ownership now recursively drops them on
reset/destruction and partial-construction failure. Ten original-mimalloc
regressions verify live allocation cleanup. This does not attribute the whole
production heap to that one path.

Full regression also exposed an independent, pre-existing LMDB writer-handoff
race (#189). A minimal vendored `lmdb-master3-sys` 0.2.5 patch retains the root
writer mutex through spill/remap cleanup. Deterministic original-source
controls fail while the patch passes on macOS and Linux; linked `heed3` tests
cover nested/aborted/empty transactions, snapshots and reopen integrity. The
native engine library passes 1431 tests with 16 pre-existing ignored, and
twelve fresh mixed read/write stress processes pass. Inherited strict-fork
Clippy debt (#188) and eight broken documentation examples (#190) remain
separate, visible failures; neither is suppressed.

### Preproduction acceptance in progress (2026-11-06)

- [x] Native Helixir: 402 library tests, 30 CLI tests, all-target check and
  strict all-target Clippy pass without source drift.
- [x] Fresh maintained CLI reports 2.3.5 and checks all 192 current HQL queries;
  generated handlers use `Arena`, and Cargo resolves the local LMDB patch.
- [x] Build the exact pinned-Rust release backend without LTO/allocator or
  configuration reductions; record source, binary and image identities.
  Rust 1.88, original mimalloc and fat LTO compiled successfully. Candidate
  image is `sha256:1c861019a46bf5a921fbfb97853b11a38579131a8a9f5d4ee4431836e44c598a`;
  the exported image and contained binary have independently checked hashes.
  The first combined build/package report remains failed because its sampler
  raced a planned container stop; separately verified packaging passed without
  recompilation. Compiler/container/whole-VM guards were not crossed.
- [x] On isolated copies, verify MCP semantics, RBAC, census and persistence
  through planned database/gateway restarts.
  The exact release candidate passed the 23/23 stdio MCP liveness oracle,
  selected-evidence fast commit (3765 ms) and the zero-callback telemetry
  control. The matrix then stopped at the NLI SUPPORTS test: its new export-job
  fixture was neutral for the pinned local model, not an observed router fault.
  Preserve that failed run. A plain qualified entailment fixture now asserts
  model confidence before fact writes and explicitly drops the precondition
  session before the real router loads its model; fresh integration is pending.
  The subsequent matrix passed all four release E2Es, including local NLI and
  charter blocking, plus HTTP backend-down discovery/recovery. Natural quality
  acceptance then exposed an oracle bug: raw `Memory.id` is a Helix node ID,
  whereas MCP `memory_ids` contain public `Memory.memory_id` values. Logs
  confirm distinct 900/90 facts with ADD/CONTRADICT and a verified dispute; the
  test compared different ID domains. Correct the test and preserve its failed
  evidence; remaining natural quality assertions have not yet completed.
  The corrected run passed the distinct-value checks and then stopped at the
  open-dispute oracle. That private test had hard-coded `user_id=Codex` for a
  Cursor reader, although controversy intentionally excludes the reader's own
  authorship. The next frozen harness uses the actual reader identity and
  requires applicable facts to be present before checking dispute visibility;
  model-free regressions cover both mistakes. Neither required runtime changes.
  The frozen v5 matrix subsequently passed in one uninterrupted 91.30-second
  run: all 23 MCP tools, four release E2Es, HTTP backend-down fail-closed
  discovery and same-session recovery, all 31 natural quality assertions,
  selective recall, positive/negative roster authorization and authoritative
  farewell. All eight natural writes reported DeepSeek; fallback was disabled.
  Zero legacy telemetry callbacks, OOMs, unexpected restarts or guard failures
  were observed. Both databases and the temporary gateway were stopped;
  volumes and previous failed evidence were preserved. Planned-restart
  persistence, census and RBAC on restored data are covered by the two
  continuous workload runs below, not inferred from an empty quality fixture.
- [x] Repeat guarded workloads and full ten-minute idle measurements against
  the same candidate; verify read-pressure cleanup separately.
  The first release-backend/DeepSeek workload passed (173.84 seconds), with
  13.68 MiB anonymous memory after 600.152 seconds on the native monotonic
  clock and no guard/OOM/restart failures. However, a roughly 5.8-hour
  wall-versus-monotonic discrepancy means host suspension interrupted the
  observation window. Preserve that report as functional evidence, not proof
  of a continuous ten-minute idle interval; two fresh continuity-guarded
  repeats were required and have now completed below.
  The #191 fix now rejects clock discrepancies and stalled sampling instead
  of accepting suspended observations. Six added model-free regressions and
  all 80 memory-harness contracts pass. Fresh continuous repeat 1 passed:
  600.088 seconds monotonic / 600.085 seconds wall idle, final anonymous
  memory 38.09 MiB, zero guards/OOMs/restarts, unchanged RBAC policy and all
  57 census fields preserved through a same-volume restart. A fresh restore
  matched the original baseline. Continuous repeat 2 also passed with the same
  immutable trace: 600.128 seconds monotonic / 600.120 seconds wall idle,
  final anonymous memory 13.65 MiB and no clock/resource failures. The pressure
  comparison remains pending; no faithful/Cerebras release verdict follows
  from these DeepSeek-only observations.
  A ten-read old-image calibration completed without any model calls and left
  census/RBAC unchanged. The fixed comparison workload is 200 sequential
  `getAllMemories` reads per image, chosen conservatively from post-workload
  cgroup measurements, not the under-sampled one-second peak. The identical
  old/new pressure runs still require their full idle observations.
  Both fixed-N200 pressure runs subsequently completed with identical
  5,261,995-byte responses and no model calls. After continuity-verified
  600-second idle intervals, the old image retained 623,292,416 bytes anon and
  correctly failed the 512 MiB retention bound; the fixed candidate retained
  20,910,080 bytes and passed. All 57 census fields and RBAC policy matched
  after workload, same-volume restart and fresh cold restore for both images.
  There were no OOMs, unexpected restarts or resource-guard failures. This is
  a bounded old/new reproduction of retained memory, not attribution of every
  historical production allocation or a Cerebras canonical-gate pass.
- [ ] Preserve rollback artifacts and report readiness before production work.

The operator permits a temporary 4 GiB compiler cap with the 85% guard;
database/workload limits remain 3 GiB/1 GiB. Additional whole-VM headroom
protection applies to the compiler. Production and Docker Desktop settings are
unchanged. All test writes use DeepSeek with fallback disabled, including the
final preproduction check, by explicit operator choice. Report this coverage
as DeepSeek-only: neither Cerebras behavior nor the existing Cerebras-pinned
canonical release gate is established by extrapolation. Do not rewrite frozen
release evidence or label a substituted-model diagnostic result as its pass.

Provider incident: three agent bookkeeping operations after earlier functional
runs mistakenly used the default Cerebras-backed memory connection. Their
results explicitly identify Cerebras; they are not DeepSeek test-workload
evidence. This was disclosed to the operator. Direct generative memory
mutations are now prohibited for delegated workers; only the coordinator's
verified DeepSeek wrapper may capture final outcomes. The operator-reported
total token expenditure has not been independently attributed to these calls.

## Independent semantic audit follow-up (#184–#187)

Implemented on `codex/memory-quality-184-186`; source remains uncommitted and
undeployed. Production was not restarted or reconfigured. Existing dirty
backlog changes were preserved. These issues stay open until integration and
publication.

- **#184 — verified on synthetic real MCP writes:** NLI and residual LLM
  inferred contradictions receive a shared, bounded semantic-context check
  before persistence. Distinct Kestrel/Zephyr measurements produced no false
  dispute; same-project measurements at pool 16 versus pool 64 coexisted.
  A genuine same-run Orion 900 ms versus 90 ms conflict remained present.
  Structured logs identified NLI proposals rejected on context and a genuine
  NLI proposal accepted. Unit tests cover both proposal origins. This does not
  establish universal model accuracy or repair historical edges.
- **#185 — verified with cached and fresh readers:** the existing HQL route
  filters unresolved edges in both directions, without changing full history.
  Cache hits refresh controversy. Owner-approved preference reversal retained
  superseded history but no settled controversy; a separate unresolved incoming
  graph-fixture control stayed visible.
- **#186 — verified with selective evidence:** additive `recalled_facts`
  exposes exact index/source/content/score/annotation mapping with text caps.
  Selecting one recall does not select siblings; no evidence does not fall
  back to all recalls. Real commit created exactly one selected SUPPORTS edge,
  a second principal read the conclusion, scratch stayed ephemeral and another
  principal could not inspect the session.
- **#187 — operator-approved extra fix:** the first live attempt exposed a
  cosine 0.997 false NOOP of 90 ms against 900 ms. That failed attempt is
  preserved. Non-identical facts now enter semantic single/batch decisions;
  byte-identical and novel gates remain model-free. The clean second run
  preserved both values and their genuine dispute. Paraphrases can now cost a
  model call, intentionally favoring correctness over the unsafe optimization.

Final evidence: 19 live checks and seven DeepSeek-only natural writes on a
fresh isolated maintained DB; 402 library tests, 30 CLI tests, enabled all-target
integration contracts, strict Clippy, fmt, docs, diff and the 60-case ignored
E2E inventory pass. Four existing opt-in E2E suites were strengthened; the
entailment-with-dead-LLM oracle now tests SUPPORTS, since inferred disputes
require working context verification. Opt-in E2E suites were compiled but not
run as a full matrix. No Cerebras calls were configured. Backend image uses
the original allocator with a separately labelled no-LTO diagnostic profile,
not a faithful release-memory verdict. Test containers and daemon were stopped;
private evidence and disposable data remain recoverable.

## Completion rules

New static security finding — [#192](https://github.com/nikita-rulenko/Helixir/issues/192):
`resolve_contradiction` reaches trusted low-level mutation helpers without an
actor-aware RBAC decision. Existing authorized-resolution and roster-denial
checks do not cover this separate path. No unauthorized production mutation
was attempted. Keep the current backend candidate immutable while completing
memory acceptance; discuss a separate actor-aware fix and denied-path tests
before declaring overall release readiness. The operator subsequently approved
including this separate fix before rollout. The implementation now requires
write authorization for both stored records in the same security domain, and
an additive pair-scoped HQL query leaves unrelated disputes untouched. Thirteen
new model-free regressions pass; the full native suite passes 415 library and
30 CLI tests, all-target check, strict Clippy and formatting. The maintained
2.3.5 CLI accepts all 193 queries. Fresh release artifacts and disposable live
MCP/HQL verification are pending; the previous 192-query candidate and its
memory results remain preserved as evidence of that earlier source only.
Fresh native release binaries and all six selected release E2E executables
subsequently compiled successfully, without warnings or source drift. The
first actual 193-query Linux release compile then stopped at the whole-VM
reserve guard: 1,067,499,520 bytes available versus the required 1 GiB.
Builder/outer memory remained below their 85% bounds, and no OOM occurred.
No new backend image was produced, so new live #192 and final-artifact memory
acceptance have not run. The stopped builder/cache and failed evidence are
preserved; the temporary operator-approved Moodmeter pause was reversed, with
all three original containers running and healthy. Production was not deployed,
restarted or reconfigured. Further building needs a separately agreed memory
arrangement, not another retry with weakened guards.
This is pre-existing behavior,
not an attributed regression from the ownership fix.

Operator follow-up on 2026-11-05: this single-user host needs CLI and MCP, not
the browser control plane. `helixir control-plane uninstall` removed the web
container and supervisor login service, preserving tokens and a private copy of
the service definition. The gateway stayed active and MCP memory recall passed;
the production database image, start time and restart count were unchanged.
Four obsolete stopped containers were removed without `-v`; their images,
named volumes, data binds, backups and the current isolated builder were kept.
No disk-space or release-readiness claim follows from container removal.

Instruction sync: root/integration agent guidance, the packaged memory skill,
MCP cognitive protocol, tool and parameter descriptions now explain selective
FastThink evidence, source excerpts/weakness/supersession and active disputes.
The four operator-named local artifact folders are root-ignored.

- Preserve pre-existing local proxy, gateway, watchdog and private-artifact
  edits; review each issue's diff independently.
- Do not equate a source fix, a green unit test, deployment and publication.
  Record those states separately in issue updates and Helixir memory.
- Do not close an issue whose acceptance criteria still lack evidence.
- Commits, pushes and PR creation require the operator's explicit instruction
  under AGENTS.md; local implementation and verification proceed independently.

## Coverage assessment for this branch

| Contract | Evidence | Remaining need |
|---|---|---|
| Invalid FastThink indices do not mutate state | Session tests, RBAC-enabled handler tests, actual HTTP error/recovery | No extra duplicate unit tests needed for this fix |
| MCP exists before DB readiness and recovers | HTTP test in normal test target and Linux/macOS CI; same process/session; bootstrap readiness | Real desktop login ordering remains a host acceptance check |
| Failed/concurrent initialization is safe | Library fixture: failure, concurrent recovery, exactly one ontology load | Included in full library/all-target checks |
| Auth and reload stay correct | Backend-down HTTP bearer denial; existing auth/reload/worker tests | Release integration still required |
| Release probe cannot pass a tool error | Explicit error-flag regression and accepted success variants | No semantic-read claim from a model-free probe |
| Watchdog lifecycle status reflects its owner | Seven CLI tests in Linux/macOS CI; read-only live launchd comparison | Live Linux/systemd acceptance and release integration remain pending |
| Retained heap after ten-minute idle | Ownership regressions, two continuous daemon repeats and identical N200 old/new reads: 594.42 versus 19.94 MiB anonymous retention, with census/RBAC/restart checks | Recheck the final #192 artifact separately; this bounded reproduction does not attribute every production allocation or pass the Cerebras-pinned canonical gate |
| Contradiction review cannot bypass write rights | Thirteen new model-free regressions and full native suite; new disposable MCP/HQL contract typechecked | Execute against the rebuilt 193-query backend before rollout |

## Deferred

- #178 corporate proxy packaging; #161 control-plane/runtime alignment.
- #176 historical Context reconciliation: backup-first migration after the
  resource investigation; do not delete history to reduce memory pressure.
- #131 Windows bootstrap, #12 schema representation cleanup, #96 write-cost
  research and draft PR #181 require separate scopes.
- Training-dataset research: determine what the governed graph can uniquely
  produce, including provenance and corrected knowledge, before selecting
  pairs/dialogues or other export contracts.
