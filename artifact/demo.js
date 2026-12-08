/* Clerse preview: the scripted presentation flow. Nine steps, each started by the presenter; nothing advances by itself.
   API: window.DEMO = { steps: [{ id, title }], go(n), next(), prev(), reset(), off(), current, busy, on }   (n and current are 1-based; 10 = after the last step)
   Demo mode is on with ?demo=1 or after DEMO.reset(). While it is on: right arrow / space = next, left arrow = prev.
   A "demo:step" event on window ({ detail: { current, busy } }) fires whenever either changes.
   How it reaches the page: index.html exposes two hooks, C.dk (one chat's helpers) and window.__demo.dk (the canvas helpers).
   go(n) = reset the canvas, then replay steps 1..n-1 with every wait at zero (x.fast), so a step's end state has one definition. */
(() => {
  const TITLES = [
    "Hub: open a workspace",
    "Four turns: reply, tools, plan, scroll",
    "A side question while it runs",
    "Everything closes, ready for branches",
    "One prompt, three branches at once",
    "Three permissions at once, one click each",
    "Tests pick the winner, others fade back",
    "Branches clear, ready for Codex",
    "Codex branch draws the app icon"
  ];
  const STOP = Symbol("demo stop"), $ = (s, r = document) => r.querySelector(s), sleep = ms => new Promise(r => setTimeout(r, ms));
  let on = false, pos = 0, busy = false, tok = 0, gate = null, dot = null, hubData = null, linkObs = null, fanState = null, lastCam = null;
  const emit = () => window.dispatchEvent(new CustomEvent("demo:step", { detail: { current: pos + 1, busy } }));
  /* x: one run's context. w waits (zero when fast), real always waits; both stop the run once a newer go() has started */
  const mkX = fast => {
    const t = tok, live = () => t === tok;
    const wait = ms => live() ? new Promise((res, rej) => setTimeout(() => live() ? res() : rej(STOP), ms)) : Promise.reject(STOP);
    return { fast, live, real: wait, w: ms => wait(fast ? 0 : ms) };
  };

  /* ---- the story: one small task in the clerse workspace ---- */
  const Q2 = "How do pending permission requests wait right now?";
  const A2 = "Each pending request is stored as a oneshot channel in a map keyed by request id. Nothing sets a deadline on it, so it waits until you answer.";
  const Q3 = "Make permission requests time out and deny if I walk away. Clamp bad values on load.";
  const Q4 = "Put the plan together and add the timeout setting first.";
  const PLAN = ["Read how a pending request waits", "Add a timeout setting, clamped", "Deny the request when the timer fires", "Run the checks"];
  const GROW_TURNS = [
    { q: "What default timeout should we use when the setting is missing?", a: "60 seconds. Long enough to read a short diff, short enough that a forgotten prompt does not sit open all afternoon." },
    { q: "What if I click Allow right as the timer fires?", a: "The wait removes the map entry as soon as it ends. Whichever side finishes first wins, and the late answer is ignored cleanly." },
    { q: "Log timed-out requests so I can see what was denied while I was away.", a: "Will do. I'll log the request id, tool name, and wait time at warn level, and mark the entry as timed out in the history." }
  ];
  const Q6 = "Add timeout logging to permissions.rs and get ready for the timer.";
  const BTW_Q = "What does clamp do to a bad value?";
  const BTW_A = "It pulls the value back into the allowed range instead of rejecting it. A timeout of 0 becomes 5 s and 9999 becomes 600 s, so a typo can never switch the timeout off.";
  const Q7 = "Implement the timer in permissions.rs. Try three ways in parallel so I can pick.";
  const TRIES = [
    { name: "Sweep task", ask: "Use one background task to expire old requests.", t0: 500, editMs: 1400, c: [38, 4], how: "Store a deadline per request and run a 1 s sweep loop to deny expired entries.", cmd: "cargo test -p clerse-daemon", testMs: 950, pass: false, badge: "2 failed", meta: "19 passed · 2 failed", sum: "2 timing tests failed: a deny can land up to 340 ms late." },
    { name: "Timer per request", ask: "Spawn a timer task for each pending request.", t0: 380, editMs: 1200, c: [24, 2], how: "Spawn a task alongside each oneshot channel and abort it when an answer arrives.", cmd: "cargo test -p clerse-daemon", testMs: 1250, pass: false, badge: "1 failed", meta: "20 passed · 1 failed", sum: "1 cleanup test failed: dropped request leaked its timer handle." },
    { name: "Timeout on the wait", ask: "Wrap the oneshot wait in tokio::time::timeout.", t0: 260, editMs: 1000, c: [7, 1], how: "Wrap rx.await directly in tokio::time::timeout and remove the map entry after.", cmd: "cargo test -p clerse-daemon", testMs: 1500, pass: true, badge: "21 passed", meta: "21 passed · 0 failed", sum: "All 21 tests pass. Smallest change, one function, no extra state." }
  ];
  const Q10 = "We also need an app icon for Clerse. Hand that off to Codex on a branch.";
  const CODEX_ASK = "Draw a clean app icon for Clerse: the mark on dark clay, sharp at View size and small sizes.";
  const CODEX_ANS = "Drew icon.svg and opened it in a View beside this branch. Flat vector mark on dark clay.";
  const CAPTION = "icon.svg · made by Codex · 512 × 512";
  const BLANK_IMG = "data:image/svg+xml," + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512"></svg>');
  const CODEX = '<svg viewBox="0 0 24 24"><path fill="currentColor" fill-rule="evenodd" clip-rule="evenodd" d="M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z"/></svg>';
  const F_PERM = "crates/clerse-daemon/src/permissions.rs", F_SET = "crates/clerse-daemon/src/settings.rs", F_PROTO = "docs/PROTOCOL.md";
  const TEXT = {
    [F_PERM]: ["/// Requests waiting for the user's answer, keyed by request id.", "pub struct PendingRequests {", "    map: Mutex<HashMap<RequestId, oneshot::Sender<Decision>>>,", "}", "", "impl Permissions {", "    pub async fn wait(&self, id: RequestId) -> Decision {", "        let rx = self.pending.register(id);", "        rx.await.unwrap_or(Decision::Deny)", "    }", "}"],
    [F_PROTO]: ["## permission.request", "", "The daemon sends one per tool call that needs approval.", "The client answers with `permission.decide { id, decision }`.", "", "A request with no answer stays pending."],
    hits: ["crates/clerse-daemon/src/permissions.rs:14:    pending: PendingRequests,", "crates/clerse-daemon/src/permissions.rs:41:        let rx = self.pending.register(id);", "crates/clerse-daemon/src/ipc.rs:88:            self.permissions.pending.resolve(id, decision);", "docs/PROTOCOL.md:212:A request with no answer stays pending."]
  };
  const EDITS = {
    [F_SET]: { kind: "edit", hunks: [
      { o: 18, n: 18, lines: [" pub struct PermissionSettings {", "     pub mode: PermissionMode,", "+    /// Seconds a request may wait for an answer. Clamped on load.", "+    pub timeout_secs: u64,", " }"] },
      { o: 31, n: 33, lines: [" impl PermissionSettings {", "+    pub const TIMEOUT_RANGE: RangeInclusive<u64> = 5..=600;", "+", "+    pub fn timeout(&self) -> Duration {", "+        let (lo, hi) = Self::TIMEOUT_RANGE.into_inner();", "+        Duration::from_secs(self.timeout_secs.clamp(lo, hi))", "+    }", "+", "     pub fn load(path: &Path) -> Result<Self> {"] }
    ] },
    [F_PERM]: { kind: "edit", hunks: [
      { o: 39, n: 39, lines: ["     pub async fn wait(&self, id: RequestId) -> Decision {", "         let rx = self.pending.register(id);", "-        rx.await.unwrap_or(Decision::Deny)", "+        // No answer in time is a deny; the entry is removed either way.", "+        let answer = tokio::time::timeout(self.settings.timeout(), rx).await;", "+        self.pending.remove(id);", "+        match answer {", "+            Ok(Ok(decision)) => decision,", "+            _ => Decision::Deny,", "+        }", "     }"] }
    ] }
  };

  /* ---- reaching the page ---- */
  const KIT = "({ demo, SCRIPTS, EDITS, FILE_TEXT, dMsgs, dBox, dInput, dChips, win, head, box, side, sideQ, sIn, sBody, sActs, branches, vws, bLinks, sec, afterPlace, sayLine, scriptWait, runScript, send, runGroup, pCard, planSet, planStep, planOpen, editOf, editItem, editLines, diffCount, countsHtml, finishTool, ticker, setStatus, toEnd, paintLogo, dm, openSide, closeSide, askSide, btwRefresh, makeBwin, posBranches, syncCtx, syncChips, setBS, selWin, selMsg, vwAdd, vwEdit, vwMake, vwShow, vwLink, WRENCH, SPIN, BR_ICON })";
  const canvas = () => window.__demo.dk("({ camFit, snapFit: r => { cancelAnimationFrame(zoomAnim); const W = play.clientWidth, TOP = 50, H = play.clientHeight - 74 - TOP; zoom = clampN(Math.min(1, (W - 64) / r.w, (H - 48) / r.h), ZOOM_MIN, ZOOM_MAX); panX = W / 2 - (r.x + r.w / 2) * zoom; panY = TOP + H / 2 - (r.y + r.h / 2) * zoom; applyCam(); placeAll(); }, LOREM, BODY_D, PANE_D, at: () => ({ x: panX, y: panY, z: zoom }) })");
  let inSync = false;

  /* Vertical anchor on the parent chat's right edge for a message element (world units). */
  const msgY = (k, el) => {
    const wr = k.win.getBoundingClientRect(), z = canvas().at().z || 1;
    const lo = k.box.y + k.head.offsetHeight + 18, hi = k.box.y + k.box.h - 24;
    if (!el || !el.isConnected) return (lo + hi) / 2;
    const r = el.getBoundingClientRect();
    return Math.max(lo, Math.min(hi, k.box.y + (r.top + Math.min(r.height * 0.5, 22) - wr.top) / z));
  };

  /* Draw clean smooth curves for demo branches (3-way fan and solo Codex branch) and Codex's View. */
  const syncLinks = k => {
    if (!k || !k.win.isConnected || inSync) return;
    inSync = true;
    try {
      const xa = k.box.x + k.box.w + 2;
      const fanBs = k.branches.filter(b => b._dmKind === "fan" && !b.hidden && b.el.isConnected && b.el.style.display !== "none");
      if (fanBs.length) {
        const ya = msgY(k, fanBs[0].from);
        const xs = fanBs.map(b => parseFloat(b.el.style.left) || 0);
        const ys = fanBs.map(b => parseFloat(b.el.style.top) || 0);
        const minX = Math.min(...xs), minY = Math.min(...ys);
        fanBs.forEach(b => {
          const bx = parseFloat(b.el.style.left) || 0, by = parseFloat(b.el.style.top) || 0, bw = b.el.offsetWidth || FW;
          const cx = bx + bw / 2, ty = by + 1;
          let d;
          if (ya <= minY - 26) {
            const bend = Math.min(44, Math.max(18, (cx - xa) * 0.35)), dy = ty - ya;
            d = `M${xa.toFixed(1)} ${ya.toFixed(1)}H${(cx - bend).toFixed(1)}C${(cx - bend * 0.35).toFixed(1)} ${ya.toFixed(1)} ${cx.toFixed(1)} ${(ya + dy * 0.35).toFixed(1)} ${cx.toFixed(1)} ${ty.toFixed(1)}`;
          } else {
            const topY = minY - 46;
            const gx = xa + Math.max(24, Math.min(44, (minX - xa) * 0.56));
            const r = Math.min(18, (gx - xa) * 0.45, Math.max(4, Math.abs(ya - topY) * 0.45));
            const bend = Math.min(44, Math.max(18, (cx - (gx + r)) * 0.45)), dy = ty - topY;
            d = `M${xa.toFixed(1)} ${ya.toFixed(1)}H${(gx - r).toFixed(1)}Q${gx.toFixed(1)} ${ya.toFixed(1)} ${gx.toFixed(1)} ${(ya - r).toFixed(1)}V${(topY + r).toFixed(1)}Q${gx.toFixed(1)} ${topY.toFixed(1)} ${(gx + r).toFixed(1)} ${topY.toFixed(1)}H${(cx - bend).toFixed(1)}C${(cx - bend * 0.35).toFixed(1)} ${topY.toFixed(1)} ${cx.toFixed(1)} ${(topY + dy * 0.35).toFixed(1)} ${cx.toFixed(1)} ${ty.toFixed(1)}`;
          }
          b.path.setAttribute("pathLength", "100");
          if (b.path.getAttribute("d") !== d) b.path.setAttribute("d", d);
        });
      }
      k.branches.filter(b => b._dmKind === "solo" && !b.hidden && b.el.isConnected && b.el.style.display !== "none").forEach(b => {
        const ya = msgY(k, b.from);
        const bx = parseFloat(b.el.style.left) || 0, by = parseFloat(b.el.style.top) || 0, bh = b.el.offsetHeight || 360;
        const ey = Math.max(by + 58, Math.min(by + bh - 44, ya - 16));
        const dx = Math.max(24, bx - xa);
        const d = `M${xa.toFixed(1)} ${ya.toFixed(1)}C${(xa + dx * 0.5).toFixed(1)} ${ya.toFixed(1)} ${(bx - dx * 0.5).toFixed(1)} ${ey.toFixed(1)} ${(bx + 1).toFixed(1)} ${ey.toFixed(1)}`;
        b.path.setAttribute("pathLength", "100");
        if (b.path.getAttribute("d") !== d) b.path.setAttribute("d", d);
      });
      k.vws.filter(v => v.branch && v._dmLine && v.el.isConnected).forEach(v => {
        const b = v.branch, vis = !v.hid && !b.hidden && b.el.style.display !== "none";
        v.el.style.display = v.line.style.display = vis ? "" : "none";
        if (!vis) return;
        const bx = (parseFloat(b.el.style.left) || 0) + b.el.offsetWidth + 2;
        const by0 = parseFloat(b.el.style.top) || 0, bh = b.el.offsetHeight || 360;
        const vx = (parseFloat(v.el.style.left) || 0) - 2, vy = (parseFloat(v.el.style.top) || 0) + 76;
        const by = Math.max(by0 + 56, Math.min(by0 + bh - 40, vy));
        const dx = Math.max(16, vx - bx);
        const d = `M${bx.toFixed(1)} ${by.toFixed(1)}C${(bx + dx * 0.5).toFixed(1)} ${by.toFixed(1)} ${(vx - dx * 0.5).toFixed(1)} ${vy.toFixed(1)} ${vx.toFixed(1)} ${vy.toFixed(1)}`;
        v.line.setAttribute("pathLength", "100");
        if (v.line.getAttribute("d") !== d) v.line.setAttribute("d", d);
      });
    } finally { inSync = false; }
  };

  /* Patch the demo chat once: keep branches outside the parent section frame and own their connector curves. */
  const patchChat = k => {
    const C = k.C;
    C.fitSection = () => {
      const els = [k.win, ...k.vws.filter(v => !v.branch && v.el.style.display !== "none").map(v => v.el), !k.sideQ.hidden && k.sideQ].filter(e => e && e.isConnected);
      if (!els.length) return;
      /* the side question grows upward from its top coordinate */
      const rs = els.map(e => [e.offsetLeft, e.offsetTop - (e === k.sideQ ? e.offsetHeight : 0), e.offsetWidth, e.offsetHeight]);
      const L = Math.min(...rs.map(r => r[0])), T = Math.min(...rs.map(r => r[1])), R = Math.max(...rs.map(r => r[0] + r[2])), B = Math.max(...rs.map(r => r[1] + r[3]));
      const m = 28, ag = C.agTop || 0, sig = [L, T, R, B, ag].join();
      if (sig !== k.sec._k) {
        k.sec._k = sig;
        Object.assign(k.sec.style, { left: L - m + "px", top: T - m - 22 - ag + "px", width: R - L + 2 * m + "px", height: B - T + 2 * m + 22 + ag + "px" });
      }
      if (k.sec.dataset.st !== C.state) k.sec.dataset.st = C.state;
      const title = C.titleEl.textContent.trim() || "New chat";
      if (k.sec.firstChild.textContent !== title) k.sec.firstChild.textContent = title;
    };
    k.afterPlace.push(() => syncLinks(k));
    k.dMsgs.addEventListener("scroll", () => syncLinks(k));
    if (linkObs) linkObs.disconnect();
    linkObs = new MutationObserver(() => syncLinks(k));
    linkObs.observe(k.bLinks, { attributes: true, subtree: true, attributeFilter: ["d"] });
  };

  const chat = () => {
    const C = window.__chats.list[0];
    if (!C._dm) { C._dm = Object.assign(C.dk(KIT), { C }); patchChat(C._dm); }
    return C._dm;
  };
  const key = k => window.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  /* glide the camera to a world rectangle (or to what a list of elements covers) */
  const look = async (r, x) => {
    /* the deck's slide list covers the left of the canvas: fit the scene into what is left of it */
    const dk = $("#deck.dk-sideon"), p = window.__frame.play, S = dk && !dk.hidden ? Math.max(0, (parseFloat(getComputedStyle(dk).getPropertyValue("--side")) || 0) - p.getBoundingClientRect().left) : 0;
    if (S) { const z = Math.max(0.4, Math.min(1, (p.clientWidth - S - 64) / r.w, (p.clientHeight - 172) / r.h)); r = { x: r.x - S / z, y: r.y, w: r.w + S / z, h: r.h }; }
    lastCam = r; if (x.fast) { canvas().snapFit(r); return; } canvas().camFit(r); await x.w(460); };
  const span = els => {   /* what a list of elements covers, in world units (uses style coords on canvas windows so spawn scale never skews it) */
    const p = canvas().at(), pr = window.__frame.play.getBoundingClientRect(); let L = 1e9, T = 1e9, R = -1e9, B = -1e9;
    els.filter(e => e && e.isConnected && e.offsetParent !== null).forEach(e => {
      if (e.parentNode && e.parentNode.classList && e.parentNode.classList.contains("pcam")) {
        const l = parseFloat(e.style.left) || e.offsetLeft, t = parseFloat(e.style.top) || e.offsetTop;
        L = Math.min(L, l); T = Math.min(T, t); R = Math.max(R, l + e.offsetWidth); B = Math.max(B, t + e.offsetHeight);
      } else {
        const r = e.getBoundingClientRect();
        L = Math.min(L, (r.left - pr.left - p.x) / p.z); T = Math.min(T, (r.top - pr.top - p.y) / p.z);
        R = Math.max(R, (r.right - pr.left - p.x) / p.z); B = Math.max(B, (r.bottom - pr.top - p.y) / p.z);
      }
    });
    return { L, T, R, B };
  };
  const fit = (els, x, pad = 30) => { const { L, T, R, B } = span(els); return look({ x: L - pad, y: T - pad - 14, w: R - L + 2 * pad, h: B - T + 2 * pad + 14 }, x); };
  const type = async (ta, text, x, ms = 14) => {
    if (x.fast) return;
    ta.focus({ preventScroll: true });
    for (const ch of text) { ta.value += ch; ta.dispatchEvent(new Event("input")); await x.w(ms + (ch === " " ? 10 : 0)); }
    await x.w(280);
  };
  const stream = async (p, text, x, ms = 26) => {
    if (x.fast) { p.textContent = text; return; }
    for (const wd of text.split(" ")) { p.append(wd + " "); await x.w(ms + Math.random() * (ms * 0.7)); }
  };
  /* the pointer: the preview's own demo dot (screen space), shown only for a click */
  const tap = async (el, x, after = 280) => {
    if (!x.fast) {
      const r = el.getBoundingClientRect(), cx = r.left + Math.min(r.width / 2, 120), cy = r.top + r.height / 2;
      if (!dot) { dot = document.createElement("div"); dot.className = "lkdot"; }
      if (!dot.isConnected) { dot.style.left = cx + 90 + "px"; dot.style.top = cy + 70 + "px"; document.body.append(dot); void dot.offsetWidth; }
      dot.style.left = cx + "px"; dot.style.top = cy + "px"; await x.w(680);
    }
    el.click(); await x.w(after);
  };
  const undot = () => { if (dot) dot.remove(); };

  /* ---- main chat: a real send, then our scripted turn in place of the placeholder reply ---- */
  const ask = async (text, script, x, chip, typeMs = 14) => {
    const k = chat();
    k.SCRIPTS.dm = async () => { try { await script(); } catch (e) { if (e === STOP) throw "reset"; throw e; } };
    if (chip && !x.fast) { k.dChips.innerHTML = chip.replace("bfile", "cchip"); k.dChips.hidden = false; }
    await type(k.dInput, text, x, typeMs);
    k.dChips.hidden = true; k.dChips.innerHTML = ""; k.demo.fast = x.fast; k.send(text); k.runScript("dm"); k.dInput.blur();
    const b = [...k.dMsgs.querySelectorAll(".bubble")].pop(); b.dataset.text = text;
    if (chip) { const f = document.createElement("div"); f.className = "bfiles"; f.innerHTML = chip; b.prepend(f); }
    return b;
  };
  /* faster sentence streamer for multi-turn scroll steps */
  const sayQuick = async (k, text, x) => {
    const p = document.createElement("p"); p.className = "prose"; k.dMsgs.insertBefore(p, k.dBox); k.setStatus("writing");
    if (x.fast) { p.textContent = text; k.toEnd(true); return p; }
    for (const wd of text.split(" ")) { const w = document.createElement("span"); w.className = "w"; w.textContent = wd + " "; p.appendChild(w); k.toEnd(); await k.scriptWait(18 + Math.random() * 14); }
    return p;
  };
  /* a turn that stops half way and carries on when a later step lets it */
  const pause = k => new Promise((res, rej) => { k.demo.fast = false; k.setStatus("thinking"); gate = { res, rej }; }).then(f => { k.demo.fast = f; });
  const resume = x => { const g = gate; gate = null; if (g) g.res(x.fast); };
  const idle = async x => {
    const k = chat();
    while (k.demo.phase === "script" || k.demo.phase === "thinking") await x.real(30);
    if (x.fast) {
      Object.assign(k.demo, { phase: "idle", fast: false }); k.win.classList.remove("busy");
      k.paintLogo(k.dm); k.toEnd(true); k.dMsgs.querySelectorAll(".tdur.fresh").forEach(e => e.classList.remove("fresh"));
    } else while (k.demo.phase !== "idle") await x.real(60);
  };
  const files = k => { Object.assign(k.EDITS, EDITS); Object.assign(k.FILE_TEXT, { [F_PERM]: TEXT[F_PERM], [F_PROTO]: TEXT[F_PROTO] }); };
  const reads = async k => {
    const g = await k.runGroup(
      [["Read", F_PERM, 650, `${TEXT[F_PERM].length} lines`], ["Search", '"pending" in crates/, docs/', 560, `${TEXT.hits.length} hits`], ["Read", F_PROTO, 440, `${TEXT[F_PROTO].length} lines`]],
      { status: "reading", verb: v => v === "Read" ? "Reading" : "Searching", item: (kind, arg, meta) => ({ kind, arg, meta, lines: kind === "Read" ? TEXT[arg] : TEXT.hits, mark: kind === "Read" ? null : () => "hit" }), sum: () => ["Read 2 files", "· 1 search"] }
    );
    if (k.demo.fast) g.querySelector(".tsum .tm").textContent = "1.7s";
  };
  /* an edit row that opens its diff in a View by itself when autoView is true */
  const editRow = async (k, path, ms, autoView = false, perm = null) => {
    const e = k.editOf(path), c = k.diffCount(k.editLines(e)), name = path.split("/").pop(), el = document.createElement("div"); el.className = "tcmd tedit";
    el.innerHTML = `<button class="trow" type="button"><span class="ticon">${k.WRENCH}</span><span class="tk">Edit</span><span class="ta"></span><span class="tm"></span><span class="tst">${k.SPIN}</span></button>`;
    el.querySelector(".ta").textContent = name; k.dMsgs.insertBefore(el, k.dBox); k.toEnd();
    if (perm && !perm.fast) {   /* the edit asks first: the card appears, the presenter's dot clicks "allow once", the edit runs */
      const card = document.createElement("div"); card.className = "tperm";
      card.innerHTML = `<div class="tperm-q"><span>Claude wants to edit <code></code></span><span class="tperm-t">times out in 60s</span></div><div class="tperm-keys"><button type="button" data-k="y"><kbd>y</kbd>allow once</button><button type="button" data-k="a"><kbd>a</kbd>always allow Edit</button><button type="button" data-k="n"><kbd>n</kbd>deny</button></div>`;
      card.querySelector("code").textContent = name; el.append(card); k.toEnd(); k.setStatus("waiting for you"); badge(1);
      await perm.w(900); await tap(card.querySelector('[data-k="y"]'), perm, 160); undot();
      card.remove(); badge(0); window.dispatchEvent(new Event("clerse:asks")); k.toEnd();
    }
    k.setStatus("editing");
    const row = el.firstChild, stop = k.ticker(row.querySelector(".tm"), performance.now());
    try { await k.scriptWait(ms); } finally { stop(); }
    row.querySelector(".tst").className = "tst ok"; row.querySelector(".tst").textContent = "✓"; row.querySelector(".tm").innerHTML = k.countsHtml(c);
    el._items = [k.editItem(e, `+${c[0]} −${c[1]}`)]; k.finishTool(el, row, `Edit ${name}`);
    if (autoView) k.vwEdit(el._items[0]);
  };

  /* ---- redesigned branch cards and parallel fan ---- */
  const FW = 400, FG = 24;
  const prepBranch = (k, b, opts, x) => {
    b.el.classList.add("dm-br");
    if (opts.kind === "fan") b.el.classList.add("dm-fan");
    if (opts.codex) {
      b.el.classList.add("dm-codex");
      b.path.classList.add("dm-cx-line");
    }
    b._dmKind = opts.kind;
    const tab = b.el.querySelector(".ctab"), nameEl = tab.querySelector("b");
    nameEl.textContent = opts.name;
    const turnTag = document.createElement("span"); turnTag.className = "dm-bturn"; turnTag.textContent = `from turn ${b.turn}`;
    nameEl.after(turnTag);
    if (opts.codex) {
      const ico = document.createElement("span"); ico.className = "dm-bico"; ico.setAttribute("aria-hidden", "true"); ico.innerHTML = CODEX;
      nameEl.before(ico);
    }
    b.el.querySelector(".bw-from span").textContent = opts.quote;
    b.path.setAttribute("pathLength", "100");
    if (!x.fast) {
      b.path.classList.remove("dm-draw"); void b.path.getBoundingClientRect(); b.path.classList.add("dm-draw");
      b.path.addEventListener("animationend", () => b.path.classList.remove("dm-draw"), { once: true });
    }
    return b;
  };
  const addAsk = (b, text) => { const bb = document.createElement("div"); bb.className = "bb"; bb.textContent = text; b.msgs.append(bb); return bb; };
  const row = (k, b, icon, tk, ta, wait, iconCls = "") => {
    const el = document.createElement("div"); el.className = "tcmd";
    el.innerHTML = `<div class="trow"><span class="ticon${iconCls ? " " + iconCls : ""}">${icon}</span><span class="tk"></span><span class="ta"></span><span class="tm">${wait ? "waiting" : ""}</span><span class="tst${wait ? " off" : ""}">${wait ? "…" : k.SPIN}</span></div>`;
    el.querySelector(".tk").textContent = tk; el.querySelector(".ta").textContent = ta; b.msgs.append(el); return el;
  };
  const rowRun = async (k, el, ms, meta, x, ok = true) => {
    const tm = el.querySelector(".tm"), st = el.querySelector(".tst");
    st.className = "tst"; st.innerHTML = k.SPIN; tm.textContent = "";
    const stop = x.fast ? null : k.ticker(tm, performance.now());
    try { await x.w(ms); } finally { stop && stop(); }
    st.className = ok ? "tst ok" : "tst bad"; st.textContent = ok ? "✓" : "✗"; tm.innerHTML = meta;
  };
  const para = (b, cls = "bp") => { const p = document.createElement("p"); p.className = cls; b.msgs.append(p); return p; };
  const badge = n => { const e = $(".rl-badge"); n += +window.ClerseMenu.pending || 0; if (e) { e.dataset.n = n; e.textContent = n; } };

  /* Fan slots: outside the parent frame, to the right and slightly up from the source prompt. */
  const fanSlots = (k, from) => {
    const x0 = k.box.x + k.box.w + 74;
    const ya = msgY(k, from);
    const y = Math.max(k.box.y + 56, Math.min(ya - 96, k.box.y + k.box.h - 490));
    return [0, 1, 2].map(i => ({ x: x0 + i * (FW + FG), y }));
  };
  const fanRect = (k, s) => {
    const L = k.box.x - 28, T = Math.min(k.box.y, s[0].y - 60);
    const R = s[2].x + FW + 28, B = Math.max(k.box.y + k.box.h, s[0].y + 490);
    return { x: L, y: T, w: R - L, h: B - T };
  };

  /* Build the inline SVG Clerse app icon (stroke draw then fill bloom). */
  const buildIconSvg = revealed => {
    const { BODY_D, PANE_D } = canvas();
    const pts = [116, 186, 256, 326, 396];
    const dots = pts.flatMap(x => pts.map(y => `<circle cx="${x}" cy="${y}" r="3.2" fill="#46352E"/>`)).join("");
    return `<svg class="dm-icon-svg${revealed ? " dm-revealed" : ""}" viewBox="0 0 512 512" role="img" aria-label="Clerse app icon">
      <defs>
        <linearGradient id="dm-ico-bg" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stop-color="#312420"/>
          <stop offset="100%" stop-color="#191311"/>
        </linearGradient>
        <clipPath id="dm-ico-clip"><rect x="36" y="36" width="440" height="440" rx="104"/></clipPath>
      </defs>
      <rect class="ico-bg" x="36" y="36" width="440" height="440" rx="104" pathLength="100"/>
      <g class="ico-dots" clip-path="url(#dm-ico-clip)">${dots}</g>
      <rect class="ico-rim" x="48" y="48" width="416" height="416" rx="94" pathLength="100"/>
      <g transform="translate(256 256) scale(0.66) translate(-256 -256)">
        <path class="ico-body" d="${BODY_D}" pathLength="100"/>
        <path class="ico-eye" d="${PANE_D}" pathLength="100"/>
      </g>
    </svg>`;
  };

  /* a short label over the canvas while a scene clears ("Everything closes"); none when fast */
  const banner = (text, x) => {
    if (x.fast) return { done: () => {}, set: () => {} };
    const el = document.createElement("div"); el.className = "dm-banner"; el.innerHTML = "<i></i><span></span>";
    el.lastChild.textContent = text; window.__frame.play.append(el); void el.offsetWidth; el.classList.add("on");
    return { set: t => { el.lastChild.textContent = t; el.classList.add("ok"); }, done: () => { el.classList.remove("on"); setTimeout(() => el.remove(), 400); } };
  };
  /* the camera's current view as a world rectangle that snapFit reproduces exactly */
  const camRect = () => {
    const p = window.__frame.play, c = canvas().at(), W = p.clientWidth, H = p.clientHeight - 124;
    return { x: (W / 2 - c.x) / c.z - (W - 64) / c.z / 2, y: (50 + H / 2 - c.y) / c.z - (H - 48) / c.z / 2, w: (W - 64) / c.z, h: (H - 48) / c.z };
  };
  /* glide slowly through world rectangles (camFit is a quick 320 ms move; this one is for a gentle look around) */
  const drift = async (rects, ms, x) => {
    for (let i = 1; i < rects.length; i++) {
      const a = rects[i - 1], b = rects[i], t0 = performance.now();
      while (x.live()) {
        const t = Math.min(1, (performance.now() - t0) / ms), e = t < .5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2;
        canvas().snapFit({ x: a.x + (b.x - a.x) * e, y: a.y + (b.y - a.y) * e, w: a.w + (b.w - a.w) * e, h: a.h + (b.h - a.h) * e });
        if (t >= 1) break; await x.real(16);
      }
    }
  };

  /* ---- the nine steps ---- */
  const STEPS = [
    /* 1. Hub: open a workspace */
    async x => {
      await x.w(500); key("j"); await x.w(420); key("k"); await x.w(620); key("Enter");
      if (window.ClerseMenu) window.ClerseMenu.close();
      await x.w(700);
      if (!x.fast) {   /* a gentle look around the new workspace, then back to where it opened */
        const r0 = camRect(), m = (dx, dy, s) => ({ x: r0.x + dx * r0.w - (s - 1) * r0.w / 2, y: r0.y + dy * r0.h - (s - 1) * r0.h / 2, w: r0.w * s, h: r0.h * s });
        await drift([r0, m(.07, -.05, 1.1), m(-.06, .04, 1.14), r0], 1500, x);
        await x.w(200);
      }
    },

    /* 2. Four chat turns back to back on one click: a plain reply, tools running live, the progress list and the diff as Views
       (the settings.rs edit asks first and is allowed), then more turns scroll the chat while the Views stay put */
    async x => {
      const k = chat(); files(k);
      await ask(Q2, async () => { await k.sayLine(A2); }, x);
      await idle(x);
      k.C.setMeta && k.C.setMeta("Permission timeouts", "Make pending permission requests time out and deny instead of hanging.");
      await x.w(700);

      /* turn 2: a bigger prompt, tools run and are shown as they happen */
      await ask(Q3, async () => {
        await k.sayLine("I'll check how pending requests and the protocol handle this first.");
        await reads(k);
        await k.sayLine("The wait is one line in Permissions::wait, and PermissionSettings has no timeout field yet.");
      }, x);
      await idle(x);
      await x.w(700);

      /* turn 3: the plan is saved as a View; the file View opens beside the chat by itself once the edit is allowed */
      let planV = null, diffV = null;
      await ask(Q4, async () => {
        await k.sayLine("Here is the plan. I'll keep it in a View and start with settings.rs.");
        k.planSet(PLAN); k.planStep(0, "done"); k.planStep(1, "doing"); k.planOpen(!x.fast);
        await x.w(760);
        const pinBtn = k.pCard.querySelector(".cp-pin");
        await tap(pinBtn, x, 260); undot();
        planV = k.vws.find(v => v.tabs.some(t => t.kind === "progress"));
        if (planV) {
          planV.slide = false;
          planV.el.style.left = k.box.x + k.box.w + 36 + "px";
          planV.el.style.top = k.box.y + "px";
          planV.el.style.width = "460px";
          planV.el.style.height = "236px";
          planV.sized = true;
          k.vwLink();
          await fit([k.win, planV.el], x);
        }
        await editRow(k, F_SET, 1700, true, x);
        diffV = k.vws.find(v => v.tabs.some(t => t.kind === "diff"));
        if (diffV) {
          diffV.slide = false;
          diffV.el.style.left = k.box.x + k.box.w + 36 + "px";
          diffV.el.style.top = k.box.y + 254 + "px";
          diffV.el.style.width = "720px";
          diffV.el.style.height = "410px";
          diffV.sized = true;
          k.vwLink();
          await fit([k.win, ...(planV ? [planV.el] : []), diffV.el], x);
        }
        k.planStep(1, "done");
        await k.sayLine("The setting is in settings.rs, clamped to 5 to 600 s. Both the plan and the diff stay beside the chat in Views, so there is no need to scroll back up for them.");
      }, x);
      await idle(x); undot();
      const visV = k.vws.filter(v => !v.branch && !v.hid).map(v => v.el);
      if (visV.length) await fit([k.win, ...visV], x);
      await x.w(700);

      /* turn 4: the chat keeps growing (turns stream in and scroll) while the plan View and file View stay put */
      for (const turn of GROW_TURNS) {
        await ask(turn.q, async () => { await sayQuick(k, turn.a, x); }, x, null, 8);
        await idle(x);
        await x.w(220);
      }
    },

    /* 3. A side question while the task runs. */
    async x => {
      const k = chat(), q = BTW_Q, a = BTW_A;
      let there; const reached = new Promise(r => { there = r; });
      /* camera: the chat and its Views, plus room on the left for the side question */
      const sideFit = () => { const s = span([k.win, ...k.vws.filter(v => !v.branch && !v.hid).map(v => v.el)]); return look({ x: s.L - 330, y: s.T - 44, w: s.R - s.L + 360, h: s.B - s.T + 74 }, x); };
      await ask(Q6, async () => {
        await k.sayLine("Adding warn-level timeout logging to permissions.rs now.");
        there(); await pause(k);
        await k.scriptWait(600);
        await k.sayLine("Logging is wired in. Ready for the timer itself.");
      }, x);
      await reached;
      if (x.fast) {
        k.sideQ.classList.remove("closing"); k.sideQ.hidden = false;
        k.sideQ.style.left = k.box.x - 300 + 2 + "px";
        k.sideQ.style.top = k.box.y + k.box.h - 130 + "px";
        await sideFit();
      } else {
        k.openSide();
        await x.w(300);
        await sideFit();
      }
      await x.w(240);
      await type(k.sIn, q, x, 18);
      if (x.fast) {
        Object.assign(k.side, { q, a });
        k.sIn.hidden = true; k.sBody.hidden = false;
        k.sBody.innerHTML = "<b></b><span></span>";
        k.sBody.firstChild.textContent = q; k.sBody.lastChild.textContent = a;
        k.sActs.hidden = false;
        k.side.saved.push({ q, a, at: Date.now(), turn: k.dMsgs.querySelectorAll(".bubble").length, br: null });
        k.btwRefresh();
      } else {
        const L = canvas().LOREM, own = L.splice(0, L.length, ...a.replace(/\.$/, "").split(" "));
        try { k.askSide(); } finally { L.splice(0, L.length, ...own); }
        while (k.sActs.hidden) await x.real(80);
      }
      await x.w(300); resume(x); await idle(x);
      document.activeElement && document.activeElement.blur();
    },

    /* 4. The side question is answered: everything closes (the side question, then each View), and the demo waits */
    async x => {
      const k = chat(), b = banner("Everything closes", x);
      await x.w(700);
      k.closeSide(); await x.w(450);
      for (const v of k.vws.filter(v => !v.branch && !v.hid)) { v.hid = true; k.vwLink(); await x.w(380); }
      await fit([k.win], x);
      b.set("Reset: ready for branches"); await x.w(1100); b.done();
    },

    /* 5. One prompt, three branches start at once. */
    async x => {
      const k = chat();
      let there; const reached = new Promise(r => { there = r; });
      const from = await ask(Q7, async () => {
        await k.sayLine("Starting three branches from this prompt so you can compare them side by side.");
        k.planStep(2, "doing"); there(); await pause(k);
        await k.sayLine("Kept Timeout on the wait: the only branch where all 21 tests pass, and the smallest change.");
        await editRow(k, F_PERM, 800, false);
        k.planStep(2, "done"); k.planStep(3, "done");
      }, x, `<span class="bfile dm-chip">${k.BR_ICON}<span data-t="3 branches"></span></span>`);
      await reached; k.setStatus("running");
      const s = fanSlots(k, from);
      await look(fanRect(k, s), x);
      const bs = [];
      for (let i = 0; i < TRIES.length; i++) {
        const b = k.makeBwin(from);
        prepBranch(k, b, { name: TRIES[i].name, quote: Q7, kind: "fan" }, x);
        b.pos = s[i];
        addAsk(b, TRIES[i].ask);
        k.setBS(b, "thinking");
        k.posBranches(); syncLinks(k);
        bs.push(b);
        await x.w(200);
      }
      document.activeElement && document.activeElement.blur(); k.selWin(null);
      await Promise.all(bs.map(async (b, i) => {
        const d = TRIES[i];
        await x.w(d.t0); k.setBS(b, "writing"); await stream(para(b), d.how, x, 20);
        k.setBS(b, "editing"); await rowRun(k, row(k, b, k.WRENCH, "Edit", "permissions.rs"), d.editMs, k.countsHtml(d.c), x, true);
        k.setBS(b, "just now"); k.syncCtx(b); k.posBranches(); syncLinks(k);
      }));
      fanState = { from, bs, rows: [] };
      await fit([k.win, ...bs.map(b => b.el)], x, 24);
    },

    /* 6. All three ask for permission at the same time; one click each. */
    async x => {
      const k = chat(), { bs } = fanState;
      const rows = bs.map((b, i) => row(k, b, k.WRENCH, "$", TRIES[i].cmd, !x.fast));
      fanState.rows = rows;
      if (x.fast) {
        bs.forEach((b, i) => {
          rows[i].querySelector(".tst").className = "tst";
          rows[i].querySelector(".tst").innerHTML = k.SPIN;
          rows[i].querySelector(".tm").textContent = "running";
          k.setBS(b, "running");
        });
        k.posBranches(); syncLinks(k);
        return;
      }
      const cards = bs.map((b, i) => {
        const c = document.createElement("div"); c.className = "tperm";
        c.innerHTML = `<div class="tperm-q"><span>Claude wants to run <code></code></span><span class="tperm-t">times out in 60s</span></div><div class="tperm-keys"><button type="button" data-k="y"><kbd>y</kbd>allow once</button><button type="button" data-k="a"><kbd>a</kbd>always allow Bash</button><button type="button" data-k="n"><kbd>n</kbd>deny</button></div>`;
        c.querySelector("code").textContent = TRIES[i].cmd;
        rows[i].append(c);
        k.setBS(b, "waiting for you");
        return c;
      });
      k.posBranches(); syncLinks(k);
      await fit([k.win, ...bs.map(b => b.el)], x, 24);
      badge(3);
      const t0 = performance.now();
      const tick = setInterval(() => {
        if (!x.live() || !cards.some(c => c.isConnected)) return clearInterval(tick);
        cards.forEach(c => {
          const el = c.querySelector(".tperm-t");
          if (el) el.textContent = `times out in ${Math.max(0, 60 - Math.floor((performance.now() - t0) / 1000))}s`;
        });
      }, 500);
      await x.w(1400);
      for (let i = 0; i < 3; i++) {
        await tap(cards[i].querySelector('[data-k="y"]'), x, 0);
        cards[i].remove(); badge(2 - i);
        rows[i].querySelector(".tst").className = "tst";
        rows[i].querySelector(".tst").innerHTML = k.SPIN;
        rows[i].querySelector(".tm").textContent = "running";
        k.setBS(bs[i], "running");
        k.posBranches(); syncLinks(k);
        await x.w(240);
      }
      undot(); window.dispatchEvent(new Event("clerse:asks"));
      await x.w(300);
    },

    /* 7. The three results are shown; only one passes tests; other two fade back, winner stays. */
    async x => {
      const k = chat(), { bs, rows } = fanState;
      let keepBtn = null;
      await Promise.all(bs.map(async (b, i) => {
        const d = TRIES[i];
        await rowRun(k, rows[i], d.testMs, d.meta, x, d.pass);
        k.setBS(b, d.pass ? "writing" : "failed");
        await stream(para(b), d.sum, x, 18);
        const res = document.createElement("div");
        res.className = "dm-res " + (d.pass ? "pass" : "fail");
        res.innerHTML = `<span class="dm-mark" aria-hidden="true">${d.pass ? "✓" : "✗"}</span><span class="dm-rtxt"></span>`;
        res.querySelector(".dm-rtxt").textContent = d.badge;
        if (d.pass) {
          keepBtn = document.createElement("button");
          keepBtn.type = "button"; keepBtn.className = "dm-keep"; keepBtn.textContent = "Keep";
          keepBtn.title = "Keep the passing branch";
          res.append(keepBtn);
        }
        b.msgs.append(res);
        k.setBS(b, d.pass ? "just now" : "failed");
        k.syncCtx(b); k.posBranches(); syncLinks(k);
      }));
      await fit([k.win, ...bs.map(b => b.el)], x, 24);
      await x.w(1400);
      if (keepBtn) {
        await tap(keepBtn, x, 0);
        keepBtn.textContent = "✓ kept"; keepBtn.disabled = true;
      }
      bs.forEach((b, i) => {
        if (TRIES[i].pass) { b.el.classList.add("dm-win"); }
        else { b.el.classList.add("dm-faded"); b.path.classList.add("dm-faded"); }
      });
      undot(); await x.w(500);
      resume(x); await idle(x);
      syncLinks(k);
    },

    /* 8. The three branches are done: they clear one by one, and the demo waits */
    async x => {
      const k = chat(), b = banner("Branches clear", x);
      await x.w(700);
      if (fanState && fanState.bs) for (const br of fanState.bs) { br.hidden = true; k.posBranches(); k.syncChips(); syncLinks(k); await x.w(380); }
      await fit([k.win], x);
      b.set("Cleared: ready for Codex"); await x.w(1100); b.done();
    },

    /* 9. A Codex branch draws the app icon, shown in a View. */
    async x => {
      const k = chat();
      await x.w(280);
      await ask(Q10, async () => {
        await k.sayLine("Opening a Codex branch from here so the icon work stays separate.");
      }, x);
      await idle(x);
      const from = [...k.dMsgs.querySelectorAll(":scope > .prose")].pop();
      const codexW = Math.round(k.box.w * 0.87);
      const codexX = k.box.x + k.box.w + 74;
      const ya = msgY(k, from);
      const codexY = Math.max(k.box.y + 24, Math.min(ya - 96, k.box.y + k.box.h - 460));
      const imgW = 400, imgH = 430, imgX = codexX + codexW + 44, imgY = codexY;

      await look({ x: k.box.x - 24, y: Math.min(k.box.y, codexY) - 24, w: imgX + imgW - k.box.x + 56, h: Math.max(k.box.y + k.box.h, codexY + imgH) - Math.min(k.box.y, codexY) + 56 }, x);

      const cb = k.makeBwin(from);
      cb.el.style.width = codexW + "px"; cb.el.style.minHeight = "440px";   /* starts tall, so it does not sit as a thin strip next to the icon */
      prepBranch(k, cb, { name: "App icon", quote: from ? from.textContent.trim() : Q10, codex: true, kind: "solo" }, x);
      cb.pos = { x: codexX, y: codexY };
      addAsk(cb, CODEX_ASK);
      k.setBS(cb, "thinking");
      k.posBranches(); syncLinks(k);
      document.activeElement && document.activeElement.blur();
      k.selWin(cb);
      await x.w(520);

      k.setBS(cb, "running");
      const cxRow = row(k, cb, CODEX, "Codex", "draw assets/icon.svg", false, "dm-cx");
      const drawn = rowRun(k, cxRow, 2600, "icon.svg · 2.6s", x, true);
      await x.w(500);

      const v = k.vwMake({ x: imgX, y: imgY });
      v.branch = cb; v._dmLine = true; v.sized = true;
      v.el.classList.add("dm-cx-view");
      v.line.classList.add("dm-cx-line");
      v.el.style.width = imgW + "px";
      v.el.style.height = imgH + "px";
      v.tabs.push({ kind: "image", name: "icon.svg", title: "image icon.svg", src: BLANK_IMG });
      k.vwShow(0, 0);

      let revealed = x.fast, ready = x.fast;
      const mountIcon = () => {
        const box = v.el.querySelector(".tv-img");
        if (box && !ready) {   /* generating: a waiting state until the image is ready */
          if (!box.querySelector(".dm-gen")) box.innerHTML = '<div class="dm-gen"><i></i><span>Generating icon.svg</span></div>';
        } else if (box && !box.querySelector(".dm-icon-svg")) {
          box.innerHTML = buildIconSvg(revealed);
          if (!revealed) setTimeout(() => { revealed = true; }, 1100);
        }
        const cap = v.el.querySelector(".tv-bar span");
        if (cap && cap.textContent !== CAPTION) cap.textContent = CAPTION;
        const rep = v.el.querySelector(".tv-bar button");
        if (rep) rep.hidden = true;
      };
      mountIcon();
      new MutationObserver(mountIcon).observe(v.el, { childList: true, subtree: true, characterData: true });
      v.line.setAttribute("pathLength", "100");
      if (!x.fast) {
        v.line.classList.remove("dm-draw"); void v.line.getBoundingClientRect(); v.line.classList.add("dm-draw");
        v.line.addEventListener("animationend", () => v.line.classList.remove("dm-draw"), { once: true });
      }
      syncLinks(k);

      await drawn; await x.w(900);   /* a beat of waiting after the run, then the reveal */
      ready = true; mountIcon();
      await x.w(1300);
      k.setBS(cb, "writing");
      await stream(para(cb), CODEX_ANS, x, 20);
      k.setBS(cb, "just now"); k.syncCtx(cb); k.posBranches(); syncLinks(k);
      await fit([k.win, cb.el, v.el], x, 28);
    }
  ];

  /* ---- running it ---- */
  const world0 = () => {   /* start of step 1: empty workspace behind the Hub, Home, cursor on clerse */
    const M = window.ClerseMenu;
    if (gate) { gate.rej("reset"); gate = null; }
    if (linkObs) { linkObs.disconnect(); linkObs = null; }
    fanState = null; lastCam = null; undot(); document.querySelectorAll(".dm-banner").forEach(e => e.remove());
    M.close(); $("#rl-canvas").click(); window.__demo.reset();
    document.activeElement && document.activeElement.blur();
    M.setData("filled"); M.open("home");
  };
  const enable = async () => {   /* demo mode: the app alone (no preview controls), Playground tab, blank workspace, launch splash skipped */
    if (on) return; on = true;
    const ls = window.localStorage, keep = ["clerse-tab", "clerse-ws"].map(n => [n, ls.getItem(n)]);
    document.documentElement.classList.add("dm-on");
    if (document.body.dataset.tab !== "play") { $('.tabs button[data-tab="play"]').click(); await sleep(60); }
    const nb = $('#wsnav button[data-ws="blank"]'); if (nb && nb.getAttribute("aria-selected") !== "true") nb.click();
    const sp = $("#wsplash"); for (let i = 0; i < 100 && sp && !sp.hidden; i++) { window.dispatchEvent(new PointerEvent("pointerdown")); await sleep(100); }
    hubData = window.ClerseMenu.data; window.__setFs(true); await sleep(60);
    keep.forEach(([n, v]) => v == null ? ls.removeItem(n) : ls.setItem(n, v));
  };
  const go = async n => {
    n = Math.min(STEPS.length + 1, Math.max(1, Math.round(+n) || 1)); if (!on) await enable();
    tok++; busy = true; pos = n - 1; emit(); const x = mkX(true);
    document.documentElement.classList.add("dm-fast");
    try { world0(); for (let i = 0; i < n - 1 && x.live(); i++) await STEPS[i](x); await x.real(360); if (lastCam && x.live()) canvas().snapFit(lastCam); await x.real(160); }
    catch (e) { if (e !== STOP) throw e; return; }
    finally { if (x.live()) document.documentElement.classList.remove("dm-fast"); }
    busy = false; emit();
  };
  const next = async () => {
    if (!on || busy || pos >= STEPS.length) return; busy = true; emit(); const x = mkX(false);
    try { await STEPS[pos](x); } catch (e) { if (e !== STOP) { busy = false; throw e; } return; }
    pos++; busy = false; undot(); emit();
  };
  const prev = () => on ? go(busy ? pos + 1 : Math.max(1, pos)) : undefined;
  const off = () => {
    if (!on) return; on = false; tok++; busy = false;
    if (gate) { gate.rej("reset"); gate = null; }
    if (linkObs) { linkObs.disconnect(); linkObs = null; }
    fanState = null; lastCam = null; undot();
    document.documentElement.classList.remove("dm-on", "dm-fast");
    window.__setFs(false); if (hubData) window.ClerseMenu.setData(hubData);
  };
  window.DEMO = { steps: TITLES.map((title, i) => ({ id: i + 1, title })), go, next, prev, reset: () => go(1), off, get current() { return pos + 1; }, get busy() { return busy; }, get on() { return on; } };
  /* window capture, registered before the Hub's own key handler (this file loads first): the presenter's keys never reach the app */
  window.addEventListener("keydown", e => {
    if (!on || !e.isTrusted || e.ctrlKey || e.metaKey || e.altKey || !["ArrowRight", "ArrowLeft", " "].includes(e.key)) return;
    e.preventDefault(); e.stopImmediatePropagation(); if (e.repeat) return; if (e.key === "ArrowLeft") prev(); else next();
  }, true);
  if (/[?&]demo=1\b/.test(location.search)) window.addEventListener("load", () => setTimeout(() => go(1), 0));
})();
