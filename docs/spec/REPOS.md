# Repos of a chat

Design of 2026-12-27. The decision is ADR 0047. The table at the end says what is built.

**[C]** marks a choice by Claude. Everything else the owner decided on 2026-12-27. Looks: entry `repo`, "Add a repo to a chat", in `docs/artifact/preview/previews.html`; the owner approved it.

## Goal

A project lives in Clerse, not in a repository. A chat gets the repos it needs, one or several, and its agent works inside the first. The repo stays clean, and whoever goes back to the plain CLI in that repo finds the conversation there.

Words: the **Clerse folder** is `~/.clerse/<project>/`, with the project's own `CLAUDE.md`, `AGENTS.md` and `.claude/`. A **repo** is any folder the user adds, git or not. The **working repo** is the first in a chat's list.

## What the user sees

- **A folder pill** in the message box: "No repo", the name, or "3 repos". Its popup lists the names, each with an x, and "Add folder...". Nothing else: no labels, no recent ones.
- **One quiet line** in the chat: "Added X", "Added X and Y", "Removed X".
- A change counts from the next message. A running reply goes on as it is.
- The agent works in the first repo. Remove it, and the next one is first; remove the last, and the agent works in the Clerse folder again. Removing touches nothing in the repo, and the chat still remembers what it read.
- A repo that is gone is greyed out, with its x. The chat says so before anything is sent. Enter looks again, and sends when it is back.
- If a repo brings settings of its own (ADR 0032), the question comes when it is added. It goes when the repo is removed, and a message that waited for the answer goes out **[C]**.
- **New** in the Hub makes a blank project. A new chat starts with the repos of the chat used last on that canvas. `clerse` started in a repo makes the Clerse folder and adds that repo. Chats from before go on, with their folder shown as an added repo.
- **Per project, where new rules and skills go:** in Clerse (default); in Clerse and linked into the repo; in the repo.
- Two chats may work in one repo, with the warning we have ("also edited in ..."). A chat is one of the five on a canvas however many repos it has.

## Data

One new migration per job, always the next free number.

| Where | What |
|---|---|
| `projects.home TEXT NULL`, unique | the Clerse folder. `path` stays what it was: the folder the project was opened for. A blank project has both the same |
| `chat_repos (chat_id, path, position)` | the list of a chat, one for all its branches **[C]**. Filled for every chat there is with its project's folder |
| `NodeContent.repos: Option<Vec<String>>`, on the user's message | the list this message ran with. Absent: from before, so the project's folder; migration 0012 takes it from the messages of the builds that kept the list but still ran in the project's folder. A side question keeps its own |
| `folder_answers (path, driver, answer_json, unresolved)` | the answers about a folder's own settings, by path and CLI **[C]**. They stood in `settings` per project before and are copied. `unresolved` marks a copy until its path's links are resolved, which SQL cannot do: at the next start, or when its drive is back. If two then meet at one folder, a no stays |
| `projects.rules_go TEXT` | where new rules and skills go: `clerse`, `linked` or `repo` |

`NodeContent.repos` is the one record of where a session ran: the quiet lines, the move and the deleting of old session files all follow from it. An addition that is taken back before a message leaves no line **[C]**.

`clerse_protocol::clerse_home()` (new, beside `data_dir`) gives `~/.clerse`; `CLERSE_HOME` replaces it, and if only `CLERSE_DATA_DIR` is set it is `projects/` in there, so no test ever reaches the real one **[C]**. The database stays where it is **[C]**. A folder's name is the project's name with other characters as `-`, and `-2` if it is taken. It never changes later. An added folder in which `clerse_home()` itself lies gets none until the user picks where rules go, so nothing is written into it **[C]**.

## Protocol

All additions; the number stays 4.

| Call or event | |
|---|---|
| `project.create {name?, collection_id?}` | `Project`, blank |
| `Project`, `project.update` | get `rules_go`; `Project` gets `home?` too |
| `repo.list {project_id}` | `ChatRepos[]`: `{chat_id, repos: [{path, there, not_linked?}]}`. `there` is looked up now; `not_linked` says why a link could not be made |
| `repo.add {node_id, path}`, `repo.remove {node_id, path}` | `ChatRepos` of that chat. One repo each, so two windows do not undo each other |
| event `chat_repos_updated {chat}` | the whole `ChatRepos` |
| `branch.create` for a new chat | gets `repos?`; left out: those of the chat used last on this canvas, else the project's folder if it is not the Clerse folder, else none |
| `folder.get`, `folder.answer`, the error `folder_question` and their records | get `path?`; left out: the project's folder |
| `project.files` | gets `node_id?`: files of that chat's repos; `ProjectFiles` gets `paths?`: the full path of each file that is not in the first |
| error `repo_missing` | a repo of the list is not there. Nothing is stored or sent **[C]** |

## The move

A chat whose working repo is another one than its last message ran in goes on in **a copy of the session, opened in the new folder**. This changes ADR 0045 for that one message; after it the chat goes on in the same session again. Side questions, descriptions and questions about the context run where the reply they start from ran **[C]**.

## Rules per CLI

Tried on 2026-12-27 with Claude Code 2.1.358, Codex 0.180.0-alpha.5.1 and Antigravity 1.6.3.

| | Claude | Codex | Antigravity |
|---|---|---|---|
| Move | `--resume SID --fork-session` in the new folder | `thread/fork {cwd}` | `session/fork {cwd}` |
| Clerse folder, other repos | `--add-dir` each, `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD=1` | `writableRoots` | `additionalDirectories` |
| Rules of the Clerse folder | loaded, skills too | the text of its `AGENTS.md` as a developer message by `thread/inject_items` | `AGENTS.md` of each folder is read |
| Where to put new rules | one line, `--append-system-prompt` | in that message | a note before the first message there **[C]** |

*Proved:* history is kept; the plain CLI, started in the repo, finds the chat; most of Claude's cache holds (about 4,500 new tokens once, with 50,000 in the chat); a changed `CLAUDE.md` reaches an old chat at the next process start; Claude followed the one line (one try).
*Proved on 2026-12-29* (`DRIVERS.md` §4.6, "Tried when a chat's repos change"): with one of two repos removed, all three go on in the other and know what was said (Antigravity: seen in one message sent by hand); Codex can no longer write in the removed one; Antigravity reads `AGENTS.md` through the link; Codex knew the rules after a compaction, but only from its own summary, so they are told again.
*Not as hoped:* Claude in Auto still writes in a removed repo when the user names a file there: its classifier decides, not the list of folders.
*Not proved:* that Antigravity in Auto no longer writes in a removed repo; the list of plain interactive `/resume`.

**What differs between them:** only the working repo's hooks run in Claude. Codex gets the rules of the Clerse folder but not its skills: they can be set for a whole app-server only. A "No" to one folder's own settings counts for the whole chat, because Claude takes or leaves them together (`--setting-sources user`). The Clerse folder's skills are off then too, and the question's card says so **[C]**.

**The line** for `clerse` and `linked`: "This project's own files (CLAUDE.md, .claude, notes, rules) live in <Clerse folder>, never in the repository: write lasting rules to <Clerse folder>/CLAUDE.md." With `repo` there is no line: the agents write there by themselves. Never a deny rule.

**`linked`:** each git repo of the project gets `CLAUDE.local.md`, a link to the Clerse folder's `CLAUDE.md`, named in the file that `git rev-parse --git-path info/exclude` gives. Plain Claude then reads the project's rules, and git does not show the file. A `CLAUDE.local.md` that is not our link is never touched. Our own processes leave the link out (`claudeMdExcludes`), or they would read the rules twice **[C]**.
- The line stands below a comment of ours that names the repo and the rules. Worktrees and folders of one repository share the exclude file, so each has its own two lines. Only these go again, and only a link that leads exactly to this project's `CLAUDE.md`.
- The setting `links` of the project (`project:<id>`) names each repo before anything is written there, with the reason if it got no link. So a repo whose drive was away is still cleaned later: with the next message in the project, or when the daemon starts.
- No link, and `not_linked` says why: no git repository; a `CLAUDE.local.md` that is not ours, or that the repo tracks; another project's link; a `.gitignore` that lets the file in again; git or the folder does not answer within 3 s; a repo with `AGENTS.md` and no `CLAUDE.md`, for beside a `CLAUDE.local.md` Claude does not read `AGENTS.md` (tried, `DRIVERS.md` §4.6).
- Whenever lines go from an exclude file, those of this project whose folder is not there go too: the repo was moved.

**Claude's memory:** a blank project keeps it in its Clerse folder (`autoMemoryDirectory`). A project opened for a folder leaves it where Claude has it, or it would seem lost **[C]**.

**After the upgrade** projects that exist have `repo`, and no Clerse folder until the user picks another choice or a chat has no repo left. So their CLIs start with the very same arguments as before **[C]**.

`AGENTS.md` in a Clerse folder is a link to its `CLAUDE.md`, so there is one text for all three **[C]**.

## Traps

- What we pass with `--settings` must be one JSON: the `ConfigChange` hook of `keep_own_settings`, the memory and the excludes.
- Every added folder can bring settings, the Clerse folder too, for agents write there. The question (ADR 0032, 0035) is asked for each, and `still_used`, `settings_held` and `start_says` must not look for a project at that path: a repo is none, and the start would fail.
- A parked process fits only if all of its folders and the line are the same. The Codex sandbox and `Access::differs` compare the exact list, never "at least".
- The hourly sweep (ADR 0015) deletes by folder and session id. Every session goes there with the folder it ran in.
- A new line or folder in the arguments is another prompt prefix. Chats and their side runs must get the same, or each side question pays for the whole chat.
- "Always allow" stays per project, so it holds in all its repos.

## Rejected

- The agent runs in the Clerse folder with the repo added: the repo's hooks do not run, and plain `claude` in the repo does not find the chat.
- A symlink from the repo to the session file: `claude --continue` skips it. Moving the file works but means handling the CLI's files.
- One repo for a whole canvas: the canvas is there to move between projects.
- A deny rule against writing into the repo's `CLAUDE.md`: it also stops the user who wants that.
- `set_cwd` and `/cd` in a running process: refused, or not there with `-p`.
- A list of repos per branch: one more thing to keep in mind, and nobody asked for it.

## What is built

| Part | State |
|---|---|
| The answers about a folder's own settings go by its path: `folder_answers`, `path` in `folder.get`, `folder.answer` and their records | built |
| `~/.clerse`: `clerse_home`, `projects.home`, `projects.rules_go`, `project.create` | built |
| The list of a chat: `chat_repos`, `repo.list`, `repo.add`, `repo.remove`, `chat_repos_updated`, `repos` in `branch.create`, `NodeContent.repos`, and `open_chat` in one of the repos. `open_chat` with the folder of another workspace makes the chat in that workspace, as before | built |
| Every start works in the first repo, or in the Clerse folder: the type `Folders`, the move, `repo_missing`, the question about each folder, and old session files deleted where they ran. Without a copy: a move after a stopped reply goes as text | built |
| Claude gets the Clerse folder, the other repos, the line and a blank project's memory (`DRIVERS.md` §4.6) | built |
| Codex gets the Clerse folder, the other repos, the text of `AGENTS.md` and the line (`DRIVERS.md` §4.6) | built |
| Antigravity moves with a copy and gets the Clerse folder, the other repos and the line (`DRIVERS.md` §4.6) | built |
| **New** in the Hub asks for a name and makes a blank project | built |
| The folder pill in the message box, its tooltip and popup; the picks of the empty box | built |
| In the chat: the lines "Added X" and "Removed X", the stop and its words while a repo is gone, and the question about an added repo right after the add. A repo picked in the empty box is asked about at the send | built |
| `linked`: the link in each repo, its line in git's exclude file, `not_linked`, `claudeMdExcludes` (`features/links.rs`) | built |
| Settings, Rules: the choice of where new rules go, per project | built |
| `@` lists the files of all repos of the chat, "changed files" counts in each, a tool row names a file by the repos its message ran with, and `session.list` and `session.open` know the repos and the Clerse folder | built |
| Everything else on this page | designed |
