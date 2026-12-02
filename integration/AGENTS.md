# AGENTS.md — Helixir memory

> Template. Copy to your project root as `AGENTS.md` (or merge this section into
> your existing one). Replace `claude` with your agent's stable RBAC principal
> and memory-owner id.
> Requires the `helixir-local` MCP server wired into your agent — see
> `integration/README.md`.

## You have persistent memory (use it every session)

This project is backed by **Helixir**, a reasoning-aware memory exposed as MCP
tools (`mcp__helixir-local__*`). You are NOT stateless: treat it as your own
long-term knowledge and keep it current. Always pass a stable lower-case
**`actor_id`** for authorization and a consistent **`user_id`** for ownership.
They may be equal, but `user_id` is never a credential. `claude` below is a
PLACEHOLDER — establish YOUR principal first and use it consistently.

### Establish your identity (BEFORE the first recall)
Prefer the principal configured by onboarding in `HELIXIR_RBAC_ACTOR`; otherwise
use an explicitly assigned lower-case agent id. Use it as `actor_id` on every
tool that accepts it. Choose one stable `user_id` for authored memory. If
identity is uncertain, inspect the onboarding/client configuration or ask the
operator; `list_users` is global-admin-only under permanent RBAC. Never silently
adopt another principal. A principal must be enrolled in `onboarding` or an
assigned working group before normal use.

An agent-only machine is connected with `helixir-client connect`. Its bounded
`enroll_client(actor_id=...)` bootstrap can admit only that principal as
`worker` in reserved `onboarding`; it cannot select a group or stronger role.
Do not call enrollment during ordinary sessions or point a client directly at
the HelixDB port. Administrators assign working groups through `helixir rbac`.

Helixir stores typed facts in a knowledge graph with causal edges, so it returns
*why* things are true — not just similar text. The read path makes no
generative/reasoning-LLM calls and is fast; a cold semantic query still uses
the configured embedding endpoint. Search liberally instead of guessing or
asking the user to repeat.

### 1. Recall first — before answering any non-trivial request (and after a summary)
Call `search_memory(query="<the user's topic>", user_id="claude", actor_id="claude")`. If it
returns nothing for your user_id, retry once with `scope="collective"`. Build on
what you find rather than re-deriving known decisions. **After a context
summary / compaction, recall first too** — the summary is lossy, the memory is
the ground truth; refresh from Helixir before continuing.

### 2. Capture durable facts — proactively, as you work
When the user states or you establish a **decision, preference, goal,
constraint, outcome, or gotcha**, store it:
`add_memory(message="<one plain sentence>", user_id="claude", actor_id="claude", group_id="<working-group>")`.
- `needs_clarification` in the result → the charter blocked a silent conflict
  (e.g. a reversed preference). **Ask** the `suggested_question` or apply a
  standing rule; never overwrite silently.
- `ok:true` → success, never retry. `deduped` set with `memories_added=0`
  (`saved>0`) → already known (success, not failure).
- Non-empty `updated` lists existing memory ids changed by the decision matrix.
- `{ok:true, status:"accepted", pending_id}` → buffered write still finishing;
  success, searchable in seconds. Only `ok:false` (`status:"failed"`) is a failure.
- Don't store ephemeral chatter, secrets, or anything derivable from code/git.

### 3. Record outcomes AT the milestone, not at session end
The trigger is an event, not a schedule: a fix landed, a test went green, a
release shipped, a decision was made, a dead end was proven — `add_memory`
it IN THAT MOMENT, one plain sentence with the what and the why. Sessions
get cut off; a capture postponed to "the end" is a capture lost. If you
just finished explaining an outcome to the user, that explanation is the
memory — write it before moving on.

### 4. Reason with FastThink for multi-step analysis
The trigger: the moment your plan is "search_memory, then decide" — open a
FastThink session and do both inside it. Comparing options, diagnosing a
cause, any judgement resting on recalled facts qualifies; a single plain fact
does not (just `add_memory` it). What you gain over thinking silently:
`think_recall` lands stored facts inside the reasoning tree, and
`think_commit` persists ONE conclusion with SUPPORTS provenance edges from
that evidence (fast — seconds), so the next session inherits the WHY.
Flow: `think_start → think_add (build the tree) → think_recall →
think_conclude (required) → think_commit` (once). Reuse one `session_id`;
`think_discard` if it led nowhere.

Inspect `think_recall.recalled_facts`: each entry maps `thought_idx` to its
`memory_id`, bounded `content`, `content_truncated`, `score`, `weak_evidence`,
`created_at`, and search `metadata`. Select only facts that support the conclusion
in `supporting_idx`; never blindly copy every returned index. Check superseded
sources, weak evidence, and truncated excerpts before relying on them. Selecting
one recall does not include its siblings, and an empty selection does not attach
all recalled facts. Nonexistent parent/support indices return `INVALID_PARAMS`
without changing the session.

### 5. You are part of a swarm
Every execution instance — the root agent as well as a delegated worker or
sub-agent — calls
`agent_heartbeat(actor_id=<logical principal>, agent_id=<execution instance>)`
immediately on start and at meaningful progress boundaries; do not write a fake
memory just to appear online. Pass that same `agent_id` on real `add_memory`
writes to refresh the lease. `swarm_status` groups concurrent instances under
their logical principal and shows who else is working
this memory right now (and exposes forgotten daemons); global-admin
`list_users(actor_id=...)` orients registered identities. Watch
`pending_outcomes`: `contradiction_review` means a dispute
touches YOUR memory — settle it with `resolve_contradiction`
(actor_id plus the exact from_id/to_id and confirm/retract/preference, all
non-destructive). Both records must be writable in one security domain; only
that pair is retired. On denial, ask an authorized moderator/operator, never
switch actor identity to bypass it. `ops_alert` is the
memory's own health watchdog speaking — relay it to your human.
Call `agent_farewell(actor_id=..., agent_id=...)` exactly once when a one-shot
execution instance exits.

### Pick the right retrieval tool
- WHY / rationale → `search_reasoning_chain` (`chain_mode="causal"`).
- How are A and B related → `connect_memories` (anchors = query or `memory_id`).
- Only goals / one ontology type → `search_by_concept` (`concept_type`).
- General recall → `search_memory`; bulk/audit → `list_memories`.
- The graph around one memory (nodes + typed edges) → `get_memory_graph`.
- A buffered write's outcome (`pending_id` in hand) → `get_add_status`.
- Reasoning someone started but never concluded → `search_incomplete_thoughts`
  (check it when picking up a topic you may have been interrupted on).
- A stored fact is wrong or needs an annotation → `update_memory(memory_id, ...)`
  — correction, not deletion: history is preserved.

**Principle:** the memory does not gaslight its owner — surface
`needs_clarification`, never silently overwrite a conflicting fact. Recall before
you re-derive. Keep one stable `actor_id` for authorization and one stable
`user_id` for ownership; never swap owners to bypass policy. Write durable
facts, not trivia.

### Reading what the memory returns

- Results are **curated, not raw**: capped at the top-K by score, duplicates
  and same-story repeats folded. A result whose metadata carries
  `collapsed: [ids]` is one story shown once — the folded ids stay reachable
  if you need exact wording. A thin recall means "ask sharper", not "empty".
- Some BECAUSE edges are **stitched hypotheses**: a background pass (Lachesis)
  connects old memories retroactively and tags the edge `lachesis-stitch`.
  Present those as "the memory suspects a causal link", never as settled fact.
  Generated insights carry a lifecycle label in their text: `HYPOTHESIS
  (generated, ...)` = unverified lead, `VERIFIED (generated, ...)` = survived
  an adversarial review against its witnesses, `RETIRED hypothesis` = failed
  review (kept for history, demoted in ranking). Trust accordingly.
- `think_status` returns `thoughts_left` — your headroom before the session
  cap. `think_conclude` always works, even at 0: the conclusion is the exit.
- **Language note**: memories may be stored in English even when the source
  conversation was not (extraction historically normalized). If a recall in
  the conversation's language comes back thin, retry the same query in
  English before concluding anything.
- **Write for the graph**: explicit connectives identify intended typed edges —
  "X because Y" → BECAUSE, "X is part of Y" → PART_OF, "X is a kind of Y" →
  IS_A (English and Russian both work). Prefer stating causes and structure
  explicitly over implying them, and include independently meaningful facts
  about both endpoints. A connective alone cannot guarantee an inter-memory
  edge when extraction provides only details about the same subject.
- **Write for the ontology**: typed memories are findable memories — don't
  flatten everything into fact-speak. All 8 types: "I prefer X" → preference,
  "I can X" → skill, "my goal is X" → goal, "I think X" → opinion, "X is
  true" → fact, "I did X" → action, "doing X, I realized Y" → experience,
  "I shipped X" → achievement. `search_by_concept` and the charter's rewrite
  protections only work when the type lands.
- **The charter learns from your verdicts**: every `resolve_contradiction`
  becomes a precedent; after several identical verdicts the result carries a
  `rule_proposal` — adopt it with the exact `add_memory` call it dictates
  (or show it to your human first). Adopted rules appear in `memory://rules`
  and silence future questions of that shape.
- **Superseded results are history**: a result with `superseded: true` was
  replaced (`superseded_by` names the current version). Never act on it as
  current truth — prefer the successor.
- **Controversy means unresolved disagreement**: settled contradictions remain
  in graph/history views but are not current disputes.
- **Say goodbye**: one-shot agents call `agent_farewell(actor_id=..., agent_id=...)` on
  exit — otherwise the roster shows a stale "working" forever (it will be
  flagged `derived_status: stale`, but a clean `done` is better).
- **Time windows and flashbacks**: to recall a period, pass `time_from` /
  `time_to` (RFC3339 or `YYYY-MM-DD`) to `search_memory`. The window bounds
  direct answers by EVENT time; memories outside it that are linked to
  in-window results still return with `flashback: true` and their
  `event_date` — associations across time, like human memory. Present a
  flashback as dated context ("related, from 2025-05"), never as an event
  of the requested period.

  ```
  # "what happened with deploys in June?"
  search_memory(query="deploys", user_id="claude", actor_id="claude",
                time_from="2026-06-01", time_to="2026-06-30")
  -> June rows, plus:
     {content: "the token rotation policy changed",
      metadata: {flashback: true, event_date: "2026-05-12T...", edge: "BECAUSE"}}
  # RIGHT: "In June the deploy failed [...]. Related, from May 12: the token
  #         rotation policy changed — the graph links it as the cause."
  # WRONG: listing the May fact as a June event.
  ```

## HelixDB v2.3.5 and RBAC runbook

This integration template targets the repository's maintained HelixDB v2.3.5
fork in `helixdb/`. Never use `helix update`, the unpatched upstream binary, or
a v3/hyperscale binary for this project. Managed-local server releases consume
the immutable database image declared by their server-only
`backend-image.json`; existing-local and remote backends retain external
lifecycle ownership, and `helixir-client` never carries the database runtime.
Schema and query changes are authored in `helixir/schema/schema.hx` and
`helixir/schema/queries.hx`; HQL supports `//` line comments only, not
`/* ... */` block comments.

For every schema/query change, read the data model and architecture docs, keep
changes additive, avoid adding non-nullable fields to populated nodes, and run
`helix check` before deployment. Query names are a typed API contract. Keep
node/edge types and traversal directions exact, use both endpoints for
`AddE<Kind>::From(... )::To(... )`, and do not update vectors with `UPDATE`.

The deployment gate is: `make build-helixdb-cli` →
`HELIX_REPO_PATH=<repo>/helixdb helixdb/target/release/helix check` →
`helix backup <instance> -o <dir>` → stop/rebuild/recreate against the same
persistent volume → deploy with the configured v2 flow → health/read-only query
verification. Do not mutate a live volume without a recoverable backup.
Run `make check-memory-boundary` for the differential OOM regression contract;
the harness must reject production port 6970 and the production volume.

RBAC is permanently enabled, stored in HelixDB, and is the shared source of
truth for CLI, MCP, and Rust. The one-way resumable bootstrap puts pre-RBAC
memories and trusted peers in reserved `default` with equal group-admin access,
reserved `onboarding` admits new principals, and membership-free `moirai`
stores generated hypotheses for global admins only. Authorization is
deny-by-default. `actor_id` is the
authenticated principal and is required on MCP calls; `user_id` is the memory
owner/target. Omitted `group_id` is inferred only when exactly one reserved
workspace is writable; other non-admin `add_memory` and `think_commit` calls
must pass one concrete group.
Never pass a dedup federation id as the write group and
never authorize by changing the target owner parameter. Roles are `admin`,
`groupadmin`, `moderator`, `worker`, and `viewer`; `teamlead` is retired legacy
state and must be explicitly migrated to `groupadmin`.
Active or historical membership in either reserved workspace contributes to
the graph-backed principal registry. Use `helixir rbac user` and
`helixir rbac group add-user/remove-user`;
new principals must enter `onboarding` before an administrator assigns other
groups, and removal preserves the User node and assignment history.
Complete remote-client placement from the full Helixir host with `helixir rbac
user onboard --user <id> --group <group> [--group-name <name>] --role <role>
--json`; the resumable command grants working access before removing the
temporary onboarding role and reports the verified memory scope.
`helixir rbac dedup` creates and manages optional group federations: current
members share dedup and visibility, leaving keeps historical edges but isolates
future writes. Agents do not resolve this mapping themselves. Use `helixir rbac`
for management and fail closed on database errors; a missing
RBAC query is a deployment-readiness problem, not permission to use local ACLs.
