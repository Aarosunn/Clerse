/* Mockups of planned features for the feature map. A planned feature has no real page, so each scene adds its new window INTO the
   real page (versions/ux/index.html, unedited), beside a real chat, and leaves it there for the visitor to use.
   All added elements have a class that starts with mk-. clean(win) takes everything out again: call it before another scene plays.
   Page hooks used: __demo.dk (canvas helpers) and C.dk (one chat's helpers), as in map-demos.js. */
(() => {
  const STOP = Symbol("scene stopped");
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const SECT = "ux-clerse-sect", KEYS = ["ux-clerse-view", "ux-clerse-ws", SECT];
  let run = 0;          /* bumped by every play and clean: an older scene sees it at its next wait and ends */
  let dot = null;       /* the demo pointer */
  let kept = null;      /* saved localStorage values, while a scene runs */
  let undo = [];        /* what clean() has to take back, besides the mk- elements */

  /* ---------- a scene's tools (the few of map-demos.js needed here) ---------- */
  const undot = () => { if (dot) dot.remove(); dot = null; };
  const keep = win => { try { const ls = win.localStorage; kept = { ls, vals: KEYS.map(k => [k, ls.getItem(k)]) }; } catch (e) { kept = null; } };   /* a sandboxed frame has no storage */
  const putBack = () => { if (kept) kept.vals.forEach(([k, v]) => (v === null ? kept.ls.removeItem(k) : kept.ls.setItem(k, v))); kept = null; };
  const HELPERS = "({ lkScene, dMsgs, dInput, runCmd, vws, vwMake, vwShow, vwDrop, attached, drawChips, highlight, closePops, fitTab, afterPlace, bLinks, cam, SCRIPTS, runScript, sayLine, EDITS, runOneEdit, editItem, openFloat, vwCloseRaw, dBox, diffCount, countsHtml })";

  const tools = (win, live) => {
    const doc = win.document, mine = run, D = win.__demo, x = { win, doc, D };
    x.wait = async ms => { await sleep(ms); if (mine !== run || !live()) throw STOP; };
    x.until = async (test, ms = 12000) => { for (const end = Date.now() + ms; !test(); await x.wait(60)) if (Date.now() > end) throw new Error("map mockup: the page did not get there: " + test); };
    x.point = async el => {
      const r = el.getBoundingClientRect(), at = { x: r.left + Math.min(r.width / 2, 120), y: r.top + r.height / 2 };
      if (!dot || !dot.isConnected) {
        dot = doc.createElement("div"); dot.className = "lkdot mk-dot";
        dot.style.left = at.x + 90 + "px"; dot.style.top = at.y + 70 + "px";
        doc.body.append(dot); void dot.offsetWidth;
      }
      dot.style.left = at.x + "px"; dot.style.top = at.y + "px";
      await x.wait(600);
    };
    x.click = async (el, after = 500) => { await x.point(el); el.click(); await x.wait(after); };
    x.type = async (ta, text, ms = 30) => {
      ta.focus({ preventScroll: true });
      for (const ch of text) { ta.value += ch; ta.dispatchEvent(new win.Event("input", { bubbles: true })); await x.wait(ms); }
    };
    /* one chat of two turns, tiled in its section; size: another size for the chat window */
    x.chat = async size => {
      const C = win.__chats.cur, K = C.dk(HELPERS);
      await K.lkScene(false, 2); await x.wait(0);
      K.C = C; C.tidy(true);
      if (size) { Object.assign(C.sect, { w: size.w, h: size.h, fx: 1 }); C.tidy(true); K.dMsgs.scrollTop = K.dMsgs.scrollHeight; }
      fit(D, C.bbox()); await x.wait(500);
      return K;
    };
    return x;
  };
  /* the camera glides until this part of the canvas is on screen; 40 more above, for the section's tab */
  const fit = (D, b) => D.dk("camFit")({ x: b.L - 16, y: b.T - 40, w: b.R - b.L + 32, h: b.B - b.T + 56 });

  /* ---------- shared parts of the mockups ---------- */
  const make = (doc, tag, cls, html = "") => { const el = doc.createElement(tag); el.className = cls; el.innerHTML = html; if (tag === "button") el.type = "button"; return el; };
  const TAB = '<svg class="ctab-bg" viewBox="0 0 300 42" preserveAspectRatio="none" aria-hidden="true"><path/></svg>';   /* the page's fitTab draws the path */
  /* a window as in a section: a tab (a button) over a body */
  const mockWin = (doc, K, name) => {
    const el = make(doc, "section", "mk-win", `<button type="button" class="ctab mk-tab">${TAB}<b></b></button><div class="mk-body"></div>`), tab = el.firstChild;
    tab.lastChild.textContent = name; K.fitTab(tab);
    return { el, tab, body: el.lastChild };
  };
  const PILL = '<em class="mk-pill"></em>';   /* its look comes from data-st: next, live, ask, done, off; a server: boot, up, bad */
  const pill = (el, st, text) => { el.dataset.st = st; el.textContent = text; };
  /* an entry of the composer's + menu: how a visitor opens the mockup */
  const plusItem = (K, name, small, open) => {
    const doc = K.C.el.ownerDocument, b = make(doc, "button", "mk-item", `${name} <small>${small}</small>`);
    b.addEventListener("click", () => { K.closePops(); open(); });
    K.C.el.querySelector("#pop-plus").append(b);
    return b;
  };
  /* a real View card in the chat's section, with `node` as its content */
  const tile = (K, name, title, node) => {
    const v = K.vwMake();
    v.linked = v.fromChat = false; v.to = null; v.line.classList.remove("on");   /* it is not sent to the chat by itself */
    v.tabs.push({ kind: "out", name, title, lines: [] }); K.vwShow(0, 0);
    v.el.classList.add("mk-view"); v.el.querySelector(".tp-body").replaceChildren(node);
    return v;
  };
  /* "Send to chat": some output goes into the composer as a chip, one at a time */
  const unchip = K => { const i = K.attached.findIndex(f => f.mk); if (i >= 0) { K.attached.splice(i, 1); K.drawChips(); } };
  const chip = (K, name) => { unchip(K); K.attached.push({ name, url: null, mk: true }); K.drawChips(); K.dInput.focus({ preventScroll: true }); };
  const sender = (doc, K, name) => {
    const b = make(doc, "button", "mk-btn mk-send", "Send to chat");
    b.addEventListener("click", () => {
      chip(K, name());
      b.textContent = "Sent"; setTimeout(() => { b.textContent = "Send to chat"; }, 1400);
    });
    return b;
  };
  /* the page answers a message with filler words: when such a chip goes out with one, `reply(its name)` plays in their place */
  const answers = (win, K, chips, reply) => {
    const seen = new win.MutationObserver(list => list.forEach(m => m.addedNodes.forEach(b => {
      const f = b.classList?.contains("bubble") && b.querySelector(chips); if (!f) return;
      K.SCRIPTS.mock = () => reply(f.title); K.runScript("mock");
    })));
    seen.observe(K.dMsgs, { childList: true });
    undo.push(() => { seen.disconnect(); delete K.SCRIPTS.mock; unchip(K); });
  };
  const inField = t => !!t && /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName);

  /* ---------- 1. a terminal: a real View card with a small fake shell in it ---------- */
  const NAMES = ["default_is_one_minute", "clamps_low_values", "clamps_high_values", "expired_request_is_denied", "late_answer_is_ignored"];
  const shell = {
    ls: () => ["Cargo.toml  README.md  src  tests"],
    "git status": s => ["On branch main", ...(s.fixed ? ["Changes not staged for commit:", "  modified:   src/timeouts.rs"] : ["nothing to commit, working tree clean"])],
    help: () => ["ls   git status   cargo test   clear   help"],
    "cargo test": s => ["   Compiling clerse v0.1.0", "    Finished test profile in 1.42s", "running 5 tests",
      ...NAMES.map((n, i) => `test timeouts::${n} ... ${i === 2 && !s.fixed ? "FAILED" : "ok"}`), "",
      ...(s.fixed ? ["test result: ok. 5 passed; 0 failed"] : ["---- timeouts::clamps_high_values ----", "panicked at src/timeouts.rs:48:9:", "assertion `left == right` failed", "  left: 86400", " right: 3600", "", "test result: FAILED. 4 passed; 1 failed"])],
  };
  const terminal = (win, K) => {
    const doc = win.document, S = { fixed: false, v: null, busy: false }, past = [];
    let at = 0, tok = 0;
    const open = () => {
      if (S.v && K.vws.includes(S.v)) { if (S.v.min) S.v.el.querySelector(".tv-min").click(); S.input.focus({ preventScroll: true }); return; }
      const term = make(doc, "section", "mk-term", `<section class="mk-hist"></section><label class="mk-line"><b>clerse <em>main</em> $</b><input spellcheck="false" autocomplete="off" aria-label="Terminal"></label>`);
      S.v = tile(K, "terminal", "Terminal", term);
      S.term = term; S.hist = term.firstChild; S.input = term.querySelector("input"); S.busy = false; tok++;
      term.parentNode.addEventListener("click", ev => { if (!ev.target.closest("button") && !String(win.getSelection())) S.input.focus({ preventScroll: true }); });
      S.input.addEventListener("keydown", keys);
      S.input.focus({ preventScroll: true });
    };
    const end = () => { const b = S.term.parentNode; b.scrollTop = b.scrollHeight; };
    const keys = ev => {
      ev.stopPropagation();   /* the canvas has keys of its own */
      const inp = S.input, step = n => { ev.preventDefault(); at = Math.max(0, Math.min(past.length, at + n)); inp.value = past[at] || ""; inp.setSelectionRange(inp.value.length, inp.value.length); };
      if (ev.key === "Enter") { ev.preventDefault(); if (!S.busy) { const t = inp.value; inp.value = ""; exec(t); } }
      else if (ev.key === "ArrowUp") step(-1);
      else if (ev.key === "ArrowDown") step(1);
      else if (ev.key === "Escape") inp.blur();
      else if (ev.ctrlKey && ev.key === "c" && inp.selectionStart === inp.selectionEnd) { ev.preventDefault(); if (S.busy) tok++; else inp.value = ""; }
      else if (ev.ctrlKey && ev.key === "l") { ev.preventDefault(); if (!S.busy) S.hist.replaceChildren(); }
    };
    const exec = async text => {
      const cmd = text.trim().replace(/\s+/g, " "), mine = ++tok;
      if (cmd && past.at(-1) !== cmd) past.push(cmd);
      at = past.length;
      if (cmd === "clear") { S.hist.replaceChildren(); return; }
      const block = make(doc, "section", "mk-cmd", '<section class="mk-line"><b>clerse <em>main</em> $</b><code></code></section><pre class="mk-out"></pre>'), out = block.lastChild;
      block.querySelector("code").textContent = cmd; S.hist.append(block); end();
      if (!cmd) return;
      const known = Object.hasOwn(shell, cmd), slow = cmd === "cargo test", lines = known ? shell[cmd](S) : [`${cmd}: not in this mockup. Try help.`];
      S.busy = true; S.term.classList.add("mk-busy");
      for (const [i, line] of lines.entries()) {
        if (slow) await sleep(i < 2 ? 420 : 90);
        if (mine !== tok) { if (block.isConnected) out.append("^C"); break; }
        out.insertAdjacentHTML("beforeend", (i ? "\n" : "") + K.highlight(line, known ? "out" : "")); end();
      }
      S.busy = false; S.term.classList.remove("mk-busy");
      if (!known || cmd === "help" || mine !== tok) { end(); return; }
      const bad = slow && !S.fixed, name = bad ? "cargo test: 1 failed" : cmd + ": output";
      block.classList.toggle("mk-bad", bad); block.firstChild.append(sender(doc, K, () => name)); end();
    };
    answers(win, K, '.bfile[title^="cargo test: "], .bfile[title$=": output"]', async name => {
      const bad = name === "cargo test: 1 failed";
      await K.sayLine(bad ? "The upper limit in src/timeouts.rs is a whole day, but the test expects one hour. I'll change that one number." : "I see the output, and nothing in it failed.");
      if (bad) { S.fixed = true; await K.sayLine("Fixed. Run cargo test again to see it pass."); }
    });
    undo.push(() => { tok++; if (S.v) K.vwDrop(S.v); });
    S.item = plusItem(K, "Terminal", "in this section", open);
    return S;
  };

  /* ---------- 2. a workflow: a run of a recipe, as a section of its own under the chat ---------- */
  /* step: what it does, the check after it, its cost, how long it plays (ms), what it did; ask: it stops before this command and waits for your OK */
  const RECIPES = [
    { name: "Build a feature", budget: 1, steps: [
      { name: "Plan", does: "Reads the code, writes a plan", check: "The plan names every file", cost: 0.06, ms: 900, log: [["Read", "src/settings.rs", "84 lines"], ["Read", "src/bridge.rs", "212 lines"], ["Plan", "Add the setting, deny when it fires, test both", "3 files"]] },
      { name: "Build", does: "Edits the files in the plan", check: "It compiles", cost: 0.31, ms: 1100, log: [["Edit", "src/settings.rs", "+24 −3"], ["Edit", "src/bridge.rs", "+31 −9"], ["Edit", "tests/timeout.rs", "+40 −0"], ["$", "cargo check", "ok"]] },
      { name: "Check", does: "Runs the tests, fixes what fails", check: "All tests pass", cost: 0.05, ms: 900, log: [["$", "cargo test", "41 passed, 1 failed"], ["Edit", "src/bridge.rs", "+2 −1"], ["$", "cargo test", "42 passed"]] },
      { name: "Review", does: "Reads the whole diff, then commits", check: "Nothing left to commit", cost: 0.07, ms: 600, log: [["Read", "the whole diff", "3 files"], ["Note", "No open remarks", ""]], ask: ["$", "git commit", "3 files"] } ] },
    { name: "Fix a bug", budget: 0.5, steps: [
      { name: "Reproduce", does: "Writes a test that shows the bug", check: "The new test fails", cost: 0.08, ms: 1200, log: [["Read", "src/store.rs", "140 lines"], ["Edit", "tests/store.rs", "+18 −0"], ["$", "cargo test", "1 failed"]] },
      { name: "Fix", does: "Makes the smallest change", check: "The new test passes", cost: 0.12, ms: 1000, log: [["Note", "The last page is skipped when it is full", ""]], ask: ["Edit", "src/store.rs", "+3 −2"] },
      { name: "Check", does: "Runs all the tests", check: "All tests pass", cost: 0.03, ms: 1000, log: [["$", "cargo test", "43 passed"]] },
      { name: "Review", does: "Reads the diff once more", check: "No open remarks", cost: 0.05, ms: 900, log: [["Read", "the whole diff", "2 files"], ["Note", "No open remarks", ""]] } ] },
    { name: "Update packages", budget: 0.4, steps: [
      { name: "List", does: "Finds what is out of date", check: "Every package has a version", cost: 0.02, ms: 900, log: [["$", "cargo update --dry-run", "6 packages"]] },
      { name: "Update", does: "Updates them all", check: "It compiles", cost: 0.04, ms: 900, log: [["Read", "6 change logs", "no breaking changes"]], ask: ["$", "cargo update", "6 packages"] },
      { name: "Check", does: "Runs the tests", check: "All tests pass", cost: 0.03, ms: 1100, log: [["$", "cargo test", "42 passed"]] },
      { name: "Report", does: "Writes down what changed", check: "All 6 packages are listed", cost: 0.03, ms: 900, log: [["Edit", "CHANGELOG.md", "+7 −0"]] } ] },
  ];
  const money = n => "$" + n.toFixed(2);
  const WORD = { next: "next", live: "running", check: "checking", ask: "waiting for you", done: "done", off: "stopped", skip: "not run" };
  const LOOK = { check: "live", skip: "next" };   /* the rest look like their name */

  const workflow = (win, K) => {
    const doc = win.document, D = win.__demo, C = K.C, F = {};
    let root = null, line = null, R = RECIPES[0], steps = [], sel = 0, follow = true, state = "ready", tok = 0, answer = null;
    const $ = s => root.querySelector(s);
    const pos = { x: 0, y: 0 };

    const open = () => {
      if (!root) build();
      const S = C.sect; pos.x = S.x; pos.y = S.y + S.h + 78; root.style.width = S.w + "px"; place(); load(R);
      fit(D, F.bounds()); menu(true);
    };
    F.bounds = () => { const S = C.sect; return { L: Math.min(S.x, pos.x), T: Math.min(S.y, pos.y), R: Math.max(S.x + S.w, pos.x + root.offsetWidth), B: Math.max(S.y + S.h, pos.y + root.offsetHeight) }; };
    const place = () => { if (!root) return; root.style.left = pos.x + "px"; root.style.top = pos.y + "px"; link(); };
    /* the line from the chat's section down to this one */
    const link = () => { const S = C.sect; if (!line || !S) return; const xa = S.x + 60, xb = pos.x + 60, ya = S.y + S.h, yb = pos.y - 32; line.setAttribute("d", `M${xa} ${ya}V${(ya + yb) / 2}H${xb}V${yb}`); };
    /* the section's outline and its tab as one line: the shape of the page's drawSect */
    const outline = () => {
      const W = root.offsetWidth, H = root.offsetHeight, T = $(".mk-title").offsetWidth + 76, r = 22;
      $(".mk-edge").setAttribute("viewBox", `0 0 ${W} ${H}`);
      $(".mk-edge path").setAttribute("d", `M0 ${H - r}L0 -26Q0 -32 6 -32H${T - 60}C${T - 46} -32 ${T - 41} -25 ${T - 36} -16S${T - 24} 0 ${T - 8} 0H${W - r}Q${W} 0 ${W} ${r}V${H - r}Q${W} ${H} ${W - r} ${H}H${r}Q0 ${H} 0 ${H - r}Z`);
    };
    const menu = on => {
      const m = $(".mk-menu"); if (m.hidden === !on) return;
      m.hidden = !on; $(".mk-title").setAttribute("aria-expanded", String(on));
      if (on) m.children[RECIPES.indexOf(R)].focus({ preventScroll: true });
    };

    const build = () => {
      root = make(doc, "div", "mk-run", `<svg class="mk-edge" aria-hidden="true"><path/></svg>
        <button type="button" class="mk-title" aria-expanded="false" title="Pick a recipe"><i></i><b></b><svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 4.5l3 3 3-3"/></svg></button>
        <div class="cpop mk-menu" hidden></div>
        <div class="mk-bar"><span class="mk-budget" title="The run stops when the budget is spent">Budget <span class="cmeter"></span><b></b></span><button type="button" class="mk-btn mk-go"></button></div>
        <div class="mk-steps"></div><i class="mk-drop"></i>`);
      const log = mockWin(doc, K, ""); log.el.classList.add("mk-log", "mk-on"); log.tab.tabIndex = -1; root.append(log.el); F.log = log;
      RECIPES.forEach(r => { const b = make(doc, "button", "", "<span></span><small></small>"); b.firstChild.textContent = r.name; b.lastChild.textContent = `${r.steps.length} steps, up to ${money(r.budget)}`; b.addEventListener("click", () => { menu(false); load(r); $(".mk-go").focus({ preventScroll: true }); }); $(".mk-menu").append(b); });
      $(".mk-menu").addEventListener("keydown", ev => {
        const bs = [...$(".mk-menu").children], d = { ArrowDown: 1, ArrowUp: -1 }[ev.key]; if (!d) return;
        ev.preventDefault(); ev.stopPropagation(); bs[(bs.indexOf(doc.activeElement) + d + bs.length) % bs.length].focus();
      });
      $(".mk-go").addEventListener("click", () => (state === "live" || state === "ask" ? stop() : start()));
      K.cam.append(root);
      line = doc.createElementNS("http://www.w3.org/2000/svg", "path"); line.setAttribute("class", "mk-link"); K.bLinks.append(line);
      drag($(".mk-title"));
    };
    /* the tab moves the section; a press that does not move opens the recipes */
    const drag = h => {
      let moved = false;
      h.addEventListener("click", () => { if (!moved) menu($(".mk-menu").hidden); moved = false; });
      h.addEventListener("pointerdown", ev => {
        if (ev.button !== 0) return; moved = false; const p = { ...pos }, z = D.dk("zoom"); h.setPointerCapture(ev.pointerId);
        const mv = e => { const dx = e.clientX - ev.clientX, dy = e.clientY - ev.clientY; if (!moved && Math.hypot(dx, dy) < 5) return; moved = true; menu(false); pos.x = p.x + dx / z; pos.y = p.y + dy / z; place(); };
        const up = () => { h.removeEventListener("pointermove", mv); h.removeEventListener("pointerup", up); h.removeEventListener("pointercancel", up); };
        h.addEventListener("pointermove", mv); h.addEventListener("pointerup", up); h.addEventListener("pointercancel", up);
      });
    };

    /* a recipe, not started */
    const load = r => {
      R = r; tok++; answer = null; state = "ready"; sel = 0; follow = true;
      $(".mk-title b").textContent = r.name;
      $(".mk-steps").replaceChildren(...r.steps.flatMap((s, i) => {
        const w = mockWin(doc, K, s.name); w.el.classList.add("mk-step");
        w.body.innerHTML = `<div class="mk-top">${PILL}<span class="mk-cost"></span></div><p></p><div class="mk-check"><i></i><span></span></div>
          <div class="mk-ask"><button type="button" class="mk-key" data-k="y"><kbd>y</kbd>Allow</button><button type="button" class="mk-key" data-k="n"><kbd>n</kbd>Stop</button></div>`;
        w.body.querySelector(".mk-check span").textContent = s.check;
        w.el.addEventListener("click", ev => { const k = ev.target.closest(".mk-key"); if (k) { reply(k.dataset.k === "y"); return; } sel = i; follow = false; paint(); });
        w.tab.addEventListener("keydown", ev => { const d = { ArrowRight: 1, ArrowLeft: -1 }[ev.key], to = d && steps[i + d]; if (!to) return; ev.preventDefault(); ev.stopPropagation(); to.w.tab.focus({ preventScroll: true }); to.w.tab.click(); });
        steps[i] = { s, w, st: "next", cost: 0, log: [] };
        return i ? [make(doc, "i", "mk-wire"), w.el] : [w.el];
      }));
      steps.length = r.steps.length;
      paint(); outline();
    };
    const paint = () => {
      const spent = steps.reduce((n, t) => n + t.cost, 0);
      root.dataset.st = state;
      steps.forEach((t, i) => {
        const el = t.w.el, ask = t.st === "ask";
        el.dataset.st = t.st; el.classList.toggle("mk-on", i === sel); t.w.tab.setAttribute("aria-pressed", String(i === sel));
        pill(el.querySelector(".mk-pill"), LOOK[t.st] || t.st, WORD[t.st]);
        el.querySelector(".mk-cost").textContent = t.cost ? money(t.cost) : "";
        const p = el.querySelector("p"); p.textContent = ask ? (t.s.ask[0] === "$" ? "Wants to run " : "Wants to edit ") : t.s.does;
        if (ask) { const c = doc.createElement("code"); c.textContent = t.s.ask[1]; p.append(c); }
        if (i) el.previousElementSibling.classList.toggle("mk-past", !["next", "skip"].includes(t.st));
      });
      const t = steps[sel], log = F.log;
      log.tab.querySelector("b").textContent = `${t.s.name}: what it did`;
      const rows = t.log.map(([verb, what, meta], i) => { const r = make(doc, "div", "mk-row", "<b></b><span></span><em></em>"); [verb, what, meta].forEach((v, j) => { r.children[j].textContent = v; }); if (i === t.log.length - 1 && t.fresh) r.classList.add("mk-new"); return r; });
      t.fresh = false;
      log.body.replaceChildren(...(rows.length ? rows : [make(doc, "p", "mk-none", t.st === "live" ? "Starting" : "Nothing yet")]));
      $(".mk-drop").style.left = t.w.el.offsetLeft + t.w.el.offsetWidth / 2 + "px";
      $(".mk-budget b").textContent = `${money(spent)} of ${money(R.budget)}`;
      $(".cmeter").style.setProperty("--pct", spent / R.budget);
      $(".mk-go").textContent = { ready: "Run", live: "Stop", ask: "Stop", done: "Run again", off: "Run again" }[state];
    };

    const start = async () => {
      load(R); state = "live"; const mine = tok, on = () => mine === tok && root;
      const add = (t, row) => { t.log.push(row); t.fresh = true; paint(); };
      for (const [i, t] of steps.entries()) {
        if (follow) sel = i;
        t.st = "live"; paint();
        const n = 10, rows = t.s.log;
        for (let k = 1; k <= n; k++) {   /* its cost runs up while its lines come in */
          await sleep(t.s.ms / n); if (!on()) return;
          t.cost = t.s.cost * k / n * (t.s.ask ? 0.7 : 1);
          if (Math.floor(k * rows.length / n) > t.log.length) add(t, rows[t.log.length]); else paint();
        }
        if (t.s.ask) {
          t.st = state = "ask"; paint();
          const ok = await new Promise(r => { answer = r; }); if (!on() || !ok) return;
          t.st = state = "live"; paint(); await sleep(450); if (!on()) return;
          t.cost = t.s.cost; add(t, t.s.ask);
        }
        t.st = "check"; paint(); await sleep(320); if (!on()) return;
        t.st = "done"; paint(); await sleep(120); if (!on()) return;
      }
      state = "done"; paint();
    };
    const stop = () => { tok++; answer = null; state = "off"; steps.forEach(t => { t.st = t.st === "done" ? "done" : t.st === "next" ? "skip" : "off"; }); paint(); };
    const reply = ok => { if (!answer) return; const a = answer; answer = null; if (ok) a(true); else stop(); };

    const keys = ev => {
      if (!root || ev.ctrlKey || ev.metaKey || ev.altKey || inField(ev.target) || doc.querySelector(".cm-root")) return;
      if (ev.key === "Escape" && !$(".mk-menu").hidden) { ev.preventDefault(); ev.stopPropagation(); menu(false); $(".mk-title").focus({ preventScroll: true }); return; }
      if (answer && (ev.key === "y" || ev.key === "n")) { ev.preventDefault(); ev.stopPropagation(); reply(ev.key === "y"); }
    };
    const away = ev => { if (root && !ev.target.closest?.(".mk-menu, .mk-title")) menu(false); };
    doc.addEventListener("keydown", keys, true); doc.addEventListener("pointerdown", away, true);
    K.afterPlace.push(link);   /* the line follows the chat */
    undo.push(() => { tok++; doc.removeEventListener("keydown", keys, true); doc.removeEventListener("pointerdown", away, true); const i = K.afterPlace.indexOf(link); if (i >= 0) K.afterPlace.splice(i, 1); root = line = null; });
    F.item = plusItem(K, "Recipe", "saved steps", open);
    F.pick = i => $(".mk-menu").children[i]; F.go = () => $(".mk-go"); F.state = () => state; F.allow = () => $('.mk-step[data-st="ask"] [data-k="y"]');
    return F;
  };

  /* ---------- 3. Neovim: a file of the chat in a View card, with a very small vim in it ---------- */
  const FILE = "src/timeouts.rs", LIMIT = "const MAX: u64 = ";
  const CODE = ["//! How long a permission request may wait.", "", "use std::time::Duration;", "", "const MIN: u64 = 5;", LIMIT + "86400;", "",
    "/// Keeps the setting between MIN and MAX.", "pub fn clamped(secs: u64) -> Duration {", "    Duration::from_secs(secs.clamp(MIN, MAX))", "}", "",
    "#[cfg(test)]", "mod tests {", "    use super::*;", "", "    #[test]", "    fn clamps_high_values() {", "        assert_eq!(clamped(90_000), clamped(MAX));", "    }", "}"];
  const CLAUDES = { kind: "edit", hunks: [{ o: 3, n: 3, lines: [" " + CODE[2], " ", "-const LIMIT: Duration = Duration::from_secs(60);", ...CODE.slice(4, 11).map(l => "+" + l), " "] }] };

  /* what changed from a to b, as the page's diff hunks, with two lines around each change */
  const hunks = (a, b) => {
    const n = a.length, m = b.length, L = Array.from({ length: n + 1 }, () => new Array(m + 1).fill(0)), ops = [];
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) L[i][j] = a[i] === b[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
    for (let i = 0, j = 0; i < n || j < m;) {
      const at = { o: i + 1, n: j + 1 };
      if (i < n && j < m && a[i] === b[j]) { ops.push({ ...at, t: " " + a[i++] }); j++; }
      else if (i < n && (j === m || L[i + 1][j] >= L[i][j + 1])) ops.push({ ...at, t: "-" + a[i++] });
      else ops.push({ ...at, t: "+" + b[j++] });
    }
    const near = ops.map((_, k) => ops.slice(Math.max(0, k - 2), k + 3).some(o => o.t[0] !== " ")), out = [];
    ops.forEach((o, k) => { if (!near[k]) return; if (!near[k - 1]) out.push({ o: o.o, n: o.n, lines: [] }); out.at(-1).lines.push(o.t); });
    return out;
  };

  const neovim = (win, K) => {
    const doc = win.document, S = { v: null }, same = (a, b) => a.join("\n") === b.join("\n");
    let disk = CODE.slice(), base = disk, row = null;      /* the saved file; the file before your edits; their row in the chat */
    let lines, r, c, mode, cmd, msg, pend, past, before;   /* the open buffer; past: undo steps, before: the text when insert mode began */
    K.EDITS[FILE] = CLAUDES;

    /* the button on the chat's edit row; a span, as the row is a button itself */
    const offer = tool => {
      const b = make(doc, "span", "mk-btn mk-nv", "Open in Neovim"), go = ev => { ev.preventDefault(); ev.stopPropagation(); open(); };
      b.setAttribute("role", "button"); b.tabIndex = 0;
      b.addEventListener("click", go); b.addEventListener("keydown", ev => { if (ev.key === "Enter" || ev.key === " ") go(ev); });
      tool.querySelector(".ta").after(b); return S.button = b;
    };
    const open = () => {
      if (S.v && K.vws.includes(S.v)) { if (S.v.min) S.v.el.querySelector(".tv-min").click(); S.input.focus({ preventScroll: true }); return; }
      if (S.v) K.vwDrop(S.v);   /* closed with its x: its text is gone, as with a real editor */
      const vim = S.vim = make(doc, "section", "mk-vim", `<section class="mk-buf"><section class="mk-text"></section><pre class="mk-tilde" aria-hidden="true">${"~\n".repeat(60)}</pre></section>
        <section class="mk-mode"><b></b><span></span><em></em></section><section class="mk-cmdl" aria-live="polite"></section><textarea class="mk-keys" spellcheck="false" autocomplete="off" aria-label="Neovim: ${FILE}"></textarea>`);
      S.v = tile(K, "nvim timeouts.rs", "Neovim: " + FILE, vim); S.input = vim.lastChild;
      lines = disk.slice(); r = 4; c = 0; mode = "n"; cmd = pend = ""; past = []; before = null;   /* at the first line Claude changed */
      msg = `"${FILE}" ${lines.length} lines`;
      S.input.addEventListener("keydown", ev => { ev.stopPropagation(); if (press(ev)) { ev.preventDefault(); draw(); } });
      ["focus", "blur"].forEach(t => S.input.addEventListener(t, () => vim.classList.toggle("mk-off", t === "blur")));
      vim.parentNode.addEventListener("click", ev => { if (String(win.getSelection())) return; place(ev); S.input.focus({ preventScroll: true }); });
      draw(); S.input.focus({ preventScroll: true });
    };
    const place = ev => {   /* a click puts the cursor there */
      const line = ev.target.closest(".mk-text > div"), at = line && doc.caretRangeFromPoint?.(ev.clientX, ev.clientY); if (!line || mode === "c") return;
      r = [...line.parentNode.children].indexOf(line);
      const code = line.lastChild; if (at && code.contains(at.startContainer)) { const g = doc.createRange(); g.setStart(code, 0); g.setEnd(at.startContainer, at.startOffset); c = g.toString().length; } else c = lines[r].length;
      draw();
    };

    const step = was => { if (!same(was.lines, lines)) past.push(was); };
    const now = () => ({ lines: lines.slice(), r, c });
    const move = key => {
      if (key === "h" || key === "ArrowLeft") c--; else if (key === "l" || key === "ArrowRight") c++;
      else if (key === "j" || key === "ArrowDown") r++; else if (key === "k" || key === "ArrowUp") r--; else return false;
      return true;
    };
    /* true: the key was for the editor */
    const press = ev => {
      const key = ev.key;
      if (ev.ctrlKey || ev.metaKey || ev.altKey && key.length > 1 || (key.length > 1 && !/^(Escape|Enter|Backspace|Tab|Arrow\w+)$/.test(key))) return false;
      if (mode === "i") {
        const l = lines[r];
        if (key === "Escape") { mode = "n"; c--; step(before); }
        else if (key === "Enter") { const pad = l.slice(0, c).match(/^ */)[0]; lines.splice(r, 1, l.slice(0, c), pad + l.slice(c)); r++; c = pad.length; }
        else if (key === "Backspace") { if (c) { lines[r] = l.slice(0, c - 1) + l.slice(c); c--; } else if (r) { c = lines[r - 1].length; lines[r - 1] += l; lines.splice(r--, 1); } }
        else if (key.length === 1 || key === "Tab") { const t = key === "Tab" ? "    " : key; lines[r] = l.slice(0, c) + t + l.slice(c); c += t.length; }
        else move(key);
        return true;
      }
      if (mode === "c") {
        if (key === "Escape" || (key === "Backspace" && !cmd)) { mode = "n"; cmd = ""; }
        else if (key === "Backspace") cmd = cmd.slice(0, -1);
        else if (key === "Enter") { mode = "n"; const t = cmd.trim(); cmd = ""; exec(t); }
        else if (key.length === 1) cmd += key;
        return true;
      }
      if (key === "Tab") return false;   /* leaves the editor */
      msg = "";
      if (pend) { const dd = key === "d"; pend = ""; if (dd) { const was = now(); lines.splice(r, 1); if (!lines.length) lines.push(""); c = 0; step(was); } else if (key !== "Escape") msg = `d${key}: not in this mockup. Try dd`; return true; }
      if (move(key) || key === "Escape") return true;
      if (key === "i") { mode = "i"; before = now(); }
      else if (key === "d") pend = "d";
      else if (key === ":") mode = "c";
      else if (key === "x") { const was = now(); lines[r] = lines[r].slice(0, c) + lines[r].slice(c + 1); step(was); }
      else if (key === "u") { const was = past.pop(); if (was) ({ lines, r, c } = was); else msg = "Already at the oldest change"; }
      else msg = `${key === " " ? "Space" : key}: not in this mockup. Try i, x, dd, u or :w`;
      return true;
    };
    const exec = t => {
      if (t === "w" || t === "wq") { disk = lines.slice(); msg = `"${FILE}" ${lines.length} lines written`; told(); if (t === "wq") quit(); }
      else if (t === "q" && !same(lines, disk)) msg = "Not saved yet. :w saves, :q! throws the change away";
      else if (t === "q" || t === "q!") quit();
      else if (t) msg = `:${t}: not in this mockup. Try :w or :q`;
    };
    const quit = () => { const v = S.v; S.v = null; K.vwCloseRaw(v); K.vwDrop(v); K.dInput.focus({ preventScroll: true }); };

    const draw = () => {
      if (!S.v) return;
      r = Math.max(0, Math.min(lines.length - 1, r)); c = Math.max(0, Math.min(lines[r].length - (mode === "i" ? 0 : 1), c));
      const text = S.vim.querySelector(".mk-text"), buf = text.parentNode, [name, file, at] = S.vim.querySelector(".mk-mode").children;
      text.replaceChildren(...lines.map((l, i) => { const d = make(doc, "div", i === r ? "mk-here" : "", `<i>${i + 1}</i><span>${K.highlight(l, "rust")}</span>`); if (i === r) cursor(d.lastChild); return d; }));
      S.vim.dataset.mode = mode; name.textContent = { n: "NORMAL", i: "INSERT", c: "COMMAND" }[mode];
      file.textContent = FILE + (same(lines, disk) ? "" : " [+]"); at.textContent = `${r + 1}:${c + 1}`;
      const line = S.vim.querySelector(".mk-cmdl"); line.textContent = mode === "c" ? ":" + cmd : mode === "i" ? "" : pend || msg; if (mode === "c") line.append(make(doc, "span", "mk-cur", " "));
      const d = text.children[r], top = d.offsetTop - text.offsetTop; if (top < buf.scrollTop) buf.scrollTop = r ? top : 0; else if (top + d.offsetHeight > buf.scrollTop + buf.clientHeight) buf.scrollTop = top + d.offsetHeight - buf.clientHeight;
    };
    const cursor = code => {   /* wraps the character at c */
      const w = doc.createTreeWalker(code, 4), cur = make(doc, "span", "mk-cur"); let left = c, t;
      while ((t = w.nextNode())) { if (left < t.length) { const ch = t.splitText(left); ch.splitText(1); ch.replaceWith(cur); cur.append(ch); return; } left -= t.length; }
      cur.textContent = " "; code.append(cur);
    };

    /* a save shows in the chat as a row of its own, like Claude's edits; a new one after each message */
    const told = () => {
      if (row && row.matches(":has(~ .bubble)")) { base = row.saved; row = null; }
      const e = { path: FILE, kind: "edit", hunks: hunks(base, disk) }, n = K.diffCount(e.hunks.flatMap(h => h.lines));
      if (!e.hunks.length) { if (row) row.remove(); row = null; return; }
      if (!row) {
        row = make(doc, "div", "tcmd tedit mk-mine", '<button class="trow" type="button" title="Open the diff"><span class="ticon"></span><span class="tk">You edited</span><span class="ta">timeouts.rs</span><span class="tm"></span><span class="tst ok">&#10003;</span></button>');
        row.querySelector(".ticon").innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20l1-5L16 4l4 4L9 19z"/></svg>';
        const mine = row; row.firstChild.addEventListener("click", () => K.openFloat(mine, 0));
        K.dMsgs.insertBefore(row, K.dBox); K.dMsgs.scrollTop = K.dMsgs.scrollHeight;
      }
      row.saved = disk; row._items = [K.editItem(e, "")]; row.querySelector(".tm").innerHTML = K.countsHtml(n);
      row.firstChild.classList.remove("mk-flash"); void row.offsetWidth; row.firstChild.classList.add("mk-flash");
    };
    undo.push(() => { delete K.EDITS[FILE]; delete K.SCRIPTS.mock; K.vws.filter(v => v === S.v || v.tabs.some(t => t.edit?.path === FILE)).forEach(K.vwDrop); });
    return Object.assign(S, { offer });
  };

  /* ---------- 4. dev servers: saved commands in a View card, the output of one of them below ---------- */
  /* boot: its first lines; then `runs` comes round and round; crash: what ends it after the first round, until Claude has fixed it */
  const SERVERS = [
    { name: "web", cmd: "npm run dev", boot: ["VITE ready in 412 ms", "Local: http://localhost:5173/"],
      runs: ["GET / 200 in 6 ms", "GET /src/main.ts 200 in 3 ms", "hmr update /src/chat.css", "GET /src/chat.ts 200 in 4 ms"] },
    { name: "api", cmd: "cargo run -p api", boot: ["Finished dev profile in 0.38s", "Running target/debug/api", "listening on 127.0.0.1:4000"],
      runs: ["GET /chats 200 in 3 ms", "POST /permissions 202 in 5 ms", "GET /chats/7 200 in 2 ms"],
      crash: ["POST /permissions/12/answer", "thread 'main' panicked at src/timeouts.rs:31:14:", "called `Option::unwrap()` on a `None` value", "exit code 101"] },
    { name: "worker", cmd: "cargo run -p worker", boot: ["Finished dev profile in 0.21s", "waiting for jobs"],
      runs: ["job 31 title a chat: done in 0.8s", "job 32 count tokens: done in 0.1s", "job 33 clean old files: done in 0.3s"] },
  ];
  const NOW = { off: "stopped", boot: "starting", up: "running", bad: "crashed" }, EMPTY = { off: "Not running", bad: "Crashed" };
  const servers = (win, K) => {
    const doc = win.document, S = { v: null }, MOST = 200;   /* lines kept of each */
    let shown = null, fixed = false;
    const box = make(doc, "section", "mk-srv", `<section class="mk-list"></section><section class="mk-obar"><b></b></section><section class="mk-log2" tabindex="0" aria-label="Output"></section>`);
    const [list, bar, out] = box.children, send = sender(doc, K, () => shown.name + ": crashed"), clear = make(doc, "button", "mk-btn", "Clear");
    bar.append(send, clear);
    clear.addEventListener("click", () => { shown.lines = []; show(shown); });

    const all = SERVERS.map(def => {
      const row = make(doc, "section", "mk-one", `<button type="button" class="mk-pick" title="Show its output"><b></b><span></span>${PILL}</button><button type="button" class="mk-btn mk-again" title="Restart" aria-label="Restart ${def.name}"><svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M10 6a4 4 0 1 1-1.2-2.85M10 1.2v2.3H7.7"/></svg></button><button type="button" class="mk-btn mk-go"></button>`);
      const s = { ...def, row, st: "off", lines: [], tok: 0 }, [pick, again, go] = row.children;
      pick.children[0].textContent = def.name; pick.children[1].textContent = def.cmd;
      pick.addEventListener("click", () => show(s));
      again.addEventListener("click", () => start(s));
      go.addEventListener("click", () => (s.st === "up" || s.st === "boot" ? stop(s) : start(s)));
      list.append(row); return s;
    });
    box.addEventListener("keydown", ev => {
      if (!["Enter", " ", "ArrowUp", "ArrowDown"].includes(ev.key)) return;
      ev.stopPropagation();   /* the canvas has keys of its own */
      const d = { ArrowDown: 1, ArrowUp: -1 }[ev.key], to = d && ev.target.closest(".mk-list") && all[all.indexOf(shown) + d];
      if (to) { ev.preventDefault(); show(to); to.row.firstChild.focus({ preventScroll: true }); }
    });

    const set = (s, st) => {
      s.st = st; s.row.dataset.st = st;
      pill(s.row.querySelector(".mk-pill"), st, NOW[st]);
      const go = s.row.lastChild; go.textContent = st === "up" || st === "boot" ? "Stop" : "Start"; go.setAttribute("aria-label", `${go.textContent} ${s.name}`);
      if (s === shown) { send.hidden = st !== "bad"; if (!s.lines.length) show(s); }
    };
    const show = s => {
      shown = s; all.forEach(o => { o.row.classList.toggle("mk-here", o === s); o.row.firstChild.setAttribute("aria-pressed", String(o === s)); });
      bar.firstChild.textContent = s.name; send.hidden = s.st !== "bad";
      out.replaceChildren(...(s.lines.length ? s.lines.map(draw) : [make(doc, "p", "mk-none", EMPTY[s.st] || "Waiting for output")])); out.scrollTop = out.scrollHeight;
    };
    const draw = t => make(doc, "pre", t.startsWith("$ ") ? "mk-ran" : "", K.highlight(t, "out"));
    const say = (s, t) => {
      s.lines.push(t); if (s.lines.length > MOST) s.lines.shift();
      if (s !== shown) return;
      const end = out.scrollTop + out.clientHeight > out.scrollHeight - 30;   /* scrolled up to read: stays there */
      if (s.lines.length === 1) out.replaceChildren(); else if (out.children.length >= MOST) out.firstChild.remove();
      out.append(draw(t)); if (end) out.scrollTop = out.scrollHeight;
    };
    const start = async s => {
      const mine = ++s.tok, next = async (t, ms) => { await sleep(ms); if (mine !== s.tok) return false; say(s, t); return true; };
      set(s, "boot"); show(s); say(s, "$ " + s.cmd);
      for (const t of s.boot) if (!await next(t, 260)) return;
      set(s, "up");
      for (let i = 0; ; i++) {
        if (s.crash && !fixed && i === s.runs.length) break;
        if (!await next(s.runs[i % s.runs.length], i < s.runs.length ? 550 : 1700)) return;
      }
      for (const [i, t] of s.crash.entries()) if (!await next(t, i ? 40 : 600)) return;
      set(s, "bad");
    };
    const stop = s => { s.tok++; say(s, "stopped"); set(s, "off"); };

    /* closing the tile stops nothing: opened again, it shows what ran on */
    const open = () => {
      if (S.v && K.vws.includes(S.v)) { if (S.v.min) S.v.el.querySelector(".tv-min").click(); }
      else { if (S.v) K.vwDrop(S.v); S.v = tile(K, "servers", "Dev servers", box); show(shown); }
      shown.row.firstChild.focus({ preventScroll: true });
    };
    shown = all[0]; all.forEach(s => set(s, "off"));
    answers(win, K, '.bfile[title$=": crashed"]', async () => {
      await K.sayLine("The request was answered just as its timer fired, so its entry was already gone and unwrap() panicked. I'll treat a missing entry as answered.");
      fixed = true; await K.sayLine("Fixed. Start api again: it stays up now.");
    });
    undo.push(() => { all.forEach(s => { s.tok++; }); if (S.v) K.vwDrop(S.v); });
    S.item = plusItem(K, "Dev servers", "saved commands", open);
    S.go = i => all[i].row.lastChild; S.state = i => all[i].st; S.send = send;
    return S;
  };

  /* ---------- 5. other agents: a new chat picks its agent where the model is picked ---------- */
  const AGENTS = {
    claude: { name: "Claude", models: ["Fable 5.2", "Opus 5.5", "Sonnet 5.5", "Haiku 5.5"], first: 1, efforts: ["Low", "Medium", "High", "Extra high", "Max"] },
    codex: { name: "Codex", models: ["GPT-5.6 Sol", "GPT-5.6 Terra"], first: 0, efforts: ["Low", "Medium", "High", "Extra high"] },
    gemini: { name: "Antigravity", models: ["Gemini 4 Neon", "Gemini 4 Hydrogen"], first: 1, efforts: ["Low", "High"] },
  };
  const CHECK = '<svg class="chk" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 8.6l3.2 3.1L13 4.6"/></svg>';
  const MORE = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.5l4.5 4.5L6 12.5"/></svg>';
  const LATE = "tests/late_answer.rs";
  const NEWTEST = { kind: "new", hunks: [{ o: 0, n: 1, lines: ["+#[tokio::test]", "+async fn a_late_answer_is_ignored() {", "+    let bridge = Bridge::with_timeout(secs(5));", "+    let id = bridge.ask(\"cargo test\").await;", "+    advance(secs(6)).await;", "+    assert_eq!(bridge.answer(id, Allow), Err(Gone));", "+}"] }] };
  const agents = (win, first) => {
    const doc = win.document, D = win.__demo, CHS = win.__chats, S = {}, all = new Map(), ids = Object.keys(AGENTS), gen = D.dk("gen"), hooks = D.dk("makeHooks");
    const blank = C => C.el.classList.contains("empty");

    const add = C => {
      const K = C.dk("({ isShut, dMsgs, dInput, send, closePops, SCRIPTS, EDITS, runScript, runCmd, runOneEdit, sayLine })"), q = s => C.el.querySelector(s), off = new win.AbortController(), on = { signal: off.signal };
      const pop = K.pop = q("#pop-model"), model = q("#demo-model-name"), effort = q("#demo-effort");
      K.C = C; K.turn = null; all.set(C, K); K.EDITS[LATE] = NEWTEST;
      const A = () => AGENTS[K.id], name = () => A().name;
      const dress = id => { K.id = id; C.el.dataset.mk = id; K.dInput.setAttribute("aria-label", "Message to " + name()); };
      K.choose = id => {
        if (id === K.id) return;
        dress(id); model.textContent = A().models[A().first]; if (!A().efforts.includes(effort.textContent)) effort.textContent = "High";
        if (!K.isShut(pop)) draw();
      };

      /* The page's picker with the agents as a first column, in a chat that has not begun. It is drawn here, as the page's own list is fixed.
         at: the column (0 agents, 1 models and Effort, 2 levels) and the row in it */
      let at = { col: 1, row: 0 };
      const row = (col, i, text, on, more = "") => `<div class="mrow${at.col === col && at.row === i ? " on" : ""}${col === 1 && i === A().models.length && at.col === 2 ? " open" : ""}" data-mk-at="${col} ${i}" role="menuitem${more ? "" : "radio"}"${more ? "" : ` aria-checked="${on}"`}>${text}${on ? CHECK : ""}${more}</div>`;
      const cols = () => [blank(C) ? ids.map(id => AGENTS[id].name) : [], [...A().models, "Effort"], A().efforts];
      const draw = () => {
        const [who, models, levels] = cols(), last = models.length - 1;
        pop.innerHTML = (who.length ? `<div class="mcol mk-agents">${who.map((n, i) => row(0, i, `<i class="mk-ag" data-ag="${ids[i]}"></i>${n}`, ids[i] === K.id)).join("")}</div>` : "")
          + `<div class="mcol mk-models">${models.slice(0, last).map((n, i) => row(1, i, n, n === model.textContent)).join("")}<hr>${row(1, last, "Effort", false, `<span class="val">${effort.textContent}${MORE}</span>`)}</div>`
          + `<div class="mcol mlev${at.col === 2 || (at.col === 1 && at.row === last) ? " act" : ""}">${levels.map((n, i) => row(2, i, n, n === effort.textContent)).join("")}</div>`;
        drawn.takeRecords();
      };
      const go = (col, i) => { if (at.col === col && at.row === i) return; at = { col, row: i }; draw(); };
      const now = col => (col === 0 ? ids.indexOf(K.id) : col === 1 ? A().models.indexOf(model.textContent) : A().efforts.indexOf(effort.textContent));
      const take = (col, i) => {
        const was = model.textContent + effort.textContent;
        if (col === 0) { at = { col, row: i }; K.choose(ids[i]); return; }
        if (col === 1 && i === A().models.length) { go(2, now(2)); return; }
        (col === 1 ? model : effort).textContent = cols()[col][i]; K.closePops();
        if (!blank(C) && was !== model.textContent + effort.textContent) q("#demo-cue").hidden = false;   /* as the page does: the next message reads the chat again */
      };
      const drawn = new win.MutationObserver(() => { at = { col: 1, row: now(1) }; draw(); });   /* the page has just opened its own list */
      drawn.observe(pop, { childList: true });
      const spot = ev => ev.target.closest("[data-mk-at]")?.dataset.mkAt.split(" ").map(Number);
      pop.addEventListener("pointermove", ev => { const s = spot(ev); if (s) go(...s); }, on);
      pop.addEventListener("click", ev => { const s = spot(ev); if (s) take(...s); }, on);
      K.key = key => {   /* j k h l, Enter, Esc as in the page; true: used */
        const d = { ArrowDown: 1, j: 1, ArrowUp: -1, k: -1 }[key], n = cols()[at.col].length;
        if (d) { const i = (at.row + d + n) % n; if (at.col === 0) take(0, i); else go(at.col, i); }
        else if (key === "Enter" && at.col) take(at.col, at.row);
        else if (["ArrowRight", "l", "Enter"].includes(key)) { if (at.col === 0) go(1, now(1)); else if (at.col === 1 && at.row === n - 1) go(2, now(2)); }
        else if (["ArrowLeft", "h"].includes(key) || (key === "Escape" && at.col === 2)) { if (at.col === 2) go(1, A().models.length); else if (at.col === 1 && blank(C)) go(0, now(0)); }
        else if (key === "Escape") K.closePops();
        else return false;
        return true;
      };
      K.row = (col, i) => pop.querySelector(`[data-mk-at="${col} ${i}"]`);

      /* the page's card and its answers, in this agent's name */
      const seen = new win.MutationObserver(list => list.forEach(m => m.addedNodes.forEach(n => {
        if (n.nodeType !== 1) return;
        if (n.matches(".tperm") && K.id !== "claude") {
          const w = doc.createTreeWalker(n, 4); let t; while ((t = w.nextNode())) t.data = t.data.replace("Claude", name());
          if (K.id === "gemini") n.querySelector('[data-k="a"]')?.remove();   /* Antigravity has no "always" */
          const ta = n.querySelector("textarea"); if (ta) { ta.placeholder = `Tell ${name()} why`; ta.setAttribute("aria-label", "Reply to " + name()); }
        }
        if (n.matches(".bubble") && n.parentNode === K.dMsgs) { K.SCRIPTS.mock = K.turn || (() => anything(K, name())); K.turn = null; K.runScript("mock"); }
      })));
      seen.observe(K.dMsgs, { childList: true, subtree: true });
      K.off = () => { off.abort(); drawn.disconnect(); seen.disconnect(); delete K.SCRIPTS.mock; delete K.EDITS[LATE]; delete C.el.dataset.mk; K.closePops(); pop.replaceChildren(); };
      dress("claude");
      return K;
    };
    /* what a visitor's own message gets */
    const anything = async (K, name) => {
      await K.sayLine(`${name} would answer here. In this mockup it only asks to run a command.`);
      const said = await K.runCmd({ cmd: "cargo test", ask: true, secs: 1.2, ok: true, meta: "6 passed", out: ["running 6 tests", "test result: ok. 6 passed; 0 failed"] });
      await K.sayLine(said === "ok" ? "It ran, and all 6 tests pass." : "Then it does not run.");
    };

    const keys = ev => {   /* before the page's own keys, which know only its own list */
      const K = all.get(CHS.cur); if (!K || K.isShut(K.pop) || ev.ctrlKey || ev.metaKey || !K.key(ev.key)) return;
      ev.preventDefault(); ev.stopImmediatePropagation();
    };
    win.addEventListener("keydown", keys, true);

    add(first); const hook = C => { if (!all.has(C)) add(C); };
    hooks.push(hook);
    S.of = C => all.get(C);
    /* a chat gets this size and stands right of the last one */
    S.beside = (C, last) => {
      const A = last.sect; Object.assign(C.box, { w: A.w - 28, h: A.h - 50 }); C.place(); C.tidy(true);
      Object.assign(C.sect, { w: A.w, h: A.h, fx: 1 }); C.tidy(true);
      C.shift(A.x + A.w + 62 - C.sect.x, A.y - C.sect.y); C.fitSection();
      return all.get(C);
    };
    S.fit = (...list) => { const b = list.map(C => C.bbox()); fit(D, { L: Math.min(...b.map(r => r.L)), T: Math.min(...b.map(r => r.T)), R: Math.max(...b.map(r => r.R)), B: Math.max(...b.map(r => r.B)) }); };
    undo.push(() => {
      win.removeEventListener("keydown", keys, true); hooks.splice(hooks.indexOf(hook), 1); all.forEach(K => K.off());
      if (D.dk("gen") !== gen) return;   /* the page has started over: these chats are gone already */
      if (CHS.closed.includes(first)) D.dk("reopenChat")(first);
      CHS.select(first);
      [CHS.list, CHS.closed].forEach(list => { for (const C of [...list]) if (C !== first) { list.splice(list.indexOf(C), 1); C.destroy(); } });
      D.dk("syncOff")(); D.dk("play").toggleAttribute("data-multi", false);
      win.dispatchEvent(new win.Event("clerse:asks"));
    });
    return S;
  };

  /* ---------- 8. story: a long run told in rounds, in a View card: the goal, what changed, the proof, the result ---------- */
  const TESTED = ["asks_before_a_command", "allow_runs_it", "deny_stops_it", "two_requests_at_once", "silence_is_a_deny", "clamps_low_values", "clamps_high_values", "a_late_answer_is_ignored", "shows_the_seconds_left"];
  const testRun = (n, bad) => ({ what: "cargo test", ok: !bad, meta: bad ? "1 failed" : `${n} passed`, out: [`running ${n} tests`, ...TESTED.slice(0, n).map(t => `test ${t} ... ${t === bad ? "FAILED" : "ok"}`), "",
    ...(bad ? ["assertion `left == right` failed", "  left: 86400", " right: 3600", "", `test result: FAILED. ${n - 1} passed; 1 failed`] : [`test result: ok. ${n} passed; 0 failed`])] });
  const added = (path, ...lines) => ({ path, kind: "new", hunks: [{ o: 0, n: 1, lines: lines.map(l => "+" + l) }] });
  const CARDTEST = added("tests/card.rs", "#[tokio::test(start_paused = true)]", "async fn shows_the_seconds_left() {", "    let card = Card::new(\"cargo test\", secs(5));", "    assert!(card.title().ends_with(\"(5s)\"));", "    advance(secs(2)).await;", "    assert!(card.title().ends_with(\"(3s)\"));", "}");
  /* gap: what the proof does not show */
  const STORY = [
    { name: "Timer", mins: 24, goal: "A request that nobody answers is denied", result: "After the time limit the request is denied, and its entry is gone.", proof: [testRun(5)], files: [
      { path: "src/bridge.rs", kind: "edit", hunks: [{ o: 21, n: 21, lines: [" pub async fn ask(&self, cmd: &str) -> Id {", "     let id = self.next_id();", "     self.pending.insert(id, Request::new(cmd));", "+    self.deny_after(id, self.limit);", "     id", " }", "+", "+fn deny_after(&self, id: Id, limit: Duration) {", "+    let pending = self.pending.clone();", "+    spawn(async move {", "+        sleep(limit).await;", "+        if let Some(req) = pending.remove(&id) {", "+            req.answer(Deny);", "+        }", "+    });", "+}"] }] },
      added("tests/silence.rs", "#[tokio::test(start_paused = true)]", "async fn silence_is_a_deny() {", "    let bridge = Bridge::with_timeout(secs(5));", "    let id = bridge.ask(\"cargo test\").await;", "    advance(secs(6)).await;", "    assert_eq!(bridge.state(id), Denied);", "}")] },
    { name: "Limits", mins: 31, goal: "A bad setting can't switch the timer off", result: "The limit stays between 5 seconds and 1 hour. The first try allowed a whole day, and a test caught it.", proof: [testRun(7, "clamps_high_values"), testRun(7)], files: [
      { path: FILE, kind: "edit", hunks: [{ o: 3, n: 3, lines: [" " + CODE[2], " ", "-const LIMIT: Duration = Duration::from_secs(60);", ...[CODE[4], LIMIT + "3600;", ...CODE.slice(6, 11)].map(l => "+" + l), " "] }] },
      added("tests/limits.rs", "#[test]", "fn clamps_low_values() {", "    assert_eq!(clamped(0), secs(5));", "}", "", "#[test]", "fn clamps_high_values() {", "    assert_eq!(clamped(90_000), secs(3600));", "}")] },
    { name: "Card", mins: 38, goal: "The card shows the time that is left", result: "The card counts down the seconds until the request is denied.", gap: "No test covers this", proof: [{ what: "cargo check", ok: true, meta: "compiles", out: ["    Checking clerse v0.1.0", "    Finished dev profile in 1.12s"] }], files: [
      { path: "src/card.rs", kind: "edit", hunks: [{ o: 34, n: 34, lines: [" pub fn title(&self) -> String {", "-    format!(\"Claude wants to run {}\", self.cmd)", "+    let left = self.deadline - Instant::now();", "+    format!(\"Claude wants to run {} ({}s)\", self.cmd, left.as_secs())", " }"] }] }] },
    { name: "Late answer", mins: 19, goal: "An answer that comes too late does nothing", result: "A late answer gets an error back, and nothing runs.", proof: [testRun(8)], files: [
      { path: "src/bridge.rs", kind: "edit", hunks: [{ o: 48, n: 59, lines: [" pub fn answer(&self, id: Id, a: Answer) -> Result<(), Gone> {", "-    self.pending.remove(&id).unwrap().answer(a);", "+    let req = self.pending.remove(&id).ok_or(Gone)?;", "+    req.answer(a);", "     Ok(())", " }"] }] },
      { ...NEWTEST, path: LATE }] },
  ];
  const story = (win, K) => {
    const doc = win.document, S = { v: null }, all = STORY.map(r => ({ ...r, st: "", open: -1 }));   /* st: "", fine or asked; open: the row whose proof is unfolded */
    let at = 0;
    const box = make(doc, "section", "mk-story", `<section class="mk-rounds">${all.map(() => `<button type="button" class="mk-round">${PILL}</button>`).join("")}</section><section class="mk-tale"></section>
      <section class="mk-foot"><button type="button" class="mk-btn" data-s="back">Back</button><button type="button" class="mk-btn" data-s="next">Next</button><span></span><button type="button" class="mk-key" data-s="ask"><kbd>a</kbd>Ask about it</button><button type="button" class="mk-key" data-k="y" data-s="fine"><kbd>y</kbd><b></b></button></section>`);
    box.tabIndex = -1; box.setAttribute("aria-label", "Story of the run");
    const [tabs, tale, foot] = box.children, button = s => foot.querySelector(`[data-s="${s}"]`);

    /* the row in the chat that opens it */
    const row = make(doc, "div", "tcmd mk-told", '<button class="trow" type="button" title="Read the run round by round"><span class="ticon"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 6h.01M5 12h.01M5 18h.01M10 6h9M10 12h9M10 18h9"/></svg></span><span class="tk">Story</span><span class="ta"></span><span class="tm"></span></button>');
    const mins = all.reduce((n, r) => n + r.mins, 0);
    row.querySelector(".ta").textContent = `${all.length} rounds in ${Math.floor(mins / 60)}h ${mins % 60}m`;
    row.firstChild.addEventListener("click", () => open());

    const code = (t, lang) => K.highlight(t, lang) || " ";
    const diff = e => `<div class="dv-rows">${e.hunks.map(h => { let o = h.o, n = h.n; return h.lines.map(l => { const k = l[0]; return `<div class="dl ${k === "+" ? "add" : k === "-" ? "del" : ""}"><i>${k === "+" ? "" : o++}</i><i>${k === "-" ? "" : n++}</i><b>${k === "-" ? "\u2212" : k}</b><span>${code(l.slice(1), "rust")}</span></div>`; }).join(""); }).join("")}</div>`;
    const rowsOf = r => [...r.files.map(e => ({ name: e.path, meta: K.countsHtml(K.diffCount(e.hunks.flatMap(h => h.lines))), more: () => diff(e) })),
      ...r.proof.map(t => ({ sign: t.ok ? "ok" : "bad", name: t.what, meta: t.meta, more: () => `<pre>${t.out.map(l => code(l, "out")).join("\n")}</pre>` }))];
    const draw = () => {
      const r = all[at], had = [...tale.querySelectorAll(".mk-fact")].indexOf(doc.activeElement), list = rowsOf(r);
      all.forEach((o, i) => { const b = tabs.children[i]; pill(b.firstChild, { fine: "done", asked: "live" }[o.st] || (o.gap ? "bad" : "next"), o.name); b.classList.toggle("mk-here", i === at); b.setAttribute("aria-pressed", String(i === at)); b.title = `Round ${i + 1}: ${o.goal}`; });
      const facts = (from, to) => list.slice(from, to).map((f, n) => { const i = from + n, on = r.open === i; return `<button type="button" class="mk-fact" aria-expanded="${on}" data-i="${i}">${f.sign ? `<b class="mk-sign" data-ok="${f.sign}">${f.sign === "ok" ? "\u2713" : "\u2715"}</b>` : ""}<code>${f.name}</code><em>${f.meta}</em>${MORE}</button>${on ? `<section class="mk-more">${f.more()}</section>` : ""}`; }).join("");
      const part = (name, html) => `<h4>${name}</h4><section>${html}</section>`, n = r.files.length;
      tale.innerHTML = `<section class="mk-when"><span>Round ${at + 1} of ${all.length}</span><span>${r.mins} min</span></section>${part("Goal", `<p class="mk-goal">${r.goal}</p>`)}${part("Changed", facts(0, n))}${part("Proof", facts(n) + (r.gap ? `<p class="mk-gap"><b class="mk-sign" data-ok="gap">!</b>${r.gap}</p>` : ""))}${part("Result", `<p>${r.result}</p>`)}`;
      if (had >= 0) tale.querySelectorAll(".mk-fact")[had]?.focus({ preventScroll: true });
      const fine = all.filter(o => o.st === "fine").length;
      button("back").disabled = !at; button("next").disabled = at === all.length - 1;
      button("fine").lastChild.textContent = r.st === "fine" ? "Not fine" : "Fine";
      foot.querySelector("span").textContent = row.querySelector(".tm").textContent = `${fine} of ${all.length} fine`;
    };
    const go = i => { if (!all[i] || i === at) return; at = i; draw(); tale.scrollTop = 0; if (doc.activeElement?.disabled || !box.contains(doc.activeElement)) box.focus({ preventScroll: true }); };
    const acts = {
      back: () => go(at - 1), next: () => go(at + 1),
      ask: () => chip(K, `Round ${at + 1}: ${all[at].name}`),
      fine: () => {   /* and on to the next round that is still open */
        const r = all[at]; if (r.st === "fine") { r.st = ""; draw(); return; }
        r.st = "fine"; draw(); const to = [...all.keys()].map(i => (at + 1 + i) % all.length).find(i => !all[i].st); if (to !== undefined) go(to);
      },
    };
    foot.addEventListener("click", ev => { const b = ev.target.closest("[data-s]"); if (b) acts[b.dataset.s](); });
    tabs.addEventListener("click", ev => { const b = ev.target.closest(".mk-round"); if (b) go([...tabs.children].indexOf(b)); });
    tale.addEventListener("click", ev => {
      const b = ev.target.closest(".mk-fact"); if (!b) return;
      const r = all[at], i = +b.dataset.i; r.open = r.open === i ? -1 : i; draw();
      const el = tale.querySelector(`[data-i="${i}"]`), a = el.getBoundingClientRect(), z = a.height / el.offsetHeight || 1, more = el.nextElementSibling;
      if (r.open === i) { const over = (more.getBoundingClientRect().bottom - tale.getBoundingClientRect().bottom) / z + 8, room = (a.top - tale.getBoundingClientRect().top) / z - 8; if (over > 0) tale.scrollTop += Math.min(over, room); }
    });
    box.addEventListener("keydown", ev => {
      if (ev.ctrlKey || ev.metaKey || ev.altKey) return;
      if (ev.key === "Enter" || ev.key === " ") { ev.stopPropagation(); return; }   /* the canvas has keys of its own */
      const act = { ArrowLeft: "back", ArrowRight: "next", y: "fine", a: "ask" }[ev.key]; if (!act) return;
      ev.preventDefault(); ev.stopPropagation(); acts[act]();
    });

    const open = () => {
      if (S.v && K.vws.includes(S.v)) { if (S.v.min) S.v.el.querySelector(".tv-min").click(); }
      else {
        if (S.v) K.vwDrop(S.v); S.v = tile(K, "story", "Story of the run", box);
        box.parentNode.addEventListener("click", ev => { if (!ev.target.closest("button") && !String(win.getSelection())) box.focus({ preventScroll: true }); });
      }
      box.focus({ preventScroll: true });
    };
    answers(win, K, '.bfile[title^="Round "]', async name => {
      const i = parseInt(name.slice(6), 10) - 1, r = all[i], was = r.st; r.st = "asked"; draw();
      let after = was;
      try {
        if (!r.gap) { await K.sayLine(`Claude would answer about round ${i + 1} here. In this mockup only round 3 has something to fix.`); return; }
        await K.sayLine("Right, I only checked that it compiles. I'll add a test.");
        await K.runOneEdit(CARDTEST.path);
        const run = testRun(9); await K.runCmd({ cmd: run.what, secs: 1.2, ok: true, meta: run.meta, out: run.out });
        Object.assign(r, { files: [...r.files, CARDTEST], proof: [run], gap: "", open: -1 }); after = "";
        await K.sayLine("Now a test covers it. Round 3 shows the new proof.");
      } finally { r.st = after; draw(); }
    });
    K.EDITS[CARDTEST.path] = CARDTEST;
    draw(); K.dMsgs.insertBefore(row, K.dBox); K.dMsgs.scrollTop = K.dMsgs.scrollHeight;
    undo.push(() => { delete K.EDITS[CARDTEST.path]; if (S.v) K.vwDrop(S.v); });
    return Object.assign(S, { row: row.firstChild, button, fact: i => tale.querySelector(`[data-i="${i}"]`) });
  };

  /* ---------- 6. one chat gives work to another: a row and a line show it, two agents judge the result, you keep it or send it back ---------- */
  const INTIME = ["+", "+#[tokio::test]", "+async fn a_timely_answer_counts() {", "+    let bridge = Bridge::with_timeout(secs(5));", "+    let id = bridge.ask(\"cargo test\").await;", "+    advance(secs(4)).await;", "+    assert_eq!(bridge.answer(id, Allow), Ok(()));", "+}"];
  const FIRST = NEWTEST.hunks[0].lines, REMARK = "Also test a timely answer.";
  /* a round: what the other chat says and edits, the change so far, what the two judges say of it (keep, or not) */
  const ROUNDS = [
    { say: "I'll put it in a file of its own, next to the other tests.", edit: NEWTEST, tests: 6, whole: NEWTEST, end: "The test is written, and it passes.",
      judges: [["claude", true, "It fails without the timeout, as it should."], ["gemini", false, "A timely answer is not tested."]], kept: "The test for a late answer is in." },
    { say: "I'll add it to the same file.", edit: { kind: "edit", hunks: [{ o: 5, n: 5, lines: [...FIRST.slice(4).map(l => " " + l.slice(1)), ...INTIME] }] }, tests: 7, end: "Both sides of the limit are tested now.",
      whole: { kind: "new", hunks: [{ o: 0, n: 1, lines: [...FIRST, ...INTIME] }] },
      judges: [["claude", true, "Both sides of the limit are tested."], ["gemini", true, "My remark is fixed."]], kept: "Both tests are in, and all 7 pass." },
  ];
  const helpers = (win, S, A, B) => {   /* A gives the work, B does it: two chats of agents() */
    const doc = win.document, D = win.__demo, CHS = win.__chats, cam = D.dk("cam"), H = {}, off = new win.AbortController();
    [A, B].forEach(K => Object.assign(K, K.C.dk("({ dBox, toEnd, setMode, setStatus, scriptWait, ticker, openFloat, editItem, diffCount, countsHtml, bLinks, afterPlace })")));
    const line = doc.createElementNS("http://www.w3.org/2000/svg", "path"); line.setAttribute("class", "mk-give"); A.bLinks.append(line);
    let from = null, to = null, card = null;   /* the row and the message the line joins; the open card's own keys */

    const link = () => {
      const a = A.C.sect, b = B.C.sect, on = from?.isConnected && to?.isConnected && a && b && a !== b && !CHS.closed.includes(A.C) && !CHS.closed.includes(B.C);
      line.style.display = on ? "" : "none"; if (!on) return;
      const z = D.dk("zoom"), top = cam.getBoundingClientRect().top;
      const y = (el, K) => { const m = K.dMsgs.getBoundingClientRect(), r = el.getBoundingClientRect(); return (Math.max(m.top + 12 * z, Math.min(m.bottom - 12 * z, r.top + Math.min(r.height / 2, 14 * z))) - top) / z; };   /* scrolled away: the line waits at the window's edge */
      const right = b.x >= a.x, xa = right ? a.x + a.w : a.x, xb = right ? b.x : b.x + b.w, mid = (xa + xb) / 2;
      line.setAttribute("d", `M${xa} ${y(from, A)}H${mid}V${y(to, B)}H${xb}`);
    };
    const flow = way => { line.dataset.way = way; link(); };   /* there, back, or none: the line rests */
    [A, B].forEach(K => { K.afterPlace.push(link); K.dMsgs.addEventListener("scroll", link, { passive: true, signal: off.signal }); });

    /* B gets the task as a message that names its sender; what it had half written stays */
    const give = (text, R, el) => {   /* el: its last edit, when it has nothing to add */
      const job = { state: "", el }, draft = B.dInput.value;
      const mark = () => {
        const b = [...B.dMsgs.querySelectorAll(":scope > .bubble")].pop(); if (!b || b.dataset.text !== text || b.querySelector(".mk-from")) return;
        const f = make(doc, "span", "mk-from"); f.textContent = "from " + A.C.titleEl.textContent.trim(); b.prepend(f); to = b; link();
      };
      B.turn = async () => {
        try {
          mark();
          if (el) { await B.sayLine("In this mockup I have nothing more to add. The change stays as it is."); job.state = "done"; return; }
          B.EDITS[LATE] = R.edit;
          await B.sayLine(R.other || R.say);
          await B.runOneEdit(LATE); job.el = [...B.dMsgs.querySelectorAll(".tedit")].pop();
          await B.runCmd({ cmd: "cargo test", secs: 1.1, ok: true, meta: `${R.tests} passed`, out: [`running ${R.tests} tests`, `test result: ok. ${R.tests} passed; 0 failed`] });
          await B.sayLine(R.end); job.state = "done";
        } catch (e) { job.state = "stopped"; throw e; }
      };
      B.send(text); if (draft) { B.dInput.value = draft; B.dInput.dispatchEvent(new win.Event("input", { bubbles: true })); }
      mark(); return job;
    };

    const visit = el => { if (CHS.closed.includes(B.C)) D.dk("reopenChat")(B.C); CHS.select(B.C); S.fit(A.C, B.C); if (el?.isConnected) { el.scrollIntoView({ block: "nearest" }); el.classList.remove("mk-flash"); void el.offsetWidth; el.classList.add("mk-flash"); } link(); };
    /* the change so far, as a diff beside the chat that made it */
    const show = (job, whole) => {
      visit(); const was = job.el._items; job.el._items = [B.editItem(whole, "")]; B.openFloat(job.el, 0); job.el._items = was;
      setTimeout(() => { if (line.isConnected) S.fit(A.C, B.C); }, 350);
    };

    /* one round in A: the row, then the card; true: kept */
    const round = async (task, n) => {
      const R = { ...ROUNDS[Math.min(n, ROUNDS.length - 1)] }, who = AGENTS[B.id].name, whole = { ...R.whole, path: LATE }, last = n >= ROUNDS.length;
      if (n && task !== REMARK) R.other = "In this mockup I can add only one thing: a test for a timely answer.";
      const el = make(doc, "div", "tcmd mk-gave", `<button class="trow" type="button" title="Go to that chat"><span class="ticon"><i class="mk-ag" data-ag="${B.id}"></i></span><span class="tk"></span><span class="ta"></span><span class="tm"></span><span class="tst"><i class="tspin"></i></span></button>`);
      const [, tk, ta, tm, st] = el.firstChild.children, counts = A.countsHtml(A.diffCount(whole.hunks.flatMap(h => h.lines)));
      const end = (cls, sign, text) => { st.className = "tst " + cls; st.textContent = sign; if (text) tm.textContent = text; };
      tk.textContent = (n ? "Back to " : "Gave ") + who; ta.textContent = task; el._label = `${tk.textContent}: ${task}`; el._items = [A.editItem(whole, "")];
      A.dMsgs.insertBefore(el, A.dBox); A.toEnd(); A.setStatus("waiting for " + who);
      let mine = null; el.firstChild.addEventListener("click", () => visit(mine));
      from = el.firstChild; const job = give(task, R, last ? H.job.el : null);
      mine = to; H.job = job; flow("there");
      const stop = A.ticker(tm, win.performance.now());
      try { while (!job.state) await A.scriptWait(80); } catch (e) { flow("none"); throw e; } finally { stop(); }
      if (job.state === "stopped") { flow("none"); end("off", "\u25a0", "stopped"); el.classList.add("tdone"); await A.sayLine(`${who} was stopped, so nothing changed here.`); return true; }
      tm.innerHTML = counts; end("off", "\u2026"); flow("back");
      const said = await judge(el, R, job, whole, counts, who);
      end(...(said.keep ? ["ok", "\u2713"] : ["off", "\u21a9", "sent back"])); el.classList.add("tdone");
      if (said.keep) { flow("none"); await A.sayLine("Kept. " + R.kept); return true; }
      return round(said.text, n + 1);
    };

    const judge = async (el, R, job, whole, counts, who) => {
      const box = make(doc, "div", "tperm mk-judge", `<div class="tperm-q"><span></span></div><button type="button" class="mk-file" title="Open the diff"><code>late_answer.rs</code><span>${counts}</span></button>
        <div class="mk-votes">${R.judges.map(([id]) => `<div class="mk-vote" title="Reads only the change, not the chat"><i class="mk-ag" data-ag="${id}"></i><b>${AGENTS[id].name}</b>${PILL}<span></span></div>`).join("")}</div>
        <div class="tperm-keys" hidden><button type="button" data-k="y"><kbd>y</kbd>keep</button><button type="button" data-k="r"><kbd>r</kbd>send back</button></div>
        <div class="tperm-reply" hidden><textarea rows="1" aria-label="What ${who} should change" placeholder="What should ${who} change?"></textarea><div class="tperm-ra"><small>Enter sends it \u00b7 Esc backs out</small><button type="button" data-r="back">Back</button><button type="button" data-r="send" class="go">Send back</button></div></div>`);
      const q = box.querySelector(".tperm-q span"), keys = box.querySelector(".tperm-keys"), reply = box.querySelector(".tperm-reply"), ta = reply.firstElementChild, votes = [...box.querySelectorAll(".mk-vote")];
      let said = null;
      q.textContent = "Two agents read the change"; votes.forEach(v => pill(v.querySelector(".mk-pill"), "live", "reading"));
      box.querySelector(".mk-file").addEventListener("click", () => show(job, whole));
      const send = () => { const t = ta.value.trim(); if (t) said = { keep: false, text: t }; else ta.focus(); };
      const write = on => { keys.hidden = on; reply.hidden = !on; if (on) { ta.focus({ preventScroll: true }); ta.setSelectionRange(ta.value.length, ta.value.length); A.toEnd(); } else ta.blur(); A.setMode(on ? "insert" : "request"); };
      const press = k => { if (k === "y") said = { keep: true }; else if (k === "r") write(true); else return false; return true; };
      keys.addEventListener("click", ev => press(ev.target.closest("[data-k]")?.dataset.k));
      reply.addEventListener("click", ev => { const r = ev.target.closest("[data-r]")?.dataset.r; if (r === "send") send(); else if (r) write(false); });
      ta.addEventListener("keydown", ev => {
        ev.stopPropagation();   /* the canvas has keys of its own */
        if (ev.key === "Enter" && !ev.shiftKey && !ev.isComposing) { ev.preventDefault(); send(); } else if (ev.key === "Escape") { ev.preventDefault(); write(false); }
      });
      el.append(box); A.toEnd();
      try {
        for (const [i, [, keep, why]] of R.judges.entries()) {
          await A.scriptWait(i ? 700 : 1000);
          pill(votes[i].querySelector(".mk-pill"), keep ? "done" : "bad", keep ? "keep" : "send back"); votes[i].lastChild.textContent = why; A.toEnd();
          if (!keep) ta.value = REMARK;
        }
        flow("none"); q.textContent = `Keep ${who}'s change?`; keys.hidden = false; A.toEnd();
        if (!A.dInput.value) A.dInput.blur();
        A.setMode("request"); A.setStatus("waiting for you"); card = { press, keys };
        while (!said) await A.scriptWait(60);
        return said;
      } finally { card = null; box.remove(); A.setMode("normal"); flow("none"); }
    };

    win.addEventListener("keydown", ev => {   /* y and r, as on the page's own card */
      if (!card || card.keys.hidden || ev.ctrlKey || ev.metaKey || ev.altKey || inField(ev.target) || ev.target.isContentEditable || doc.querySelector(".cm-root") || B.dMsgs.querySelector(".tperm")) return;
      if (card.press(ev.key)) { ev.preventDefault(); ev.stopImmediatePropagation(); }
    }, { capture: true, signal: off.signal });
    undo.push(() => { off.abort(); line.remove(); [A, B].forEach(K => { const i = K.afterPlace.indexOf(link); if (i >= 0) K.afterPlace.splice(i, 1); }); });
    H.start = task => round(task, 0);
    H.key = k => A.dMsgs.querySelector(`.mk-judge .tperm-keys:not([hidden]) [data-k="${k}"]`);
    return H;
  };

  /* ---------- 7. search: the Hub's own search bar also finds messages; a result opens its chat at that message ---------- */
  /* [canvas, collection (null: archived), [chat, when, [you, Claude, you, Claude, ...]] ...], newest first as in the Hub */
  const CHATS = [
    ["clerse", "Clerse",
      ["Permission timeouts", "4 min ago", ["Permission requests hang forever if I walk away. Can we make them time out and deny after a while?",
        "Yes. A pending request is a oneshot channel in a map keyed by request id, so a timer around the wait can deny it and clean up the entry.",
        "Make the timeout a setting, and clamp bad values instead of rejecting them.",
        "Two changes: a timeout field in PermissionSettings, clamped to a sane range, and the daemon denies the request when the timer fires.",
        "What happens when my answer comes too late?",
        "It is ignored. The entry is gone from the map by then, so the daemon logs the late answer and nothing runs.",
        "Good. Show the time that is left on the card.",
        "The card counts down now. It reads the deadline from the request, so two windows always show the same number."]],
      ["Socket reconnect", "yesterday", ["The window stays empty after I restart the daemon.",
        "The client never notices that the socket closed. It has to connect again and ask for the whole canvas.",
        "How often should it try?",
        "Right away, then with a growing pause up to two seconds. A short connect timeout keeps one bad try from blocking the next.",
        "Do I lose what I was typing?",
        "No. The draft lives in the window, and only the messages are loaded again."]]],
    ["quickshell-bar", "Desktop",
      ["Wifi widget", "12 min ago", ["The bar freezes for a few seconds when the wifi is gone.",
        "The widget waits for nmcli, and that call has no timeout. I'll run it in the background and give up after one second.",
        "What does it show in the meantime?",
        "The last known network, dimmed. When the call fails it says offline.",
        "Can a click open the list of networks?",
        "Yes. The popup scans only while it is open, so the bar costs nothing the rest of the time."]],
      ["Battery colors", "2 days ago", ["Make the battery red below 15 percent.",
        "Done. It fades from the normal color to red, and it blinks once when it crosses the line.",
        "No blinking please.",
        "Removed. The color alone says it now."]]],
    ["nvim-config", "Desktop",
      ["Format on save", "1 h ago", ["Saving a big Rust file sometimes does nothing for a second, then the format is skipped.",
        "The formatter hits its timeout of 500 ms. For Rust I'd raise it to two seconds and keep the rest as it is.",
        "Can it format after the save instead?",
        "Yes. The file is written at once and formatted in the background, then written again if something changed.",
        "Do that for Rust only.",
        "Done. All other files are still formatted before the save."]]],
    ["dotfiles", "Desktop",
      ["Lock the screen when idle", "3 h ago", ["Lock after five minutes, but not while a video plays.",
        "The idle daemon has a timeout for each step: dim at four minutes, lock at five, screen off at six. A playing video holds all three.",
        "And on battery?",
        "Then each step comes at half the time. A small script swaps the config when the charger is pulled."]],
      ["Same colors everywhere", "Nov 28", ["The terminal and the bar have different colors.",
        "They come from two files. I'll keep one palette and write both files from it.",
        "Does the lock screen use it too?",
        "Now it does. One command rebuilds all three."]]],
    ["qt-rust-bridge", "Learning",
      ["Signals across threads", "yesterday", ["The app crashes when a Rust thread emits a Qt signal.",
        "The signal must be queued to the thread that owns the object. A direct call from another thread is what crashes.",
        "How do I test that?",
        "Start a thread, emit the signal and wait for it in the event loop. Give the wait a timeout, or a lost signal hangs the test."]]],
    ["gitoxide-worktrees", "Learning",
      ["List all worktrees", "Nov 24", ["How do I list the worktrees of a repository?",
        "Each one has a folder in .git/worktrees with a file that points to its path. The library reads them for you.",
        "What if the folder was deleted by hand?",
        "Then the entry is stale. Prune removes it, and nothing else is touched."]]],
    ["advent-of-code", null,
      ["Day 17 is too slow", "Oct 3", ["My search runs for a minute on the real input.",
        "It visits the same state again and again. Remember the ones you have seen, with position and direction as the key.",
        "Now it takes 80 ms!",
        "That is the whole trick: fewer states, not faster code."]]],
  ];
  const escaped = t => t.replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const wordsOf = q => q.toLowerCase().split(/\s+/).filter(Boolean);
  const spots = (text, words) => {   /* where the words stand in the text, as [from, to] without overlaps; null: one of them is missing */
    const low = text.toLowerCase(), all = [];
    for (const w of words) { let i = low.indexOf(w); if (i < 0) return null; for (; i >= 0; i = low.indexOf(w, i + w.length)) all.push([i, i + w.length]); }
    return all.sort((a, b) => a[0] - b[0]).reduce((out, s) => { const l = out[out.length - 1]; if (l && s[0] <= l[1]) l[1] = Math.max(l[1], s[1]); else out.push([...s]); return out; }, []);
  };
  const snippet = (text, at) => {   /* one line: it starts a few words before the first find, which are marked */
    let from = at[0][0] > 34 ? text.indexOf(" ", at[0][0] - 28) + 1 : 0, html = from ? "\u2026 " : "";
    for (const [a, b] of at) { html += escaped(text.slice(from, a)) + `<mark>${escaped(text.slice(a, b))}</mark>`; from = b; }
    return html + escaped(text.slice(from));
  };

  const search = (win, K) => {
    const doc = win.document, M = win.ClerseMenu, C = K.C, ws = doc.querySelector(".pcrumb .ws"), wsName = ws.textContent, opens = M.onOpenThread;
    const off = new win.AbortController(), on = { signal: off.signal, capture: true };
    let root = null, query = "", at = 0, back = null, turn = 0, shut = false, hits = [];
    const field = () => root && root.querySelector(".mk-q"), rows = () => [...root.querySelectorAll(".cm-main .cm-tr")];

    /* the chat on the canvas becomes this one; i: the message to stand at */
    const show = async (canvas, chat, i, words) => {
      const mine = ++turn, [title, when, list] = chat;
      await K.lkScene(false, 1); if (mine !== turn || off.signal.aborted) return;
      K.dMsgs.querySelectorAll(":scope > :is(.bubble, .prose)").forEach(e => e.remove());
      const els = list.map((text, n) => { const el = doc.createElement(n % 2 ? "p" : "div"); el.className = n % 2 ? "prose" : "bubble"; el.textContent = text; if (n % 2 === 0) el.dataset.text = text; K.dMsgs.insertBefore(el, K.dBox); return el; });
      C.setMeta(title, ""); C.status.textContent = when; ws.textContent = canvas;
      C.tidy(true); fit(win.__demo, C.bbox());
      const el = els[i]; if (!el) return;
      const box = K.dMsgs.getBoundingClientRect(), zoom = box.height / K.dMsgs.offsetHeight || 1;
      K.dMsgs.scrollTop += (el.getBoundingClientRect().top - box.top) / zoom - K.dMsgs.clientHeight * .3;
      el.dataset.found = ""; setTimeout(() => { delete el.dataset.found; }, 2600);
      if (win.CSS.highlights) win.CSS.highlights.set("mk-found", new win.Highlight(...(spots(list[i], words) || []).map(([a, b]) => { const r = doc.createRange(); r.setStart(el.firstChild, a); r.setEnd(el.firstChild, b); return r; })));
    };
    const open = async hit => { back = { query, at }; const words = wordsOf(query); await show(hit.canvas, hit.chat, hit.i, words); if (!off.signal.aborted) M.close(); };
    /* a canvas opened by its name shows its newest chat; the others do what the page does */
    M.onOpenThread = name => { const c = CHATS.find(x => x[0] === name); if (c) show(name, c[2], -1, []); else if (opens) opens(name); };

    const paint = () => {
      const list = rows(); at = Math.max(0, Math.min(at, list.length - 1));
      list.forEach((r, i) => r.classList.toggle("cur", i === at));
      root.querySelector(".cm-status .l span").textContent = `${list.length ? at + 1 : 0} of ${list.length}`;
      const r = list[at], inner = root.querySelector(".cm-inner"); if (!r) return;
      const a = r.getBoundingClientRect(), b = inner.getBoundingClientRect();
      if (at === 0) inner.scrollTop = 0; else if (a.bottom > b.bottom) inner.scrollTop += a.bottom - b.bottom + 12; else if (a.top < b.top + 40) inner.scrollTop -= b.top + 40 - a.top;
    };
    /* the page draws the whole Hub again at each change: this adds the messages to what it drew */
    const dress = () => {
      const span = root.querySelector(".cm-search > span"); if (!span) return;   /* Waiting or Settings alone */
      const where = root.querySelector(".cm-navs .cm-nav.cur")?.dataset.id || "recent", input = span.querySelector(".cm-sinput");
      if (!input) { if (where === "recent") span.textContent = "Search all chats"; query = ""; return; }
      /* A text area in the field's place: the page keeps the arrow keys and Enter of an input for itself. The class wt is what makes it let go. */
      const q = make(doc, "textarea", "cm-sinput wt mk-q"); q.rows = 1; q.spellcheck = false; q.placeholder = "Search"; q.setAttribute("aria-label", "Search messages"); q.value = input.value;
      const caret = input.selectionStart; input.replaceWith(q);
      if (!root.querySelector(".cm-scrim, .cm-keys-wrap, .cm-fdlg-wrap")) { q.focus({ preventScroll: true }); q.setSelectionRange(caret, caret); }
      if (q.value !== query) { query = q.value; at = 0; }
      root.querySelectorAll(".cm-main .cm-agx").forEach(e => e.remove());
      const words = wordsOf(query), inner = root.querySelector(".cm-inner"); hits = [];
      if (words.length) {
        const names = rows().length, head = inner.querySelector(".cm-tbl-head");
        inner.querySelector(".cm-th").remove(); inner.querySelector(".cm-empty")?.remove();
        if (names) head.querySelector("span").textContent = "Canvases"; else head.remove();
        if (where === "recent") inner.querySelector(".cm-title").textContent = root.querySelector(".cm-status .l b").textContent = "All chats";
        const groups = CHATS.filter(c => where === "recent" || (where === "archive" ? !c[1] : where === "c:" + c[1])).map(([canvas, coll, ...chats]) => {
          const found = chats.flatMap(chat => chat[2].flatMap((text, i) => { const s = spots(text, words); return s ? [{ canvas, chat, i, text, s }] : []; }));
          if (!found.length) return "";
          return `<div class="cm-gh"><b>${canvas}</b><i>${found.length}</i>${coll ? "" : "<span>archived</span>"}</div>` + found.map(h => `<div class="cm-tr" data-mk-hit="${hits.push(h) - 1}"><div class="mk-who">${h.i % 2 ? "Claude" : "You"}</div><div class="mk-said"><span>${snippet(h.text, h.s)}</span></div><div class="mk-chat"><span>${h.chat[0]}</span></div><div class="mo">${h.chat[1]}</div></div>`).join("");
        }).join("");
        inner.append(make(doc, "div", "mk-found", `<div class="cm-tbl-head"><div class="cm-head"><span>Messages</span><span class="n">${hits.length}</span></div></div>`
          + (groups || '<div class="cm-empty"><div class="m">No messages match</div><div class="s">This mockup has a few sample chats. Try \u201ctimeout\u201d or \u201ccolor\u201d.</div></div>')));
      }
      paint();
    };
    const type = text => { const f = root.querySelector(".cm-sinput"); f.value = text; f.dispatchEvent(new win.Event("input", { bubbles: true })); };
    const drawn = new win.MutationObserver(dress), shown = new win.MutationObserver(list => {
      const r = list.flatMap(m => [...m.addedNodes]).find(n => n.classList?.contains("cm-root")); if (!r) return;
      root = r; drawn.disconnect(); drawn.observe(root, { childList: true }); dress();
      if (!back || !root.querySelector(".cm-search")) return;
      const b = back; back = null; root.querySelector(".cm-search").click(); type(b.query);   /* back from a result: the search stands as it was */
      drawn.takeRecords(); dress(); at = b.at; paint();
    });
    shown.observe(doc.body, { childList: true });

    const enter = () => {
      const r = rows()[at]; if (!r) return;
      if (r.dataset.mkHit) { open(hits[+r.dataset.mkHit]); return; }
      shut = false; const i = at; r.click(); if (!shut) rows()[i]?.click();   /* the page's own row: the first click selects it, the next one opens it */
    };
    const leave = () => { for (let i = 0; i < 3 && root.querySelector(".cm-sinput"); i++) { doc.activeElement.blur(); doc.body.dispatchEvent(new win.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); } };
    const move = d => { at += d; paint(); };
    win.addEventListener("clersemenu:close", () => { shut = true; }, on);
    win.addEventListener("keydown", ev => {
      if (!ev.target.classList?.contains("mk-q")) return;
      ev.stopImmediatePropagation(); if (ev.isComposing || ev.ctrlKey || ev.metaKey || ev.altKey) return;
      const f = { ArrowDown: () => move(1), ArrowUp: () => move(-1), Enter: enter, Escape: leave }[ev.key]; if (f) { ev.preventDefault(); f(); }
    }, on);
    win.addEventListener("mousedown", ev => { if (field() && ev.target.closest(".cm-main")) ev.preventDefault(); }, on);   /* the field keeps the keys */
    win.addEventListener("click", ev => {
      const r = field() && ev.target.closest?.(".cm-main .cm-tr"); if (!r) return;
      at = rows().indexOf(r); if (r.dataset.mkHit) { paint(); open(hits[+r.dataset.mkHit]); }
    }, on);
    undo.push(() => { off.abort(); shown.disconnect(); drawn.disconnect(); M.onOpenThread = opens; M.close(); ws.textContent = wsName; win.CSS.highlights?.delete("mk-found"); });
    return { type, bar: () => root.querySelector(".cm-search"), hits: () => [...root.querySelectorAll("[data-mk-hit]")], move };
  };

  /* ---------- the scenes ---------- */
  const scenes = {
    "cv-terminal": { title: "A terminal beside the chat", async play(x) {
      const K = await x.chat(), T = terminal(x.win, K);
      await x.click(K.C.el.querySelector("#demo-plus"), 350);
      await x.click(T.item, 450);
      fit(x.D, K.C.bbox()); await x.wait(450);
      await x.type(T.input, "cargo test", 45); await x.wait(200);
      T.input.dispatchEvent(new x.win.KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      await x.until(() => T.term.querySelector(".mk-bad .mk-send")); await x.wait(500);
      await x.click(T.term.querySelector(".mk-bad .mk-send"), 600);
      await x.type(K.dInput, "Fix this test."); await x.wait(500);
    } },
    "cv-neovim": { title: "Edit a file in Neovim", async play(x) {
      const K = await x.chat(), N = neovim(x.win, K);
      K.SCRIPTS.mock = async () => { await K.runOneEdit(FILE); await K.sayLine("Done. The timeout now stays between five seconds and one day."); };
      K.runScript("mock"); await x.wait(100); await x.until(() => !K.C.busy);
      const tool = [...K.dMsgs.querySelectorAll(".tedit")].pop(), button = N.offer(tool);
      await x.point(tool.firstChild); button.classList.add("mk-show"); await x.wait(200);
      await x.click(button, 300);
      fit(x.D, K.C.bbox()); await x.wait(400);
      const keys = async (list, ms) => { for (const key of list) { N.input.dispatchEvent(new x.win.KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); await x.wait(ms); } };
      await keys("j", 300); await keys("l".repeat(LIMIT.length), 16); await x.wait(150);
      await keys("xxxxx", 110);
      await keys("i", 300); await keys("3600", 110); await x.wait(150);
      await keys(["Escape"], 250); await keys(":w", 150); await keys(["Enter"], 350);
      await x.point(K.dMsgs.querySelector(".mk-mine .trow")); await x.wait(250);
      N.input.focus({ preventScroll: true });
    } },
    "cv-servers": { title: "Send a crash to the chat", async play(x) {
      const K = await x.chat(), V = servers(x.win, K);
      await x.click(K.C.el.querySelector("#demo-plus"), 350);
      await x.click(V.item, 450);
      fit(x.D, K.C.bbox()); await x.wait(450);
      await x.click(V.go(0), 900);
      await x.click(V.go(1), 0);
      await x.until(() => V.state(1) === "bad"); await x.wait(600);
      await x.click(V.send, 600);
      await x.type(K.dInput, "Why did it crash?"); await x.wait(500);
    } },
    "ag-codex": { title: "Start a chat with Codex", async play(x) {
      const { C: A } = await x.chat({ w: 490, h: 680 }), S = agents(x.win, A), CHS = x.win.__chats;
      /* an Antigravity chat is there already, and at work */
      const G = S.beside(x.D.newChat(), A); G.choose("gemini");
      G.turn = async () => {
        await G.sayLine("It names the setting, but not its limits. I'll check what the built docs say.");
        await G.runCmd({ cmd: "rg -n timeout docs", secs: 9, ok: true, meta: "4 hits", out: ["docs/settings.md:12: timeout: how long a request waits"] });
        const said = await G.runCmd({ cmd: "cargo doc", ask: true, secs: 1.6, ok: true, meta: "built", out: ["Generated target/doc/clerse/index.html"] });
        await G.sayLine(said === "ok" ? "They have the same gap. One line fixes both: 5 seconds to one day." : "Then I go by the README alone: one line, 5 seconds to one day.");
      };
      G.send("Does the README explain the timeout?");
      x.doc.activeElement.blur(); S.fit(A, G.C); await x.wait(900);

      await x.click(x.doc.querySelector("#rl-new"), 450);
      const chat = x.doc.querySelector('.pb-menu [data-k="chat"]'); await x.point(chat); chat.click();
      const N = S.beside(CHS.cur, G.C); S.fit(G.C, N.C); await x.wait(700);
      await x.click(N.C.el.querySelector("#demo-model"), 500);
      await x.click(N.row(0, 1), 700);
      await x.click(N.row(1, 0), 350);
      N.turn = async () => {
        await N.sayLine("I'll put it in a file of its own, then run the tests.");
        await N.runOneEdit(LATE);
        const said = await N.runCmd({ cmd: "cargo test", ask: true, secs: 1.8, ok: true, meta: "6 passed", out: ["running 6 tests", "test a_late_answer_is_ignored ... ok", "test result: ok. 6 passed; 0 failed"] });
        await N.sayLine(said === "ok" ? "All 6 tests pass. A late answer is ignored." : "Then the test is written, but not run yet.");
      };
      await x.type(N.dInput, "Add a test for a late answer."); await x.wait(250);
      await x.click(N.C.el.querySelector("#demo-send"), 700);
      S.fit(A, G.C, N.C);
      await x.until(() => [G, N].every(K => K.dMsgs.querySelector(".tperm"))); await x.wait(400);
      await x.point(N.dMsgs.querySelector('.tperm [data-k="y"]')); await x.wait(300);   /* the answer is the visitor's */
    } },
    "ag-story": { title: "Review a long run", async play(x) {
      const K = await x.chat(), demo = K.C.dk("demo");
      /* the long run is over already */
      demo.fast = true; K.C.dk("send")("Build it, and show the time that is left. Go on until it is done.");
      K.SCRIPTS.mock = () => K.sayLine("Done, in four rounds. A request now times out, the card counts down, and a late answer does nothing.");
      K.runScript("mock"); await x.until(() => demo.phase !== "script"); demo.fast = false;
      K.C.dk('demo.phase = "idle"; win.classList.remove("busy"); paintLogo(dm)');
      const T = story(x.win, K); x.doc.activeElement.blur(); await x.wait(700);
      await x.click(T.row, 450);
      fit(x.D, K.C.bbox()); await x.wait(700);
      await x.click(T.fact(2), 1300);
      await x.click(T.button("fine"), 900);
      await x.click(T.button("fine"), 1100);
      await x.click(T.button("ask"), 500);
      await x.type(K.dInput, "Can you test this?"); await x.wait(500);
    } },
    "ag-delegate": { title: "Give work to another chat", async play(x) {
      const { C } = await x.chat({ w: 560, h: 680 }), S = agents(x.win, C), A = S.of(C);
      /* a Codex chat is there already; it wrote the tests */
      const B = S.beside(x.D.newChat(), C); B.choose("codex");
      const demo = B.C.dk("demo"); demo.fast = true;
      B.turn = () => B.sayLine("Five tests, in tests/timeouts.rs. They all pass.");
      B.send("Write the tests for the timeout."); await x.until(() => demo.phase === "back"); demo.fast = false;
      const H = helpers(x.win, S, A, B);
      x.win.__chats.select(C); x.doc.activeElement.blur(); S.fit(C, B.C); await x.wait(900);
      A.turn = async () => { await A.sayLine("The Codex chat wrote these tests, so it gets this one too."); await H.start("Test a late answer."); };
      await x.type(A.dInput, "Let Codex test a late answer."); await x.wait(250);
      await x.click(C.el.querySelector("#demo-send"), 0);
      await x.until(() => H.key("r"), 20000); await x.wait(500);
      await x.point(H.key("r")); await x.wait(300);   /* the answer is the visitor's */
    } },
    "hub-search": { title: "Find a message in any chat", async play(x) {
      const K = await x.chat(), H = search(x.win, K), hub = x.doc.querySelector("#rl-home");
      await x.click(hub, 700);
      await x.click(H.bar(), 350);
      for (let i = 1; i <= 7; i++) { H.type("timeout".slice(0, i)); await x.wait(110); }
      await x.wait(1000);
      await x.click(H.hits().find(r => /Wifi widget/.test(r.textContent)), 0);
      await x.until(() => !x.doc.querySelector(".cm-root")); await x.wait(2300);
      await x.click(hub, 900);   /* back: the results are still there, for the visitor */
    } },
    "ag-flows": { title: "Run a recipe", async play(x) {
      const K = await x.chat({ w: 1028, h: 360 }), W = workflow(x.win, K);
      await x.click(K.C.el.querySelector("#demo-plus"), 350);
      await x.click(W.item, 500);
      await x.click(W.pick(0), 350);
      await x.click(W.go(), 0);
      await x.until(() => W.state() === "ask"); await x.wait(200);
      await x.point(W.allow()); await x.wait(300);   /* the answer is the visitor's */
    } },
  };

  /* ---------- running them ---------- */
  const clean = win => {
    run++; undot(); putBack();
    undo.splice(0).forEach(f => { try { f(); } catch (e) {} });   /* the page may have thrown the chat away already */
    let doc = null; try { doc = win.document; } catch (e) {}
    if (doc) doc.querySelectorAll('[class*="mk-"]').forEach(e => { if ([...e.classList].some(c => c.startsWith("mk-"))) e.remove(); });
  };
  const styles = win => new Promise(done => {
    const l = win.document.createElement("link"); l.rel = "stylesheet"; l.className = "mk-css"; l.onload = l.onerror = done;
    l.href = new URL("map-mocks.css", document.baseURI).href; win.document.head.append(l);
  });
  const play = scene => async (win, live = () => true) => {
    window.ClerseMapDemos?.stop(win);   /* a real scene may still hold the pointer and the storage keys */
    clean(win);
    const mine = run, D = win.__demo, doc = win.document;
    keep(win);
    try {
      if (doc.querySelector("#clf").dataset.ws !== "filled") doc.querySelector('#wsnav button[data-ws="filled"]').click();
      win.localStorage.removeItem(SECT);   /* the default window layout */
    } catch (e) {}
    try {
      win.ClerseMenu.close(); win.ClerseMenu.resetInbox();
      if (doc.activeElement) doc.activeElement.blur();
      D.run(() => {}); D.reset();
      const x = tools(win, live);
      await styles(win); await x.wait(300);
      const cam = D.dk("cam"), chat = win.__chats.cur.el, gone = new win.MutationObserver(() => { if (!chat.isConnected) clean(win); });   /* the visitor opened another canvas */
      gone.observe(cam, { childList: true }); undo.push(() => gone.disconnect());
      await scene(x);
    } catch (e) {
      if (e !== STOP) throw e;
    } finally {
      if (mine === run) { undot(); putBack(); }
    }
  };
  Object.values(scenes).forEach(s => { s.planned = true; s.play = play(s.play); });

  window.ClerseMapMocks = { scenes, clean };
})();
