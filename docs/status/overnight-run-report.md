# Overnight run 3 — morning report (2026-12-19)

Base tag: `pre-overnight-run` (`05d3e59`). Final HEAD: `TBD`. Contact sheet: `target-port-run/run3/sheet/index.html` (39 paired states: 39 matches, 0 mismatches after Batch FIX; 18 single-sided).

## Ported (`docs/plans/parity.md`)

| Lane | Done | Part | Differs | Missing | Total |
|---|---:|---:|---:|---:|---:|
| P · Protocol + daemon | 22 | 1 | 1 | 0 | 24 |
| C · Canvas | 37 | 1 | 0 | 0 | 38 |
| M · Chat window | 70 | 1 | 1 | 0 | 72 |
| V · Views | 32 | 0 | 0 | 0 | 32 |
| S · Settings, Hub, menus | 36 | 2 | 0 | 0 | 38 |
| **All** | **197** | **5** | **2** | **0** | **204** |

Still `part` (5) or `differs` (2):
- `P23` (part): Claude only; no Antigravity or Codex usage (decided for v0).
- `C38` (part): vertical scrollbar pill drags and lit track pages; no horizontal bar, paging jumps instead of smooth scroll.
- `M37` (part): all four rejection labels and `you: "text"` show live; deny reason is not stored on the tool call so after restart it reads `"denied"`.
- `S7` (part): 170 ms Hub fade-in done; `parity.md` lists 140 ms fade-out unwired (addressed in Batch FIX `f76e8e1`; `parity.md` re-check `TBD`).
- `S35` (part): Claude Usage page and fold done; no other providers (decided for v0).
- `P16` (differs): app cycles Ask / Auto / Plan / Bypass; page cycles Auto / Plan / Bypass (kept by decision).
- `M50` (differs): branch tiles keep the close-branch button with undo; page hides it (kept by decision).

## Numbers (`scripts/perf.sh`, release, median of 3)

`frame_ms` is time inside `Workbench::render`. Mid (`f55e4d9`, OPT part 1) ran while three lanes compiled, so timings are noisy. Targets: UI RSS ≤ 1/5 baseline (~57–67 MB), frame and start-up 2.5× faster.

| Scenario | Baseline (`c9209e4`) UI / daemon RSS · frame p50/p95 · start-up | Mid (`f55e4d9`) UI / daemon RSS · frame p50/p95 · start-up | Final |
|---|---|---|---|
| `idle` | 285 / 11.5 MB · 0.18/0.26 ms · 743 ms | 45 / 12.0 MB · 0.21/0.29 ms · 202 ms | `TBD` |
| `long-chat` | 336 / - MB · 0.12/0.17 ms · 673 ms | 50 / - MB · 0.11/0.16 ms · 194 ms | `TBD` |
| `tiles-20` | 303 / - MB · 0.41/0.52 ms · 649 ms | 60 / - MB · 0.41/0.55 ms · 190 ms | `TBD` |
| `stream` | 305 / 13.2 MB · 0.14/0.25 ms · 650 ms | 65 / 13.2 MB · 0.13/0.25 ms · 181 ms | `TBD` |
| `drag` | 287 / - MB · 0.15/0.21 ms · 648 ms | 44 / - MB · 0.16/0.24 ms · 201 ms | `TBD` |

## Calls made

- Rename limit stays 80 (code), not guide text's 32.
- Chain button visible and inert; daemon link data kept.
- Right radial and branch handle removed now that the message branch button exists.
- Branch close/delete button with undo kept (page hides it).
- Permission modes stay Ask / Auto / Plan / Bypass (page has three).
- Fonts stay Geist (the UX page itself uses Geist; Source Serif / DM Sans is demo-only).
- Hiding a reply goes on the `u` undo stack.
- "Fold": chat windows fold to a 32 px strip; section branches dock onto their message version switcher.
- Usage and Cost are Claude-only; empty providers hidden.
- Existing keys stay; only keys named in parity rows added.
- Section and Tidy buttons removed with the section layout; `relax` stays.
- Integrated GPU stays the default (`CLERSE_GPU` override; loads only the screen GPU's Vulkan driver).
- Process: one protocol-record owner per lane; merge commits per batch (no squash).

## Failed or reverted

None merged and reverted. (Trial L1a Helium output in `wt-5` was dropped before merge in favour of Neon; `full-p3` E2E failed as expected before the E2E batch merged.)

## Real tests (`target-port-run/run3/real/results.md`)

- `scripts/real-run3.py` on `claude2` (`target-port-run/bin/real-claude`, `$0.50`/process): **24 / 24 PASS**, 0 FAIL, 28 / 140 processes.
- Covers: send/stream, permissions (allow once / always + remove / deny / deny reason / 10 s timeout), plan/auto/bypass modes, branching (turn, retry/edit/promote, dock/undock), reply hide/edit, btw aside+branch, Views linked+update, `/clear`, model+effort switch (haiku/sonnet), subagents, resume after restart, errors (cancel, moved folder, attachment limit), canvas layout roundtrip, context/cost telemetry, auto-title/describe, text+PNG attachments.
- Spend: `$0.334013` settled across 27 processes + `$0.500000` cap for 1 cancelled process (`turn.cancel`) = `$0.834011` conservative ledger total.
- Post-OPT re-run: `TBD`.

## Spend and account usage

- Real Claude spend (run 3): `$0.834011` on `claude2` (cap $80); `$0.00` on normal binary (cap $50). Post-OPT re-run spend: `TBD`.
- Mid-run account snapshots (03:19): `claude2` 5-hour window hit (reset 06:52); `agy` Gemini 5-hour 35% left (reset 06:51), weekly 83% left; main session new 5-hour window at 03:20, week 42% used. End-of-run account usage: `TBD`.

## Guided checklist (owner judgement)

Open the app:
- Normal (starts daemon automatically): `cargo build && target/debug/clerse` (or `cargo build --release && target/release/clerse`).
- Without Claude quota (fake CLI): `CLERSE_CLAUDE_BIN=target/debug/clerse-fake-claude cargo run -p clerse-daemon` in one terminal, then `target/debug/clerse` in another.

Check in order:
1. **Drag and motion feel:** open a chat with a branch tile and a Views window. Drag the section tab to move the section; drag a branch tile header (6 px+) over another tile and drop on the brick landing box; drag a View card out of the Views window (loose) and drop it back in; drag the main chat tab past the section middle to flip sides.
2. **Glide timings:** fold/unfold a section and the Views window (260 ms); double-click a gutter or section edge to reset layout (360 ms); send a first message in a new chat (420 ms composer glide); toggle Expand (`⤢`, 320 ms camera glide).
3. **Integrated-GPU default (`CLERSE_GPU`):** pan, zoom and drag on default launch (uses only the screen GPU's Vulkan driver). Compare with `CLERSE_GPU=any target/debug/clerse` (or `nvidia` / `amd` / `intel`) if you want to weigh discrete GPU feel against RAM and start-up.
4. **Branch delete button kept:** click `×` on a branch tile header in a section, then press `u` to confirm undo restores it.
5. **Dim look:** open two chats on one canvas, click one and check the other recedes to clay colours; click **Focus** in the bottom bar and check all other windows fade to 0.18.

## Not checked

- Final quiet `perfrun after` after OPT-A/B/C merge: `TBD`.
- Final full workspace suite (`fullsuite p4`, including `scripts/e2e-fake.sh` on post-CLEAN/FIX/LEFT/OPT `main`): `TBD`.
- Post-OPT re-run of `scripts/real-run3.py`: `TBD`.
- Probe of "second `u` after a gutter drag" flagged during E2E: `TBD`.
- Final contact sheet refresh after OPT: `TBD`.
- Individual `parity.md` px/ms values and `C8` fit clearances were not re-measured in the status update.
