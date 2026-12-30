# The issue reviewer

Runs on the maintainer's Mac, reads an issue and the code of `main`, and keeps one comment
with evidence on it. [`docs/GITHUB_ISSUE_GOVERNANCE.md`](../../docs/GITHUB_ISSUE_GOVERNANCE.md)
explains why it works this way and how to install it.

- `local-issue-review.mjs` is the worker, `policy.mjs` checks what Codex answered and writes the
  comment, `launch-agent.mjs` installs the worker, and the two schemas are the only shapes an
  answer may have.
- An issue and its comments are untrusted. Codex gets them without a shell, MCP, a browser, the
  network or a GitHub credential, in a home folder that is deleted after the call and holds only
  a copy of `auth.json` with mode `0600`. Do not widen any of this.
- The worker never implements, closes or labels an issue, and who wrote it makes no difference.
- It quotes `AGENTS.md` (the heading `## Product direction` and the lines that begin `**1.`,
  `**2.` and `**3.`) and `docs/PRODUCT.md` (`## 실행 규칙`, `## 기능 결정` and the `N-` numbers).
  Change `collectEvidence` when one of those moves.
- `pnpm check:issue-review` tests the isolation and the policy.
