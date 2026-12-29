# Cruise loop, 25 to 28 December 2026

Approved by the owner on 24 December 2026 ("Start"). An autonomous run in the sense of `CLAUDE.md`: these rules replace "How to work with me" and "When to loop vs. stay hands-on" until the owner is back. Architecture guardrails and Hard rules still apply.

- Work lands on `cruise`, without pull requests. `main` is closed on GitHub for everyone until the owner opens it again.
- A script on the server runs the loop and does every merge. Its code, the jobs, roles and notes are in the owner's private repo `clerse-board`.
- A job has a measurable goal, a proof and a list of what stays as it is. For a fault the first commit holds only the test, and the script sees it fail on that commit and pass at the end.
- A job is merged when a model of another company has reviewed it and its tests have passed on GitHub, merged with `cruise` (`.github/workflows/ci.yml`).
- A change of the protocol or of the architecture needs a design the owner has approved. That approval takes the place of "my review" for this run. A builder who finds that a job needs one stops, and the owner decides.
- No test is deleted, skipped or loosened, no limit raised, no warning switched off. Only the owner allows an exception for tests.
- Agents run without permission prompts, as a user of the server that has no key to GitHub.
- The usual tests run with the fake CLIs. No job spends real quota through Clerse itself.
