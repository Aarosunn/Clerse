# Hand test: what only a person on a real display can check (2026-12-20)

About 10 minutes. Build and start (repo root):

```
export CARGO_PROFILE_RELEASE_LTO=false
cargo build --release -p clerse-ui -p clerse-daemon
target/release/clerse
```

For each line: fine / wrong, and a screenshot if wrong. Compare with the page (`docs/artifact/ux.html`) when unsure.

## 1. Zoom and camera (merged 02:45)
- [ ] Two-finger pinch on bare canvas zooms about the pointer.
- [ ] Pinch over a chat window zooms the canvas (does not scroll the chat).
- [ ] Ctrl + scroll zooms, over canvas and over windows.
- [ ] Two-finger scroll over a chat scrolls it; over bare canvas it pans.
- [ ] `+` / `-` and the zoom buttons glide with no visible steps.
- [ ] Shrink the window to a narrow tile, then grow it: the chat's section refits both ways.
- [ ] Close and reopen in a small window: the section opens fitted, not overflowing.

## 2. Chat (merged 03:07)
- [ ] Zoom far out, scroll a long chat fast: real text everywhere, never grey bars or blank bands.
- [ ] Send a message on real Claude: the reply's text appears at an even pace with a soft fade, no lumps, no jumping.
- [ ] While the turn runs, the working mark at the end of the thread animates the whole time; it stops when the turn ends.
- [ ] A tool call's spinner turns for as long as the tool runs.
- [ ] Clicking a reply shows no bar at its left; `j` / `k` shows the bar on your own messages only.
- [ ] No "Add a description" line under the title when there is none.
- [ ] The working mark is brick and cream (as the page). Keep, or grey?

## 3. Still in progress (do not judge yet)
- Context popup and model picker, model name, sideways scroll in a file View, "connecting to daemon" at start-up.
- About 46 smaller motion differences (message entry, `/clear` fade, hover bars, Hub sidebar, press states, scrollbars).

## 4. Feel (no right answer; say what bothers you)
- [ ] Hub at your window size: too large? (It matches the page at display scale 1.5; shrinking needs a UI scale setting.)
- [ ] Dragging windows, sections and View cards: any lag behind the pointer?
- [ ] Panning with 5+ windows open: smooth?
- [ ] Text sharpness at 100% and at a fitted zoom such as 66%.
- [ ] Anything that pops instead of animating, or animates where the page does not.

## 5. One real task
Do one small real Clerse change inside Clerse (15+ minutes, real Claude, a permission prompt, a file View, a branch).
Note every moment you reach for the terminal or the old tool instead.
