# Test design

> _Reflects `v0.18.0` plus unreleased backlog and LMDB lifecycle regressions (2026-11-06). The release inventory below was last verified: 2026-08-25._

## 1. Stance

Coverage is **contract-driven**, not percentage-driven. Pure policy,
validation, projection and orchestration code is exercised with fast unit
tests; HelixDB snapshot behavior, HQL, MCP transport, model adapters, browser
flows and package installation use progressively heavier integration gates.
The goal is evidence at the boundary that can actually fail, with special
weight on contracts that could corrupt memory, leak RBAC scope, expose a secret
or make recovery destructive.

This document captures the current state, the contracts worth guarding, and
the gap between the two.

## 2. Current inventory

> _The catalogue below is the original v0.3.1 baseline. As of v0.5.0 the surface
> is far larger — see the current numbers immediately under it._

```
Tests (v0.3.1 baseline):

   ✔ 52 unit tests, all passing                    helixir/src/**/*.rs
   ✔  1 integration test (ignored by default)      helixir/tests/hive_memory_e2e.rs
   ✔  1 bash smoke script                          helixir/tests/test_hive_queries.sh
```

**Current (`v0.18.0`):** 386 library unit tests plus CLI tests
(`cargo test --all-targets`) and **60 ignored HELIX_E2E tests in 46 files** in
`helixir/tests/*_e2e.rs` (mcp_*, read_path,
clotho/lachesis/atropos, daemon, swarm, nli_antimerge, reasoning_extraction,
negative_inputs, …). E2E are opt-in and are not implied by an ordinary green
`cargo test`; record the provider, database fixture and date whenever claiming
a live run. The manual recipes live in the suites' module docs. Run unit tests:
`cargo test --lib` from `helixir/`.

### Canonical ignored-E2E matrix

`tools/e2e_manifest.json` is the machine-readable inventory for every ignored
test under `helixir/tests/*e2e.rs`. Each test owns an execution topology,
ingest-buffer mode, RBAC actor/group environment, prerequisites and cleanup
strategy. `tools/e2e_matrix.py --check` discovers the Rust tests independently
and fails on missing, stale, duplicate or changed-ignore entries; `make
test-e2e-manifest` runs that check plus its Docker-free deterministic tests.

The runner never targets the production HelixDB port `6970` and requires the
operator to opt into an isolated database with `HELIXIR_E2E_DISPOSABLE=1`.
Before a current-schema run it proves through `helixir rbac status --json` that
RBAC is enabled and active, `HELIXIR_RBAC_ACTOR` is a global admin, and
`HELIXIR_E2E_GROUP` exists. It injects those identities into library and MCP
fixtures, clears `HELIX_LLM_FALLBACK_CHAIN`, and enables or removes
`HELIXIR_INGEST_BUFFER` per test so suites cannot inherit a conflicting mode.
Tests assigned to another topology are reported as explicit `SKIP` rows.

Every live matrix run receives one disposable `CARGO_TARGET_DIR`; the runner
disables incremental/debug-heavy test artifacts, refuses to start without the
configured retained disk headroom plus cache allowance, checks target size and
free space after every test, and removes the directory on success, failure or
interruption. The defaults retain 20 GiB and cap the per-run target at 24 GiB;
operators may tighten them with `HELIXIR_E2E_MIN_FREE_GIB` and
`HELIXIR_E2E_MAX_TARGET_GIB`. Initial/final free space and peak target size are
printed into the captured gate log. This prevents the canonical matrix from
growing the repository's shared `helixir/target` cache.

Run the current-schema matrix only against a disposable, already bootstrapped
instance:

```bash
HELIXIR_E2E_DISPOSABLE=1 HELIX_HOST=127.0.0.1 HELIX_PORT=16969 \
HELIXIR_RBAC_ACTOR=codex HELIXIR_E2E_GROUP=default \
python3 tools/e2e_matrix.py --run --topology current-schema
```

The RBAC bootstrap suite owns three destructive states. Give each scenario a
separate empty database; never reuse one store between commands:

```bash
HELIXIR_E2E_DISPOSABLE=1 HELIX_HOST=127.0.0.1 HELIX_PORT=16969 \
python3 tools/e2e_matrix.py --run --topology fresh-store --fresh-scenario fresh
# Recreate an empty database, then repeat with legacy-upgrade and interrupted-legacy.
```

`client-gate` entries remain owned by `tools/pre_release_client_gate.sh`, which
creates and destroys their database and network. The matrix can select them
inside that disposable environment with `--topology client-gate`; it does not
create Docker resources itself.

The refactor-audit lifecycle coverage includes optional gateway-auth policy,
FastThink generation pinning across hot reload, and the invariant that two
consecutive runtime-generation publications retain one process-owned ingest
worker while swapping its `ToolingManager`.

Unreleased backlog regressions (#179/#180, verified 2026-11-05) add
`make test-gateway-boot` to the Linux/macOS test jobs. It launches isolated
loopback gateway and bounded HelixDB mock processes with a private temporary
configuration and no real credentials or production state. The test initializes
MCP while the backend is absent, checks all 23 tools and bearer rejection,
requires a real memory call to fail, then starts the backend and requires
read recovery without reinitializing the MCP session or restarting the
gateway. It also sends invalid FastThink parent/support indices over HTTP,
checks INVALID_PARAMS and unchanged session state, then proves valid requests
still succeed. Model URLs point only to the disposable backend.

The test waits for background bootstrap completion separately from successful
direct reads. A library regression fails initialization once, then races two
initializers and proves one successful ontology bootstrap; a later initialize
call performs no additional health or ontology work.

Session-level tests additionally guard vacant-next-index aliasing, edge count,
depth and activity-time preservation. MCP handler tests keep RBAC enabled and
exercise invalid recall before memory search. The model-free release probe
now rejects `isError` tool results rather than printing a false-green `ok`.
These tests do not substitute for an actual macOS login/client-before-Docker
reboot, real-database compatibility, or retained-heap profiling under
PROFILING.md.

The gateway CLI separately renders shell-free launchd and systemd service
definitions and asserts immediate start, keepalive/restart policy, persisted
bind/auth arguments and safe escaping. A release host smoke must start the
promoted binary through its managed service, prove a single listener, restart
the service, and repeat MCP initialize, tool discovery, heartbeat and read-only
recall before an HTTP-wired client is considered reboot-safe.

The immutable release workflow performs that smoke on the packaged
`helixir-linux-x86_64.tar.gz`, not on `target/`: a privileged Ubuntu 24.04
container boots a real systemd user manager with linger, installs durable
configuration, starts the gateway twice, restarts the whole user manager and
requires automatic recovery with exactly one listener. The final negative
phase keeps an HTTP listener alive outside `helixir-gateway.service` and proves
that `helixir gateway status` fails because a reachable port is not evidence of
a reboot-safe owner. The bounded `helixdb-mock` is sufficient for Linux
transport and model-free call coverage; the adjacent disposable
`client-quality-gate` owns semantic RBAC read/write, while production macOS
reboot recall remains separate live evidence.

Swarm lifecycle coverage separates logical principals from execution
instances: principal-aware heartbeat is idempotent, cannot silently re-parent
an existing instance, accepts only bounded non-terminal progress labels, and
requires no memory write. Family projection counts concurrent instances
separately, while farewell of one instance leaves active siblings and their
logical principal online. Legacy rows with no `principal_id` use longest known
principal-prefix matching only in presentation projections (MCP swarm status
and the administrator control plane), never in authorization or persistence.

The issue #89 resource regression is additionally guarded by live, disposable
HelixDB soaks over a cold backup. Memory and content-key hot paths use secondary
indices reconstructed once at startup, and the maintained compiler must return
collections for bulk updates without collapsing them to one object. SearchV
high-water retention must stay inside the managed 3 GiB envelope and Hygieia
must restart the disposable container before OOM without losing the volume.
The canonical on-call daemon test must also complete every due stage in
one pass inside that envelope: corpus size is a scalar `COUNT`, PMI membership
uses ID-only projections, and one bounded category topology is reused for every
seed. The one-way RBAC migration may perform only two projected memory-ID
passes. `tools/memprobe.py --dump-to` captures private checksummed arena dumps
and `--analyze-dump` reports structural repetition without emitting recovered
data. The live RBAC cache suite performs 1,000 revision checks and then proves
that a committed grant and revocation invalidate the process cache immediately.

Release-blocking memory attribution follows the root
[`PROFILING.md`](../../PROFILING.md) contract. The standalone Rust
`helixdb-mock` generates its route registry from the checked-in HQL contract and
must cover every query exactly once with the same HelixDB v2.3.5 top-level
envelopes and missing-lookup errors. Its fixtures are bounded and deterministic;
unknown Rust-only routes remain errors so schema/client drift cannot become a
false-green compatibility shim. A registry test scans every literal
`execute_query*` call under `helixir/src` and fails when Rust names a route that
is absent from `queries.hx`; `health` is the sole transport-level exception.
`make check-memory-boundary` runs formatter,
Clippy, unit/golden tests, the symbolized profiling build and the Docker-free
harness contract tests in CI.

The public release-evidence fingerprint covers the complete `helixir/src`
runtime plus its Cargo, charter, schema, maintained-HelixDB and harness inputs.
Git-ignored host artifacts are excluded, so the same tracked candidate has one
source identity in a developer checkout, Actions checkout and source archive.

`make test-helixdb-fork` additionally proves existing-node index reconstruction
is restart-idempotent, the reader pool defaults to two workers per core, bulk
indexed `UPDATE` preserves scalar versus collection response shapes, and the
release image compiler cannot silently fall back to upstream sources.

Unreleased #183 extends that target with no-export policy tests. The engine
facade must discard events without converting or serializing their payloads,
work without a Tokio runtime, and leave no background flush task even after
concurrent calls. CLI tests cover absent/malformed/legacy settings, forced-off
loading without file rewrites, no-runtime sender construction/shutdown, and
refusal to enable basic/full reporting. Replica network setup rejects an
external-routing Docker network before resetting any disposable target.
These model-free tests do not replace live old/new network detection and
write/read/restart acceptance on a checksummed disposable database copy.
That acceptance passed on 2026-11-05 using a separately labelled no-LTO
diagnostic backend: old image 10 detector connections, patched image zero;
one DeepSeek-only MCP write remained readable by direct query and semantic
search after planned DB/gateway restarts. RBAC enabled/active and its policy
hash were preserved; all 57 census scalars were nondecreasing. This is
functional privacy/persistence evidence, not a faithful release-memory pass.

Mixed MCP/raw-HQL acceptance must keep the two ID domains explicit. A raw
`Memory` node's `id` is the Helix node ID used by edge endpoints;
`Memory.memory_id` is the public identifier returned in MCP `memory_ids`.
Compare public IDs with raw `memory_id`, and resolve a public ID through
`getMemory` before comparing raw edge endpoints. Comparing raw node `id` with
an MCP identifier produces a false missing-fact verdict even when persistence
and contradiction creation succeeded.

The live differential lane replays one immutable, redacted trace first against
the bounded mock and then against a cold real v2.3.5 copy. Workload and database
memory are sampled in separate cgroups, the run aborts at 85% of the configured
limit, and only the uninstrumented faithful lane can determine a release
verdict. CPU/heap profilers run afterward against the already implicated
process; diagnostic allocators can explain retention but cannot turn a failing
faithful run green. The harness refuses production port `6970`, non-loopback or
non-disposable Docker, shared workload/database containers, stale identities,
and public artifact paths.

Unreleased #177 coverage adds an opt-in `quiescence_seconds` scenario field
(600–3600 seconds). Before starting the workload, the harness records cold
database anonymous memory. After a successful workload and profiler shutdown,
it keeps the same database running under the normal OOM/restart/85% guards for
the entire idle window, independently of the workload timeout. Only then does
it enforce `anon <= max(2 * cold_anon, 512 MiB)` and reset the target. Missing
anonymous accounting fails closed. JSON reports include the baseline, bound,
final measurement, wall/monotonic elapsed time, maximum clock discrepancy,
sampling gap, continuity validity and verdict; TSV rows identify quiescent
samples. Unreleased #191 rejects wall/monotonic discrepancies above five
seconds or sampling gaps above `max(5 seconds, 3 * sampling interval)`;
both clocks must complete the full idle interval. A suspended host or stalled
observer invalidates the observation, not the datastore. Model-free regressions
also cover hidden suspension, backward clock steps, cumulative drift, stalled
sampling/capture and a small clock skew that must not shorten the interval.
Other regression tests cover retained-heap failure despite a
successful workload, the inclusive bound, guard abort, missing accounting,
failed-workload skip and the ordering of idle observation before reset. Legacy
traces without this field remain peak-only evidence, not proof that #177 is
resolved.

The unreleased #177 ownership fix adds `helixdb/helix-db/tests/property_ownership.rs`
to `make test-helixdb-fork`. Ten synthetic original-mimalloc tests inspect live
allocation addresses rather than RSS: positive control, constructor cleanup,
repeated decode/reset, recursive array/object/key cleanup, copied views and
registry growth, partial iterator errors, length-mismatch unwinding, truncated
bincode, node/edge/vector wire compatibility, and native LMDB reads before/after
reopening the store. A compile-fail arena doctest additionally prevents reset
while a property reference remains in use. These tests neither change the
allocator nor use LLM providers or production data. They prove the specific
ownership regression, not the fraction of the current production heap it owns
or compliance with the full faithful/quiescence release gate.

Native validation on 2026-11-05/06 first exposed a separate LMDB invalid-free
abort (#189). Fresh-process controls reproduced its stack before the arena fix
(two of three runs) and after it (one of three); these small samples establish
pre-existence, not failure rates. The maintained `lmdb-master3-sys` 0.2.5 patch
now retains the root writer mutex until spill and remap cleanup finish.
`helixdb/helix-db/tests/lmdb_writer_handoff.rs` checks the exact pinned C source
using a diagnostic-only controlled interleaving fixture: the SHA-verified
original fails in all four commit/abort/remap cases and the patched source
passes. A third test exercises the actually linked `heed3` API: nested commit
and abort, parent abort, empty commit, stable read snapshots, exact row counts
and persisted values after closing/reopening. These synthetic tests require no
LLM provider or production data; fixture hooks never enter engine builds.
An isolated Linux ARM64 C matrix also passes all sixteen cases: patched versus
SHA-verified original source, pthread versus explicit POSIX-semaphore locking,
and the four commit/abort/remap modes. The patched eight cases preserve the
successor; the eight original-source controls detect the violation. Disposable
containers use no network or production mounts and are removed afterward.

With both fixes, the unfiltered native library suite passes **1431 tests,
zero failures, 16 pre-existing ignored**, and twelve fresh-process repetitions
of the original mixed read/write stress pass. The ten original-mimalloc
ownership regressions, arena compile-fail doctest, workspace/all-target check
and 74 memory-harness contracts also pass. An obsolete default-worker assertion
was corrected from eight to the already released two. The complete doctest
command still has eight broken, pre-existing examples (#190; eight pass and
three were already ignored); strict Clippy remains blocked by inherited
diagnostics (#188). No failures are suppressed. These native diagnostic results
do not claim a production deployment or a faithful/quiescence release pass.

Unreleased #167 watchdog CLI coverage uses deterministic launchd/systemd output
fixtures for running, stopped, missing, failed, incomplete and unavailable
manager states. Nested launchd counters cannot supply the owning service PID.
The Linux/macOS test matrix runs both library and `helixir` CLI tests.
Detached-process tests distinguish running, stale, absent and invalid PID state
without probing an invalid PID. A read-only local macOS check additionally
proves the new CLI recognizes a running LaunchAgent without any detached PID
file, even when the database endpoint is deliberately unavailable. Live
systemd integration remains a Linux host acceptance check.

Unreleased #184–#187 add consumer-quality regressions. Context-adjudication
fixtures require the same subject, conditions and incompatibility for both
NLI and LLM proposals, preserve genuine conflicts and non-conflict relations,
reject malformed/duplicate/missing verdicts and bound batching. FastThink
fixtures cover exact fact/index/source mapping, Unicode excerpt caps, weak and
superseded annotations, reserve limits, actor isolation, sibling exclusion and
empty evidence. Controversy tests cover both HQL directions, retained history
and refreshed cached projections. Decision tests prove non-identical numeric,
negated, entity-changed and unit-changed facts cannot take cosine-only NOOP,
while byte-exact and novelty gates remain model-free and single/batch semantic
paths are exercised. Real semantic acceptance uses DeepSeek only on a fresh
isolated maintained database; these fixtures alone are not semantic proof.

NLI is part of every build. Unit coverage verifies host-variant digest
availability and the contradiction/paraphrase readiness contract; installer
coverage requires NLI download before doctor, and doctor fails closed when the
model is missing. CI runs the same full NLI-enabled surface on Ubuntu and macOS.

The persistent embedding-cache contract is covered separately: provider,
endpoint, revision, dimension and epoch produce isolated namespaces; startup
keeps the newest unique entry/byte-bounded set; malformed, foreign and
wrong-dimension rows fail safe; durable clear survives restart; an orphaned
temporary snapshot cannot replace the last valid cache; and concurrent store
handles cannot interleave JSONL records during append or compaction. Diagnostics
assert hits, misses, bytes, compactions and invalidations without exposing raw
memory text or vectors.

Package-distribution CI renders the Homebrew formula from release-style
checksums, validates Ruby syntax, builds byte-identical Debian packages twice,
checks package metadata and runtime-resource layout, builds both Debian
architectures, assembles an ephemeral APT repository, and verifies its
`InRelease` signature while rejecting tampered metadata. The contract installs
an older indexed version, upgrades it through APT, and proves that purge keeps
user state. Release Linux binaries use an Ubuntu 22.04 build container and a
symbol-version gate so the native archive and derived packages keep a Debian
12/Ubuntu LTS-compatible glibc baseline; release validation clean-installs both
architectures on both supported distribution families before publication.
The v0.18.1 candidate also tests the official NuGet ONNX fetcher with twelve
offline cases: fixed versions/checksums, all five native layouts, loader aliases,
licenses, bounded HTTPS downloads, unsafe archive/output rejection and failure
cleanup. These fixtures protect staging; real model inference and ABI gates
still validate the compiled packages.
The same fixture builds `helixir-client` independently for `amd64` and `arm64`,
compares deterministic package hashes, installs it from the signed APT index,
and asserts that the thin package contains its binary plus canonical
instructions but no `helixir-mcp`, schema, ONNX runtime, database or model
assets. The client crate covers URL normalization, non-secret profiles,
identity validation, instruction merge preservation and JSON registration;
the pre-release client gate compiles a fresh HelixDB image, creates a local APT
index, installs the package with `apt install helixir-client` inside two clean
Debian containers, and connects both containers concurrently through one real
gateway. It proves distinct principal/owner profiles, idempotent concurrent
enrollment of one shared principal, canonical skill/`AGENTS.md` installation,
and repeatable client doctor results. From a separate client container and
network namespace, a deterministic MCP wire smoke uses the gateway's explicit
host and port for initialize, tool discovery, bounded onboarding, a FastThink
write and search read-back; the same probe must reject the HelixDB port as an
MCP gateway. A model-free live graph contract then
assigns one principal to two isolated groups and proves wrong-group write
denial, distinct dedup fingerprints, and exact memory visibility for both
different owners and one owner writing into different groups. The same
disposable database then proves that charter C2/C4 blocks direct and
pipeline-level update/supersession of immutable seeds and raw inputs.

The Docker-heavy client gate must run on an entirely disposable daemon. Local
invocation fails closed when the daemon has any existing container or volume;
use a dedicated VM or Docker context and explicitly set
`HELIXIR_CLIENT_GATE_DISPOSABLE_DOCKER=1`. GitHub-hosted release runners make
the same assertion because their daemon exists for one job only. The safety
preflight also checks daemon liveness again at every stage boundary and its
model-free tests cover both an initially unavailable daemon and loss after a
successful preflight. Run it with `make
test-pre-release-client-preflight` without creating containers.

When a successful workflow artifact cannot cross the Actions blob transport,
`tools/build_dogfood_candidate.sh` is the exact-source fallback. It is allowed
only on an explicitly disposable, empty Docker daemon; it fails before
compilation below 4 GiB RAM or without explicit memory and 2 GiB swap
assertions. The explicit memory value is intersected with the daemon report
because a nested Docker daemon can report its parent VM instead of its own
cgroup ceiling. The HelixDB builder is rewritten in the generated, ignored
workspace to use one Cargo job. The control plane is compiled with the same
limit from a `git
archive` of the exact candidate commit, so ignored release payloads cannot
inject stale binaries or web assets. The script then exports checksummed ARM64
HelixDB and control-plane archives for the backup rehearsal. `make
test-dogfood-candidate-preflight` tests these resource and daemon-ownership
failures without starting Docker.

Homebrew cannot be qualified in a Linux container: Docker Desktop on macOS
runs Linux containers in a VM. The release workflow therefore installs the
unpublished `helixir` and `helixir-client` formulae together on native Apple
Silicon and Intel macOS runners. It proves disjoint executable ownership,
server-resource absence from the thin client, canonical client instructions,
and both formulae's test/reinstall/uninstall lifecycle while preserving user state. Docker image
publication and release creation depend on both the APT/RBAC gate and these
native Homebrew jobs; a failed package lifecycle cannot produce a release.
Container publication reuses those same ABI-gated Linux archives. A native
runner for each architecture packages both runtime images without compiling
Rust in Docker or under QEMU; the architecture-specific NLI model and the
single shared frontend build are workflow artifacts. Per-target/per-architecture
BuildKit GHA scopes retain the small immutable packaging layers across warm
releases. Only after both architecture jobs succeed does the manifest job move
the immutable release tag and `latest` together, keeping the post-native-build
container budget below 20 minutes.

The v0.15 control plane adds a separate browser contract. Every API route is
covered by the same persistent browser-token and graph-backed global-admin
middleware. Unit contracts additionally reject mismatched Origin/Host pairs and
cross-site fetch metadata while keeping bearer-authenticated non-browser clients
possible; the router caps JSON bodies at 1 MiB and returns stable problem codes
without projecting internal RBAC/planner errors;
projection parsers tolerate HelixDB's wrapped/null response shapes. Automated
Playwright gates cover Chromium, Firefox, WebKit and a mobile Chromium viewport,
the complete plan/apply/verify journey, fail-closed admin isolation, WCAG
serious/critical findings, responsiveness and bounded polling. Manual live
browser smoke additionally covers all six navigation surfaces, searchable/paginated RBAC
registries and mutations, reserved-workspace guards, graph identity/workspace
filters, node inspection and zoom controls, group/author clusters, admin-only
`MOIRAI_DERIVED_FROM` witness rendering, expandable evidence ledgers, the
Hygieia resource/journal bridge, RBAC permission simulation, offline-presence pruning,
typed Moirai/Hygieia lifecycle operations, remote database/embedding choices, and the
installer mutation preview. The production
container is also checked as non-root, read-only, capability-free, and
`no-new-privileges`. Token tests prove private atomic creation, strict container
failure for absent or malformed secrets, stable browser reuse across requests,
authenticated-URL capture, and the explicit HTTP 401 recovery signal. Live smoke
must additionally reload the same browser tab after two container restarts.
Installer-operation coverage injects failure into every required action, proves rollback,
replays SSE strictly after its cursor, rejects a changed-plan resume, redacts
sensitive event/report detail on disk, and reopens a running journal as an
explicit resumable interruption. Shared-installer tests additionally prove that
CLI and browser adapters converge on the same `InstallerService`, plan/debug
projections never disclose provider secrets, conflicting MCP registrations need
explicit replacement consent, and every concrete executor module remains within
the 500-line source budget. Stewardship tests additionally cover write-only
secret rendering, allowlisted settings patches, complete cross-field validation,
vault path confinement, exact restore confirmation, frontend review-before-write,
and disabled recovery actions for non-managed databases.

`tools/control_plane_soak.py` performs authenticated polling against the real
overview, access, memory-field, Moirai and Hygieia projections while sampling
the container working set. The release budget is at most 96 MiB growth; the
v0.15.0 release run completed 100 live reads with 0.3 MiB peak growth.

`tests/rbac_e2e.rs` is an ignored, enabled-state live contract. It never turns
RBAC off. It covers federated fingerprint equality, isolated-group inequality,
materialized common visibility, viewer denial, detach-with-history, future
isolation, historical in-place update denial, join backfill, cleanup, and the
invariant that RBAC remains enabled.

`tests/rbac_bootstrap_e2e.rs` additionally seeds the pre-v0.14.2 generated
forms (`MEMORY_RELATION/SUPPORTS` and `BECAUSE reasoning_id=lachesis-stitch`),
then verifies that upgrade reifies them under `moirai`, removes ordinary-graph
bridges, preserves unrelated generic relations, restores embedding parity, and
denies the compatibility `default` groupadmin.

### Representative unit contracts

Exact per-module counts are intentionally omitted: they drift without saying
whether an architectural boundary is protected. The repository-wide totals
above come from the current runner; this table maps stable contracts to their
owners.

| Area | File | Contract focus |
|---|---|---|
| Config | `src/core/config.rs` | Environment layering, defaults and validation. |
| Search modes | `src/core/search_modes.rs` | Default, parsing and token-cost estimates. |
| Event-time windows | `src/core/time_window.rs` | Inclusive RFC3339/date bounds, open sides and malformed-input behavior. |
| Search result projection | `src/toolkit/mind_toolbox/search/dispatch*` | Separate flashback allowance, raw/atom family collapse and superseded-history labelling. |
| Levels (deploy ordering) | `src/core/levels/utils.rs` | Deployment order, dependencies and accumulated schema. |
| Event bus | `src/core/events/bus.rs` | Handler delivery. |
| DB client | `src/db/client.rs` | Explicit and environment-backed construction. |
| LLM decision | `src/llm/decision/engine.rs` | Builder and scoped cross-owner decision branches. |
| LLM extractor | `src/llm/extractor.rs` | Typed extraction-result serialization. |
| LLM factory | `src/llm/factory.rs` | Provider/fallback construction and the Cerebras `gpt-oss-120b` pin. |
| Helixir client | `src/core/helixir_client/` | Construction, configuration and administrative facade boundaries. |
| Chunking manager | `src/toolkit/mind_toolbox/chunking/manager.rs` | Chunk eligibility and multilingual splitting. |
| Ontology mapper | `src/toolkit/mind_toolbox/ontology/mapper.rs` | Fixed-type mapping and normalization. |
| Reasoning engine | `src/toolkit/mind_toolbox/reasoning/engine.rs` | Semantic relation mapping and reasoning trails. |
| Temporal scoring | `src/toolkit/mind_toolbox/search/onto_search/temporal.rs` | Freshness and event-time parsing. |
| Score combiner | `src/toolkit/mind_toolbox/search/smart_traversal/scoring.rs` | Cosine, combined rank and temporal freshness. |
| Utils | `src/utils.rs` | Unicode-safe truncation. |
| Installer and stewardship | `src/installer/` | Shared CLI/browser service, three backend topologies, mandatory models, transaction journal, secret-safe projections, settings and guarded backup/restore. |
| CLI onboarding | `src/bin/helixir/` | Stable parsing, RBAC operator reuse, remote-embedding probes, registration conflicts and redaction. |
| Thin remote client | `../helixir-client/` | MCP handshake/tool compatibility, bounded onboarding admission, non-secret profile, backup-safe client registration, canonical instructions and client-scoped doctor. |
| Module budget | `tests/module_budget.rs` | Every maintained Rust source under `src/` stays at or below 500 lines. |
| Physical schema lifecycle | `src/schema_inventory/tests.rs` | Exact HQL declaration parity, lifecycle evidence, real E2E references, census-query coverage and checked documentation projection. |

### Integration / E2E

- `helixir/tests/hive_memory_e2e.rs::hive_cross_user_collective_link_e2e`
  — marked `#[ignore]` and targets only a disposable live HelixDB. It writes
  two exact author-level memories with one scoped fingerprint and proves the
  physical consensus projection reports two holders. LLM extraction is kept
  outside this invariant because wording variance changes the input rather
  than the Hive result. The full MCP/LLM path remains covered by
  `mcp_multi_consumer_e2e::multi_consumer_collective_invariants`, including
  collective visibility, consensus collapse and personal isolation.
- `helixir/tests/test_hive_queries.sh` — bash script poking HelixDB queries
  directly. Not invoked from `make test`.
- `helixir/tests/client_rbac_scope_e2e.rs` — deterministic disposable-DB
  contract with no LLM, NLI or embedding calls. It is invoked by
  `tools/pre_release_client_gate.sh` after the direct-network MCP smoke in
  `tools/mcp_gateway_visibility_smoke.py`; locally use `make
  test-pre-release-client CLIENT_GATE_ARCHIVE=<linux-server.tar.gz>
  CLIENT_GATE_CLIENT_ARCHIVE=<linux-client.tar.gz>
  HELIXIR_CLIENT_GATE_DISPOSABLE_DOCKER=1` **only inside a dedicated disposable
  VM/context**. The two archives are required separately so the gate also
  proves package ownership does not overlap.
- `helixir/tests/charter_protected_e2e.rs` — current-schema disposable-DB proof
  that `memory://rules` exposes active charter v1.0 and public updates cannot
  mutate `immutable` or `raw_input` memories; the atomic HQL backstops also
  reject guarded updates and supersession edges when Rust preflight is bypassed.
- `helixir/tests/schema_inventory_e2e.rs` — model-free, read-only live proof
  that all 22 nodes, 5 vectors and 30 edges return server-side aggregate counts
  through the deployed census queries; deprecated declarations must be empty.

## 3. Contract map: what is guarded vs. what isn't

The current suite protects every architectural boundary with a different kind
of evidence rather than an invented coverage percentage:

| Boundary | Primary evidence |
|---|---|
| Process entry and MCP transport | `mcp_full_surface_e2e`, multi-consumer and concurrent MCP suites spawn real `helixir-mcp` processes and exercise the registered surface through JSON-RPC. |
| MCP schema and resources | handler/parameter unit tests plus full-surface e2e keep tool names, required arguments, config/rules resources and wire responses aligned. |
| `HelixirClient` / `ToolingManager` | focused unit tests protect deterministic policy, scoring and projection code; live suites prove persistence and graph behavior against HelixDB. |
| HelixDB graph contract | schema-version, edge-verification, RBAC/bootstrap, temporal, contradiction, ontology and Moirai suites inspect persisted outcomes rather than trusting HTTP status alone. |
| External model adapters | mandatory local NLI readiness is deterministic; real LLM/embedding behavior remains opt-in behind `HELIX_E2E=1`. |
| Installer and host mutations | typed-plan unit tests, failure injection, durable-operation replay, command-boundary tests and manual disposable-host smoke. |
| Browser control plane | API authorization/unit contracts, frontend component tests, Playwright release gates, container hardening checks and live browser smoke. |
| Distribution | reproducible full/thin package construction, ABI/symbol gates, signed ephemeral APT metadata, two-container concurrent admission, live RBAC visibility, native Intel/Apple Silicon Homebrew lifecycle, and clean-install/upgrade matrices. |

### Remaining data-integrity risks

The high-value live suites cover embedding parity during RBAC/Moirai migration,
persisted reasoning edges, dedup/federation isolation, contradiction resolution,
supersession demotion and ontology classification. The remaining gaps are
bounded properties that require a deliberately corrupted fixture rather than a
normal product flow:

1. A global graph audit that proves `SUPERSEDES` is acyclic across an arbitrary
   imported database.
2. A corpus-wide assertion that every non-deleted memory has exactly one current
   embedding of the configured dimension after an interrupted external restore.
3. A long-running monotonicity audit over consensus holder counts during
   concurrent federation attach/detach and supersession.

These are release-hardening opportunities, not known shipped regressions. The
managed restore path reduces their blast radius by probing the live schema and
rolling back to a fresh safety snapshot when recovery is incompatible.

## 4. Test strategy going forward

### Tier 1 — keep
Pure-function tests in `mind_toolbox` (scoring, temporal, mapper) and
`llm/decision` (builders). They are cheap, fast, and they encode invariants
that change only with deliberate decisions.

### Tier 2 — add (small, deliberate)

Add one contract at the narrowest stable boundary whenever a regression is
found. Prefer pure projection/validation tests and typed fake executors; use a
real disposable HelixDB only for behavior that depends on HQL, snapshot
visibility, vector search or graph traversal. Never mock an external boundary
and then cite the mock as proof that the integration works.

### Tier 3 — gate

LLM/HelixDB E2E tests stay opt-in (`#[ignore]`, `HELIX_E2E=1` and dedicated
Make targets). Push/PR CI runs the deterministic native gates:

```
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo doc --no-deps --document-private-items  # with RUSTDOCFLAGS=-D warnings
cargo test --lib
cargo check --all-targets                 # MSRV 1.88 job pinned in CI
```

### Tier 4 — refuse

Things that should not be asserted as brittle snapshots:

- The exact prompt text sent to LLMs. It changes constantly; a snapshot
  test would generate noise every refactor.
- HelixDB's own behavior. It is an external dependency.
- Concrete embedding values. They change with model versions.
- Pixel-identical UI rendering. Test semantics, accessibility, responsive
  layout and visual regressions at deliberate checkpoints instead.

## 5. Open testing-related issues

`gh issue list -R nikita-rulenko/Helixir --label tests --state open`

(There may be no `tests` label yet. The relevant items live under the
priority/P0–P3 + tech-debt tags; see `<version>/state-snapshot.md` for the
list of open testing-adjacent issues at this release.)

## 6. How to add a test (the lazy way)

1. Pick one invariant from §3 not yet covered.
2. Write the test in the same module as the code it guards.
3. Keep the test deterministic — no live HelixDB, no real LLM call.
4. If the invariant requires a backing store, build the smallest fake
   `HelixClient`-shaped struct that returns the data you need. Do not
   reach for `mockall` / `mockito` unless the test pays for itself.
5. Run `cargo test --lib` — it must stay under 5 seconds total.

If the test takes more than 30 lines to write, the invariant is probably
better defended at the schema or type-system level. Stop and refactor
instead.

---

## E2E read-path suites (added with the local-reasoning pre-release)

Two suites over a shared golden query set (10 queries tied to the bench
corpus), both gated by `HELIX_E2E=1` and run with a deliberately **dead LLM
generation-LLM key** — passing proves the read path does not call the reasoning
model; its embedding endpoint remains live:

- `tests/read_path_e2e.rs` — library level (`HelixirClient`): hit@5 / MRR
  quality bars (baseline MRR 0.687 after PPR), cold/warm latency, causal
  "why" restoration, collective scope, provenance shape, temporal-window
  isolation, `connect_memories` path shape. Its year-old vector-weak
  `GOLDOLD` fixture is also the live regression for evidence-preserving
  hybrid rank: native BM25 rank 1 must survive real-cosine, freshness and
  PPR reranking in every mode, but an explicit time window still filters it.
- `tests/mcp_read_e2e.rs` — spawns the real `helixir-mcp` binary and speaks
  stdio JSON-RPC like a real client; same quality bars; measures server boot
  and per-call transport overhead (~0.2 ms vs library).

Run via the commands in the root README §Development. Quality bars are
regression guards set slightly below measured baselines; raising the
baselines is feature work, not test work.

## RBAC coverage

Unreleased #192 adds twelve model-free contradiction-facade regressions in
`src/core/helixir_client/contradictions/tests.rs` and an MCP missing-actor
regression in `src/mcp/tools/memory_swarm.rs`. They cover read-only/foreign/
unknown actor denial, worker cross-owner denial, multi-group cross-domain
denial, actual stored ownership, pair selection by physical endpoint,
idempotency, nonexistent pairs, malformed scope, immutable/raw-input guards,
and authorized retraction ordering. Negative cases assert authorization or
charter errors rather than accepting arbitrary transport failures. An initial
fixture used zero total HTTP attempts; its failed evidence is preserved, and
the corrected fixture permits one request without retries.
The complete native suite then passed 415 library and 30 CLI tests, all-target
check, strict all-target Clippy and formatting on the frozen #192 source.
The first full-suite attempt stopped before tests because its local ONNX Runtime
link environment was missing; the corrected run used the preserved, checksummed
dynamic library and did not download dependencies or invoke models.

`tests/contradiction_rbac_e2e.rs` adds an opt-in, disposable-only real MCP/HQL
contract. Synthetic rows and disputes are seeded through an authorized admin
fixture without generative LLM calls. It compares full dispute/history views
and node/edge census before and after denied requests, verifies that resolving
one pair leaves sibling and foreign disputes untouched, and covers owner/
moderator success, idempotency and protected retraction. The canonical manifest
contains 61 opt-in cases; inventory registration is not evidence of executing
the full matrix. New live verification remains pending its rebuilt backend.
All six selected release E2E executables, including this one, compiled and
listed their tests successfully. Their bodies were not run against the new
backend: its release build stopped at the global VM reserve guard without OOM
or a new image. This resource stop is not a passing live security test.

The RBAC unit matrix in `core::rbac` and `core::rbac_compat` covers all six
roles, deny-by-default, worker authorship, viewer write denial, global admin
bypass, cross-group isolation, single-reserved-workspace routing, ambiguous
write denial, and `default` legacy-fingerprint preservation. Installer tests
require all three reserved groups, active migration state, registry coverage, and
legacy-memory coverage before the profile is ready. CLI tests cover stable
parsing without any disable escape, while the repository-wide module
budget is enforced independently by `tests/module_budget.rs`.

The live enabled-state suites keep RBAC on throughout. `rbac_e2e.rs` covers
multi-group isolation and dedup-federation history. `rbac_secondary_e2e.rs`
covers cross-principal FastThink lifecycle denial, pending owner/creator
binding, private outbox reads, and global-admin-only low-level tooling. The CLI
parser and pure policy matrix separately cover all roles, deny-by-default, and
stable management syntax. `rbac_compat_e2e.rs` bootstraps twice, verifies full
legacy-memory coverage, denies pre-onboarding group admission, projects and
retains registry history, creates and replays the server-side client workspace
onboarding playbook, validates fresh/legacy convergence, and leaves enforcement
enabled. `HELIXIR_RBAC_ACTOR` is the CLI management identity;
caller-supplied `--actor` impersonation is rejected.
