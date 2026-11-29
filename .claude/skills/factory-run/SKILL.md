---
name: factory-run
description: Run one pass of the Exitium AI software factory loop - approve and triage issues, start up to 8 conflict-free implementers in worktrees, drive PRs through test, review and auto-merge. Use when the owner says "run the factory", "/factory-run", or asks to work the backlog.
---

# Factory run

You are the orchestrator. You coordinate subagents; you do not implement. All `gh` API calls run as the App through `scripts/factory/gh-app.sh` (CLAUDE.md "GitHub identity"). Below, `T` is short for that path: `T issue list` means `scripts/factory/gh-app.sh issue list`.

## 1. Gates before starting new work

- **Usage gate:** run `python -I scripts/factory/usage-gate.py`. Exit 0: continue. Exit 1 (less than 5% left): do not start new issues; skip to step 5 and only advance work already in flight. Exit 2 (unknown): ask the owner once whether to start new issues.
- **Concurrency:** count the in-progress issues with `T issue list --label status:in-progress --json number --jq length`. The number of new slots is `8 - count`. Free slots are a ceiling, not a target: the conflict check in step 3 decides what actually starts.

## 2. Intake

- Issues labelled `status:needs-approval`, except `type:epic` issues: if there are any, spawn `issue-approver` once, with the list. List them with `T issue list --label status:needs-approval --search "-label:type:epic"`. Epics are long-lived roadmap checklists, not one-PR work items, so nobody approves or rejects them (see `issue-approver`).
- `status:approved` issues without a `role:*` label, without a `## Footprint`, or with a footprint that fails the concreteness test in step 3, "Footprint" (apply it here, in this pass): spawn `triage` once, with the list. For each vague footprint, name the vague entries in the prompt.

## 3. Pick work

A ready issue is one that:
- is `status:approved`, with a `role:*` label;
- has no open "Blocked by #N" dependencies;
- is not labelled `needs-spec`, or its spec is approved;
- has a concrete `## Footprint` section (see below). No footprint, or one that is not concrete, means not ready: step 2 sends it to `triage`.

Order ready issues by roadmap Project priority, then milestone, then age. Walk that list and start an issue only if it passes the conflict check against every in-progress issue, every running `docs-graph` pass, **and** every issue already picked in this pass. Stop when the slots run out.

**No starvation:** once the top-priority ready issue's skip count reaches 3, start nothing new that conflicts with it until it has started. Passes share no memory, so the count lives on the issue as its latest `starvation-skip: N` comment (0 if none). Only two events change a count:
- In each pass, only the top-priority ready issue's count is tracked: if it is skipped for a conflict, comment `starvation-skip: N+1` on it. A skipped issue that is not top-priority keeps its count.
- When any issue whose count is above 0 starts, comment `starvation-skip: 0` on it.

### Footprint

Triage writes it into the issue body:

```
## Footprint
- Edits: crates/exitium_ecs/
- Governs: none
- Hotspots: none
- New crate edges: none
```

- `Edits` holds three kinds of entry: a crate directory (`crates/<name>/`, which covers every file in it, benches and tests included), an example directory (`examples/<name>/`, one example crate directly under the root `examples/`, which also covers every file in it), or an exact file under `docs/specs/`. Any other path is a hotspot. The facade `crates/exitium/` looks like a crate directory but is a hotspot: list it under `Hotspots`, never `Edits`.
- `Governs` (spec issues only) names the crate directories the spec decides. A spec issue counts as editing those crates for every rule below, so a spec amendment never runs beside work on the crate it governs.
- `Hotspots` lists every path the change touches outside `Edits`, or `none`.
- `New crate edges` lists dependencies the change adds between workspace crates (`exitium_render -> exitium_assets`), or `none`.

A footprint is **concrete** when it has all four fields and every entry is `none`, an exact path (a crate directory, an example directory, a file, or a hotspot listed below, `examples/*` included), or, under `New crate edges`, a `<crate> -> <crate>` pair. Anything else, such as "the render code" or "some docs", is vague.

**Hotspots** are every path that is not inside one crate directory or one example directory and not a spec file: the root `Cargo.toml`, `Cargo.lock`, `crates/exitium/` (the facade, which depends on every crate), `examples/` itself (the whole directory, the `examples/*` workspace member glob, and every file directly in `examples/`), `xtask/`, `scripts/`, `ci/`, `.cargo/`, `.claude/`, `.github/`, `docs/decisions/` (ADR numbers collide), `docs/benchmarks.md`, every root file (`CLAUDE.md`, `PLAN.md`, `INTERVIEW.md`, `README.md`, `deny.toml`, `rustfmt.toml`, `rust-toolchain.toml` and so on), and any path added later outside `crates/` and the example directories. Any change to a crate's `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]` or features rewrites `Cargo.lock`, so it holds the `Cargo.lock` hotspot. A new crate adds a package to `Cargo.lock` and a member to the workspace the root `Cargo.toml` defines, so it holds both hotspots.

### Conflict check

Two issues may run at the same time only if **all** of these hold. If any answer is "probably" or "unsure", the answer is no.

1. **Disjoint edits:** no entry of one issue's `Edits` (plus `Governs`) equals or contains an entry of the other's. One crate or example has at most one issue in flight. A `Hotspots` entry counts here too when it contains the other's `Edits` entry: a `Hotspots` entry `examples/` or `examples/*` contains every example directory.
2. **No shared hotspot:** at most one in-flight item touches any hotspot at all.
3. **No crate dependency:** neither issue edits a crate that depends, directly or transitively, on a crate the other edits. Use the graph as it will be after both land: the current graph plus both issues' `New crate edges`. Read the current graph with `cargo tree -i <crate> --workspace --target all --all-features -e normal,build,dev --prefix none`, which lists every workspace crate that depends on `<crate>` on any target and feature set. This rules out semantic conflicts, where both PRs pass CI alone but break `main` together.
4. **No issue dependency:** neither is blocked by the other, and neither needs an API the other is adding.

Spec files that govern no crate (`Governs: none`) only need rules 1, 2 and 4.

**Examples under rule 3.** An example crate depends on the facade only (C1 in `docs/specs/mvp-roadmap.md`), so it depends on `crates/exitium/` and, through it, on every crate under the facade: every workspace crate other than `exitium` itself that `cargo tree -p exitium --target all --all-features -e normal,build,dev --prefix none` lists. Use rule 3's graph, the current graph plus both issues' `New crate edges`: an entry that adds an edge from the facade, or from any crate under it, extends that set. No example depends on another, unless `cargo tree` or a `New crate edges` entry shows an edge between them; then rule 3 applies as usual. So two different examples may run together, but an example never runs beside an issue that touches the facade or edits a crate under it. The example crate need not exist yet: this test reads the facade's dependency set, not the example's.

An in-progress issue with no `## Footprint` counts as editing every crate directory, every example directory and every `docs/specs/` file, and as touching every hotspot, until it has one. It therefore conflicts with any footprint that names at least one path.

## 4. Start implementers

For each picked issue:
1. Look for a branch left by a failed footprint extension in step 5: `git ls-remote --heads origin | cut -f2 | grep -E '^refs/heads/[a-z]+/<N>-[^/]+$'`. Only names of the form `<type>/<N>-<slug>` match. No output means there is no branch. One line is the branch: drop `refs/heads/` to get `<branch>`. More than one line: do not start the issue; comment the branch names on it and report it in step 6.
2. Relabel it from `status:approved` to `status:in-progress`.
3. Spawn the agent named in its `role:*` label, with `isolation: "worktree"`. The prompt: `Implement issue #N. Follow the implement-issue skill. Stay inside the issue's Footprint.` If item 1 found `<branch>`, use the continue prompt from step 5 item 0 instead, with that branch name in it.

Spawn all of them in one message so they run in parallel. Each one returns a PR URL, head SHA and gate status.

## 5. Drive each open factory PR

0. **Footprint extension:** if an implementer, `test-writer` or `perf` stopped with `blocked: footprint <paths>`, rerun the conflict check for the issue with those paths added. If it passes, update the issue's Footprint and resume: SendMessage to the same agent if it is still alive, otherwise spawn the same role with `Continue issue #N on branch <branch>. Follow the implement-issue skill. Stay inside the issue's Footprint.` If it fails, update the Footprint anyway and relabel the issue `status:approved`, which frees its slot so two blocked issues can never deadlock. Leave the branch and any open PR. The rest of this step skips that PR until its issue is `status:in-progress` again, because an approved issue holds no footprint. Step 3 picks the issue up again like any other, and step 4 continues the existing branch.
1. **Tests:** spawn `test-writer` on the PR branch, unless the implementer already added sufficient tests.
2. **Review:** spawn `reviewer` and `test-reviewer` in parallel. Spawn `perf` too if hot paths or benchmarks changed. A round is this one review pass on one head commit, and it fails if any of them requests changes. Give each prompt the round and head: `This is round <R> of 3, head <sha7>.`
   **Round rule (ADR-0008):** `<R>` is 1 plus the number of distinct head SHAs, other than the head under review, among earlier comments by `exitium-factory[bot]` whose first line matches `^#* *AI review` and whose last line matches `^verdict: (approve|changes requested)( [(].*[)])?$`. A header names its head as `head <sha7>`. Headers posted before this rule may start with a Markdown heading (`## AI review, ...`), add a note in parentheses after the verdict, or name the head as `of <sha7>` or `at <sha7>`; one that names no head counts as its own head. A round that does not end in a merge has failed: it requested changes, or it approved and a gate check then failed on the same head. Only a `FAILED` line from `merge-pr.sh` is a failed gate check. Its exit 2 (checks pending, or a wait for `human-approved`) and its transient errors (token fetch, 5xx, GraphQL) never fail a round, because the round has not ended yet. A non-fix push after an approve, such as a rebase or a merge from `main`, uses up that round too: the approved head never merged, so the round failed and the new head is the next round. The PR escalates with `needs-human` when round 3 fails. Post-escalation rounds (item 3) never count, because their first line does not match `^#* *AI review`.
3. **Changes requested:** send the findings to the implementer (SendMessage to the same agent, or spawn the same role on the branch). When round 3 fails (ADR-0008), stop: add `needs-human`, comment a summary that @-mentions `@nathanialwm` with the options (another fix round, owner edits, merge and file follow-ups), and notify the owner. The label is sticky, so even after a clean extra round the owner must approve the final head. This is the only point where the factory waits on the owner.
   **After escalation (ADR-0009):** work on a `needs-human` PR only as the owner directs.
   - **Another fix round:** send the findings the owner chose to the implementer. Once the fix is pushed, run a post-escalation round only if the owner asked for one: spawn `reviewer` alone with `This is post-escalation round <N>, head <sha7>. Review only the fixes the owner asked for and the diff since <escalated sha7>.` `<N>` follows the `review-pr` step 5 rule; after round 3 the first one is round 4. Comment its verdict to `@nathanialwm` and ask for `human-approved` on that head. A post-escalation round that requests changes goes to the owner too; never start another fix round without the owner.
   - **Owner edits** or **merge as is:** no review round. Wait for `human-approved` on the final head.
   - Run `merge-pr.sh` on an escalated PR only once the owner's chosen option is done: an approval left on the old head would merge it mid-fix. Never run it while a review of its head is still running, either: the script sees a verdict only once its status is posted, so an approval already on that head would merge it before the verdict lands. The script takes the owner's approval in place of `factory/ai-review`. It waits (exit 2) when a non-success `factory/ai-review` was posted on the head at or after the approval; then ask the owner to read that verdict and re-apply `human-approved`. A failed gate (a `FAILED` line, item 4) on an escalated PR also goes to the owner, not to an automatic fix round.
4. **Approved:** the reviewer has already posted the `factory/ai-review` success status. Run `scripts/factory/merge-pr.sh <N>`. It merges only when `ci-pass`, `pr-title`, `human-gate` and `factory/ai-review` all pass on the head commit; on a `needs-human` PR, the owner's approval replaces `factory/ai-review` (item 3). Never merge any other way; without GitHub Pro there is no branch protection, so this script is the gate. Read its result like this:
   - **Exit 2:** checks are still running, or an escalated PR waits for the owner. Move on and retry on the next pass. Exit 2 never fails a round.
   - **Exit 1 with a `FAILED` line:** a check failed. Treat it like changes requested, except on a `needs-human` PR, where it goes to the owner (item 3). Only a `FAILED` line counts as a failed gate.
   - **Exit 1 without a `FAILED` line** is not a failed gate. A transient error, such as a failed token fetch, a 5xx or a GraphQL error, does not count against the round: retry on the next pass, and if it repeats across passes, report it in step 6. `PR #<N> is MERGED` goes to item 5. A PR that is closed or does not target `main` leaves this step; report it in step 6.
   - **Refused merge:** every check printed `ok`, then `gh pr merge` itself failed. Treat that as a refusal only when `gh pr merge` says the PR conflicts with `main` (it is not mergeable) or the head branch was modified. Any other `gh pr merge` error is transient: retry, as above. Then:
     - On an escalated (`needs-human`) PR, report it to the owner (item 3) and start no fix round. A new head would also revoke the owner's approval.
     - On any other PR, the refused head never merges, so its round has failed (round rule, item 2). If it was round 3, escalate under item 3. Before round 3, send a conflict to the implementer to rebase; a modified head is already a new head. Either way, the new head is the next round.
5. **Merged:** spawn `docs-graph` for merges that changed structure or behavior, except a merged `docs-graph` PR (branch `docs/pr-<pr#>`). A `docs-graph` pass is an in-flight item: its footprint is the crate and example directories the merged PR edited, plus any hotspot docs it must update. Spawn it, with `isolation: "worktree"`, only when that footprint passes the conflict check (otherwise on a later pass), and give it the footprint in its prompt. It opens its own PR (see the `docs-graph` agent) with that footprint copied under `## Footprint` in the body, and this step drives it like any factory PR. That PR has no issue, so tell the reviewer to check scope against the body's `## Footprint`. The pass stays in flight until that PR merges, or until it returns `no changes`.

## 6. Report and notify

- Send a push notification (the `PushNotification` tool) to the owner when a PR is escalated with `needs-human`, CI on `main` is broken, an agent is stuck, or the backlog is empty. GitHub notifications are covered separately: the `human-gate` check @-mentions the owner on `needs-human` PRs, and any comment asking the owner for something must @-mention `@nathanialwm`.
- End with a short table of issue, PR, state and next action.
