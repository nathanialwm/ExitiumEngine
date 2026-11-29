---
name: review-pr
description: Adversarially review an Exitium PR and post the verdict as the factory/ai-review commit status. Used by the reviewer agent (and test-reviewer for posting).
---

# Review a PR

`T` is short for `scripts/factory/gh-app.sh`, which runs gh as the App (CLAUDE.md "GitHub identity"): `T pr diff 42` means `scripts/factory/gh-app.sh pr diff 42`.

1. **Load:** `T pr view <N> --json title,body,headRefOid,files,labels`, then `T pr diff <N>`. Read the linked issue's acceptance criteria.
2. **Check out the head** in a scratch worktree. Never run `git checkout`, `git switch` or `gh pr checkout` in the main checkout: parallel reviewers and the orchestrator share it, so moving its HEAD makes them read the wrong files.
   - The worktree path is `<main>/../exitium-wt/review-<N>`, resolved from the main checkout: `<main>` is the first path `git worktree list` prints. A bare `../exitium-wt` resolves from your current directory, so inside another worktree it lands somewhere else. Use the full path in every command below.
   - Run `git fetch origin`, then `git worktree add <main>/../exitium-wt/review-<N> <headRefOid>`. If the path already exists (a crashed earlier review left it), run `git worktree remove --force <main>/../exitium-wt/review-<N>`, then add again. If the add still fails, stop and return the error instead of a verdict; never fall back to a checkout in the main checkout.
   - Run the definition-of-done commands from the `implement-issue` skill in the worktree. A failure means changes requested. Remove it after with `git worktree remove --force <main>/../exitium-wt/review-<N>`.
   - Docs-only PR (Markdown only, nothing to build): skip the worktree. After `git fetch origin`, read each file with `git show <headRefOid>:<path>` and compare it with `git show origin/main:<path>`. In Git Bash, prefix the `origin/main:<path>` form with `MSYS_NO_PATHCONV=1`, or its path gets mangled.
3. **Review, in this order:**
   1. **Correctness:** logic errors, edge cases, panics on valid input, integer overflow, concurrency races, `unsafe` soundness. Every `unsafe` block needs a valid `// SAFETY:` argument.
   2. **Acceptance criteria:** is each one met?
   3. **Design rules:** agent parity (does each editor command have an MCP tool?), reflection as the source of truth, command bus for mutations, facade API.
   4. **Performance:** allocations in hot loops, cache-hostile layouts, needless locking, missing benchmarks on hot paths.
   5. **Scope:** every changed file must be inside the issue's `## Footprint` (`Edits` plus `Hotspots`). A file outside it means changes requested, because it can collide with parallel work. Unrelated changes also mean changes requested. Out-of-scope ideas become follow-up issues, not blockers.
   6. **High-risk areas:** if the PR touches an area listed in CLAUDE.md "Human escalation" (dependencies, `unsafe`, facade API, save formats, licensing, secrets, CI/factory config, releases), review it with extra scrutiny and name the areas you checked in the verdict. No human gate backs you up.
   7. **Readability:** could a basic-level Rust reviewer follow it? Are invariants documented?
4. **Report only real findings.** Each one gets a file:line reference, the problem and a concrete fix. No style nits that rustfmt or clippy would catch. No praise padding.
5. **Post.** The comment's first line is `AI review, round <R> of 3, head <sha7>`, where `<sha7>` is the first 7 characters of `headRefOid` and `<R>` is the round from your prompt; without one, apply the round rule. The last line is the verdict line, with nothing after it.
   **Round rule (ADR-0008):** `<R>` is 1 plus the number of distinct head SHAs, other than the head under review, among earlier comments by `exitium-factory[bot]` whose first line matches `^#* *AI review` and whose last line matches `^verdict: (approve|changes requested)( [(].*[)])?$`. A header names its head as `head <sha7>`. Headers posted before this rule may start with a Markdown heading (`## AI review, ...`), add a note in parentheses after the verdict, or name the head as `of <sha7>` or `at <sha7>`; one that names no head counts as its own head. A round that does not end in a merge has failed: it requested changes, or it approved and a gate check then failed on the same head. Only a `FAILED` line from `merge-pr.sh` is a failed gate check. Its exit 2 (checks pending, or a wait for `human-approved`) and its transient errors (token fetch, 5xx, GraphQL) never fail a round, because the round has not ended yet. A non-fix push after an approve, such as a rebase or a merge from `main`, uses up that round too: the approved head never merged, so the round failed and the new head is the next round. The PR escalates with `needs-human` when round 3 fails. Post-escalation rounds (below) never count, because their first line does not match `^#* *AI review`.
   This prints the first line of each comment the rule counts. Its patterns use bracket classes instead of backslash escapes, which a pasted command can lose:
   ```bash
   T api repos/nathanialwm/ExitiumEngine/issues/<N>/comments --paginate --jq '.[]
     | select(.user.login == "exitium-factory[bot]") | .body | sub("[[:space:]]+$"; "") | split("\n")
     | select((.[0] | test("^#* *AI review")) and (last | test("^verdict: (approve|changes requested)( [(].*[)])?$")))
     | .[0]'
   ```
   **Post-escalation round (ADR-0009):** the owner may ask for a review of an escalated (`needs-human`) PR. If your prompt says this is a post-escalation round, the first line is `Post-escalation AI review, round <N>, head <sha7>`, with `<N>` from your prompt. Without one, `<N>` is 1 plus the number of distinct head SHAs, other than the head under review, among the comments the round rule counts and earlier `exitium-factory[bot]` comments whose first line starts with `Post-escalation AI review` and whose last line is a verdict line. To list both, change the command's first test to `(.[0] | test("^#* *(Post-escalation )?AI review"))`. Review only what the prompt scopes: the fixes the owner asked for and the diff since the escalated head, plus the step 2 checks. Post the comment and status as below. Your verdict goes to the owner: it never lifts `needs-human`, and the owner's `human-approved` decides the merge.
   Then post (a post-escalation round uses its own first line):
   ```bash
   T pr comment <N> --body "AI review, round <R> of 3, head <sha7>
   <findings or 'No blocking issues.'>
   verdict: approve | changes requested"
   T api repos/nathanialwm/ExitiumEngine/statuses/<headRefOid> \
     -f state=<success|failure> -f context=factory/ai-review -f description="<one line>"
   ```
6. **Return:** `verdict <approve|changes requested>, <count> findings`.
