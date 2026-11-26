# 0003: v0 socket trust model

Status: accepted (v0)

## Context
The daemon socket is the whole API, including `permission.respond`. Any process running as the
same user can connect to it, including the agent's own Bash tool, and answer its own permission
prompts or cancel turns.

## Decision
Accept this for v0 (single user, local machine, no multi-user host). Mitigations in place:
- socket 0600 in a 0700 directory, DB files 0600, data dir 0700;
- the child `claude` env is scrubbed of every `CLERSE_*` variable (so `CLERSE_SOCKET` is not
  handed to the agent) and of provider credentials;
- `allow_always` is never remembered for `AskUserQuestion` / user-interaction requests.
This is obscurity-grade against a hostile agent: it can still find the socket by path.

## Phase 2 option
Check `SO_PEERCRED` on each connection and refuse any peer that is a descendant of the running
`claude` pid (walk `/proc/<pid>/stat` ppid chain; the turn runs in its own process group).
