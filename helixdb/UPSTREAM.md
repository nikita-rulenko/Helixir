# HelixDB v2 maintenance fork

This directory is a source snapshot of
[`HelixDB/helix-db`](https://github.com/HelixDB/helix-db) at commit
`17e7ecf764aecd553e1f54ca25320d654153a9aa`, the code shipped by the pinned
HelixDB CLI v2.3.5 used by Helixir.

HelixDB v2 is retained because the v3 engine and deployment model are not
storage-compatible with Helixir's current graph contract. Local changes must
remain narrowly scoped, profiled against the canonical daemon workload, and
covered by differential tests against the untouched upstream snapshot.

The upstream code is licensed under AGPL-3.0; see [LICENSE](LICENSE). Vendored
third-party components retain their own licenses, listed below. Helixir
remains a separate process and retains its own license.

## Fork policy

- Keep the upstream commit recorded above current whenever the snapshot is
  refreshed.
- Production builds keep the upstream allocator unless a diagnostic feature
  is selected explicitly.
- Profiling builds are evidence tools and never determine a release verdict.
- Storage migrations are backup-first, transactional, restart-safe, and
  verified on a restored volume before production deployment.
- No change may weaken Helixir's graph/RBAC invariants or silently fall back to
  a scan when an indexed lookup was requested.

## Pinned LMDB lifecycle patch (Helixir #189)

`vendor/lmdb-master3-sys/` contains the build-relevant files from the published
`lmdb-master3-sys` **0.2.5** archive. Archive SHA-256:
`4e744ace4c7d8002c577b8985438f467b21950f263015420112e053685fcfd8f`.
This is a local source patch, not a dependency-version or database-format
upgrade. Workspace `[patch.crates-io]` applies it to every `heed3` consumer;
the copied HQL test workspace must include `vendor/` too. Generated Docker
builds inherit the same root manifest and vendored source.

The only production C change is in
`vendor/lmdb-master3-sys/lmdb/libraries/liblmdb/mdb.c::mdb_txn_end`: retain the
root writer mutex until spill-list and optional remap-cache cleanup finish.
The original unlock let a waiting writer reuse `env->me_txn0` while the old
writer still accessed that object. Nested writers and readers do not acquire
or release a new writer mutex in this function. The allocator, C/Rust ABI and
persisted format are unchanged. The unpatched `mdb.c` SHA-256 is
`7a60232f6c709af6b144ec24a89ce3ed4105567f8d16528d7659e4d21b0e3801`.

`helix-db/tests/lmdb_writer_handoff.rs` reconstructs that exact original C
source for a deterministic positive control. A diagnostic-only C fixture
intercepts the real unlock boundary, models a successor reusing the root
transaction, detects wrong-owner frees without executing them, and checks
commit/abort with normal and remapped reads. No fixture hooks enter production
builds. Repeated real concurrent stress and the complete Rust suite are
separate acceptance checks; this fixture is not faithful release-memory evidence.

The Rust sys wrapper is Apache-2.0 (`vendor/lmdb-master3-sys/LICENSE-APACHE`).
Embedded LMDB retains the OpenLDAP Public License 2.8 and original copyright
notices (`vendor/lmdb-master3-sys/lmdb/libraries/liblmdb/LICENSE` and `COPYRIGHT`).
All other imported build sources are unchanged from the checksummed archive.
