# Backend plan: what the run 5 UI port skipped or needs

Date: 2026-11-29 · Status: items 1–4 built (ADR 0008 for item 3), 5–6 not built, 7 skipped (see the end); archived 2026-12-07 · Repo at `a44e557`.
Sources: `target/run-notes/run5/port-map-3.md` §3, `port-map-3-menu.md` §3 (both now in the run-notes backup
`~/Backups/clerse/run-notes-2026-12-07.tar.zst`), the run 5 record in `docs/PROGRESS.md`.
Each change here touches the protocol or the daemon, so each is hands-on work (CLAUDE.md): protocol type → test →
`docs/PROTOCOL.md` → owner review, one small commit each.

## Ground truth (read in the code)

- `Project` is `{id, path, name, created_at}` (`clerse-protocol` lib.rs:21; table `projects`, `0001_init.sql`). No title,
  description, star, collection, archive, trash or agent field anywhere.
- `Node` has `created_at`. `turn.send` inserts the assistant node as `Streaming` **at turn start** (`claude.rs` ~387) and emits
  `NodeCreated`, so a running reply's `created_at` is when its turn started.
- `NodeContent` is stored whole in `nodes.content_json` with `serde(default)` fields, so new optional node fields need no migration.
  Project fields do need one (a `0002_*.sql`, applied by `PRAGMA user_version`).
- One turn at a time across the whole daemon: `App.busy: AtomicBool` (`lib.rs:34`), a second `turn.send` gets error `busy`
  (ADR 0001 #5, `claude.rs` ~326).
- UI-only state already has a home: `settings.set {scope, key, value}` (PROTOCOL.md:47; ADR 0004 D6 stores `ui.fork_heads` under
  scope `project:<id>`).

## Summary

| # | Item | Backend needed? | Proposal in one line | Migration | ADR | Effort |
|---|---|---|---|---|---|---|
| 1 | Ticking time in running pills | **No** | UI uses the streaming assistant node's `created_at`. | – | – | S (UI) |
| 2 | Chat title + description | Yes | Optional `title`, `description` + `described_by` on the root node's content; `chat.describe` op; `NodeUpdated` event. | none | yes (new data owner rule) | M |
| 3 | Multiple chats, concurrent turns | Yes | `busy` per root chain instead of global. | none | yes (changes ADR 0001 #5) | M |
| 4 | Stars, collections, archive, trash | Yes | Project + chat flags; `project.update` / `chat.update` ops. | 0002 for projects | no | M |
| 5 | Agent per workspace/chat (Codex mark) | Not for v0 | Field only makes sense once a second agent CLI is driven. Post-v0. | – | yes, then | L |
| 6 | Add drawer: Note, Image, File, Progress | Partly | Image/File = `backend-attach-btw.md` (a); Viewer link = its (b); Note/Progress are UI-only Viewers. | – | – | see that plan |
| 7 | UI prefs (sidebar/details/Suggested collapsed) | No | Already UI-only (`data_dir()/ui-prefs.json`). Optional: move to `settings.set` scope `ui` for one home. | – | – | S (UI) |

Recommended order: 1 (free, UI) → 3 (unblocks the multi-chat design that part B starts with) → 2 → 4. 5 waits for post-v0.

## 1. Ticking time in running pills (no backend)

Run 5 listed this as blocked; it is not. The menu row pill for a running chat can show `now − created_at` of that chat's
newest `Streaming` assistant node; the canvas tab timer may already do the same. Clock skew is nil (daemon and UI on one
machine). After `backend-retry-timing.md` (b) lands, a finished reply also has `finished_at`, which gives "ran for" on done rows.
Owner check: should the menu tick at all, or only the canvas?

## 2. Chat title and description

Preview (v34, 5KNw v4): title editable by the owner; description written by the owner or by the agent; the owner's text
always wins over the agent's; empty chat shows a meta row; `E` edits. Today the UI derives the title from the first prompt
(`derive.rs title_of`), and keeps doing that when no title is stored.

- **Where:** a chat is a root chain, so store on the **root node's** `NodeContent`: `title: Option<String>`,
  `description: Option<String>`, `described_by: Option<Author>` (`owner` | `agent`). JSON field, no migration.
- **Op:** `chat.describe {node_id (root), title?, description?, by}` → `null`. Daemon rule: an `agent` write never replaces
  an `owner` value (returns `ok` with no change, so the agent path cannot fail a turn). Emits `NodeUpdated`.
- **Who writes as `agent`:** open. Options: (a) the UI asks for a one-line summary after the first reply (costs a turn,
  needs owner OK, haiku); (b) the daemon takes the first sentence of the first reply (free, crude); (c) never in v0.
  Recommend (b) behind the same op so (a) can replace it.
- **Tests:** owner write then agent write keeps owner text; agent then owner replaces; unknown root → error; event emitted.
- **Owner questions:** branch windows get their own title, or inherit the root's? Agent-written descriptions in v0 at all?

## 3. Multiple chats: concurrent turns

The preview's multi-chat runs turns in two chats at once. The daemon refuses that today (`busy` is global). The DAG and
protocol already allow several roots per project, so this is the only backend blocker for multi-chat.

- **Proposal:** replace `App.busy: AtomicBool` with a set of busy **root ids** (`Mutex<HashSet<NodeId>>`); `turn.send` finds the
  root of `node_id`'s chain and rejects with `busy` only if that root is running. `turn.cancel` gains `node_id` (today it takes
  `{}` and cancels the one turn) and cancels that chain's turn. The `Busy` guard keeps its RAII release, keyed by root.
- **Why per root, not per project:** two chats in one workspace is the preview's main case. Per project would block it.
- **Risk:** two `claude` processes in one working directory editing the same files. Already true across projects; SPEC §4.3
  says fork shares the working directory. Needs an ADR amending ADR 0001 #5 and a line in HUMAN.md "Known gaps".
- **Also check:** permission bridge with two live turns (request ids are already per turn, verify nothing assumes one);
  `allow_always` is per tool name daemon-wide (audit-backend I3), so an "always" in chat A also approves chat B.
- **Tests:** two roots send at once, both stream; same root twice → `busy`; cancel A leaves B running; fake-claude only.
- **Owner question:** cap the number of concurrent turns (quota)? Recommend a setting, default 2.

## 4. Stars, collections, archive, trash

Menu rows in the preview: star on workspaces and chats; collections (own view, sidebar rows, Collection chip); Starred,
Archive, Trash views. The app shows none of them on live data (run 5 did not fake them).

- **Workspace:** migration `0002`: `projects.starred INTEGER NOT NULL DEFAULT 0`, `collection TEXT NULL`,
  `state TEXT NOT NULL DEFAULT 'active'` (`active` | `archived` | `trashed`), `trashed_at INTEGER NULL`. `Project` gains the
  same fields (`serde(default)` for old clients). Op `project.update {project_id, starred?, collection?, state?}` → `Project`;
  event `ProjectUpdated`.
- **Chat:** same three fields on the root node's content (JSON, no migration); op `chat.update` (or fold into `chat.describe`
  as one `chat.update` op — recommend one op for both 2 and 4).
- **Trash:** soft delete only; `project.list` hides `trashed` unless `{include_trashed: true}`. Real deletion (and the
  JSONL transcript cache) is a separate, confirmed op later. Nothing is ever removed from the DAG by this plan.
- **Owner questions:** collections as free text or a managed list? Auto-empty trash after N days?

## 5. Agent per workspace or chat (Codex)

The preview shows Claude and Codex marks. The daemon drives only `claude`; the UI hard-codes "Claude Code" (`AGENT`).
A field without a second driver is a fake, so: no change in v0. Post-v0: `agent: String` on project (default `"claude"`),
a driver trait, and the hard rules (official binary, scrubbed env, permission bridge) restated for the new CLI in an ADR.

## 6. Add drawer rows

Run 5 drew Note, Image, File, Progress disabled. Image and File need `backend-attach-btw.md` (a) attach; a Viewer linked to
its chat needs its (b). Note and Progress are Viewers built from data the UI already has (an editable note needs the
multi-line editor, HUMAN.md run 4 item; Progress = the plan card's TodoWrite steps). No new backend item.

## 7. UI prefs

Run 5 put collapse states in `data_dir()/ui-prefs.json`, written only by the UI. That breaks no rule (the DAG is untouched),
but it is a second home next to `settings.set`. Optional UI-only follow-up: store them under `settings.set` scope `ui`
(global, not per project) and delete the file code. Owner call; no protocol change either way.

## Unverified, in one place

- That nothing in the permission bridge assumes one live turn (item 3). Check: read `permissions.rs` request-id handling.
- That the canvas tab timer already uses `created_at` (item 1). Check: `derive.rs` turn time.
- Whether `turn.cancel {}` callers exist outside the UI (tape replays?) before adding a required `node_id` (item 3); make it
  optional to stay compatible.

## Built on `v0.1` (run 6)

Items 1, 2, 3, 4 done; 7 skipped (owner call, no behaviour change); 5 and 6 as planned (nothing). Calls made on the open questions:
- 1: the menu ticks (running time in thread rows, pickups); the canvas tab already did. UI only.
- 3: busy per root, cap `global/max_concurrent_turns` default 2 (1-8); `turn.cancel {node_id?}` (none = all); ADR 0008; request ids namespaced `"<node_id>:<cli id>"` (the CLI's ids collide across processes). `allow_always` is per (project, tool), not daemon-wide as this plan said: an "always" in one chat approves that tool in every chat of the workspace (HUMAN.md Known gaps).
- 2 + 4: one op `chat.update` and one `project.update`; migration 0006; agent text = first sentence of the first reply (option b), owner beats agent per field; branch windows keep UI-only titles (ADR 0004 D6), chat windows use the root's; collections are free text; no auto-empty trash; trash is soft.
- Not built on live data: the Organize screen (several marked workspaces, "Move to"), the Collections sidebar/view, the preview's Recent/Running views, a multi-line description editor (`E` edits one line in the composer).
