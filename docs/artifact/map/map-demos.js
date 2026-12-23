/* Scenes for the feature map. Each one drives the real page (versions/ux/index.html, unedited) in the map's iframe:
   real clicks, typing and drags on its own controls, then it stops and leaves the page to the visitor.
   Two hooks of that page are used, as demo.js does: __demo.dk (canvas helpers) and C.dk (one chat's helpers).
   They only prepare the sample conversation and replace the filler answers with text that fits. */
(() => {
  const STOP = Symbol("scene stopped");
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  let run = 0;          /* bumped by every play and stop: an older scene sees it at its next wait and ends */
  let dot = null;       /* the page's own demo pointer (.lkdot) */
  let hubStart = "";    /* the Hub's sidebar with its counts, before the first scene there */
  const NEW_COLL = "Study";   /* the collection a scene adds */
  let kept = null;      /* saved localStorage values, while a scene runs */

  /* ---------- localStorage: shared with the Clerse screen, so every scene puts it back ---------- */
  const SECT = "ux-clerse-sect", KEYS = ["ux-clerse-view", "ux-clerse-ws", SECT];
  const keep = win => {
    try { const ls = win.localStorage; kept = { ls, vals: KEYS.map(k => [k, ls.getItem(k)]) }; } catch (e) { kept = null; }   /* a sandboxed frame has no storage */
  };
  const putBack = () => {
    if (kept) kept.vals.forEach(([k, v]) => (v === null ? kept.ls.removeItem(k) : kept.ls.setItem(k, v)));
    kept = null;
  };

  /* ---------- one scene's tools ---------- */
  const tools = (win, live) => {
    const doc = win.document, mine = run, D = win.__demo;
    const ok = () => mine === run && live();
    const x = { win, doc, D };
    x.$ = s => doc.querySelector(s);
    x.wait = async ms => { await sleep(ms); if (!ok()) throw STOP; };
    x.until = async (test, ms = 8000) => {
      for (const end = Date.now() + ms; !test(); await x.wait(60)) if (Date.now() > end) throw new Error("map demo: the page did not get there: " + test);
    };
    const fire = (el, type, at, o = {}) => el.dispatchEvent(new win.PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, pointerType: "mouse", clientX: at.x, clientY: at.y, ...o }));
    x.middle = el => { const r = el.getBoundingClientRect(); return { x: r.left + Math.min(r.width / 2, 120), y: r.top + r.height / 2 }; };

    /* the pointer glides to a point (its glide is the page's own CSS) */
    x.point = async at => {
      if (!dot || dot.ownerDocument !== doc || !dot.isConnected) {
        if (dot) dot.remove();
        dot = doc.createElement("div"); dot.className = "lkdot";
        dot.style.left = at.x + 90 + "px"; dot.style.top = at.y + 70 + "px";
        doc.body.append(dot); void dot.offsetWidth;
      }
      dot.style.left = at.x + "px"; dot.style.top = at.y + "px";
      await x.wait(600);
    };
    /* target: an element, or a function that finds it (for lists the page redraws while the pointer is on its way) */
    x.click = async (target, after = 500) => {
      const find = () => (typeof target === "function" ? target() : target);
      await x.point(x.middle(find()));
      const el = find(), at = x.middle(el);
      fire(el, "pointerdown", at, { buttons: 1 }); fire(el, "pointerup", at);
      el.click();
      await x.wait(after);
    };
    x.key = (el, key, o = {}) => el.dispatchEvent(new win.KeyboardEvent("keydown", { key, ...o, bubbles: true, cancelable: true }));
    x.type = async (ta, text, ms = 16) => {
      ta.focus({ preventScroll: true });
      for (const ch of text) { ta.value += ch; ta.dispatchEvent(new win.Event("input", { bubbles: true })); await x.wait(ms); }
    };
    /* Press on `el` at `from`, follow the points ({ x, y, hold: ms to rest there }), let go. A scripted pointer cannot be captured (the browser throws), so
       capture is a no-op on the elements in question while we drag; the events go to `el` anyway. */
    x.drag = async (el, from, points, button = 0, held = {}) =>   /* held: { ctrlKey: true } */ {
      await x.point(from);
      const path = []; for (let e = el; e && e !== doc; e = e.parentElement) path.push(e);
      path.forEach(e => { e.setPointerCapture = () => {}; });
      dot.style.transition = "none";
      let at = from;
      try {
        fire(el, "pointerdown", at, { button, buttons: button ? 4 : 1, ...held });
        for (const to of points) {
          const a = at, n = 45;
          for (let i = 1; i <= n; i++) {
            const k = i / n, e = k * k * (3 - 2 * k);
            at = { x: a.x + (to.x - a.x) * e, y: a.y + (to.y - a.y) * e };
            dot.style.left = at.x + "px"; dot.style.top = at.y + "px";
            fire(el, "pointermove", at, { button: -1, buttons: button ? 4 : 1, ...held });
            await x.wait(16);
          }
          await x.wait(to.hold || 0);
        }
      } finally {   /* also when stopped half way: a drag that never ends would block the page */
        fire(el, "pointerup", at, { button, ...held });
        path.forEach(e => { delete e.setPointerCapture; });
        if (dot) dot.style.transition = "";
      }
      await x.wait(500);
    };

    /* ---------- the sample chat ---------- */
    /* a clean canvas with one chat of n turns; tools: one of its answers read files */
    x.chat = async (withTools, n) => {
      const C = win.__chats.cur;
      const K = C.dk("({ lkScene, SCRIPTS, runScript, sayLine, runCmd, runOneEdit, runEdits, planSet, planStep, send, demo, dMsgs, dInput, main, agCast, lib })");
      await K.lkScene(withTools, n); await x.wait(0);
      K.C = C;
      C.tidy(true);   /* tiles from the start, as in a filled canvas: new windows then join the section */
      x.fit(C); await x.wait(700);
      return K;
    };
    /* the camera glides until the whole chat with its windows is on screen */
    x.fit = (C, above = 40) => { const b = C.bbox(); D.dk("camFit")({ x: b.L - 16, y: b.T - above, w: b.R - b.L + 32, h: b.B - b.T + above + 16 }); };
    /* the page answers a sent message with filler: play this turn in its place */
    x.answer = (K, turn) => { K.SCRIPTS.map = turn; K.runScript("map"); };
    x.idle = K => x.until(() => !K.C.busy, 15000);
    /* write a message, send it, and this turn answers */
    x.ask = async (K, text, turn) => {
      await x.type(K.dInput, text); await x.wait(250);
      await x.click(K.C.el.querySelector("#demo-send"), 0);
      x.answer(K, turn);
    };
    /* a turn that is there already when the scene starts: start() sends it, and it answers without its waits */
    x.made = async (K, start, turn) => {
      K.demo.fast = true;
      start(); x.answer(K, turn);
      await x.until(() => K.demo.phase !== "script");
      K.demo.fast = false;
      K.C.dk('demo.phase = "idle"; win.classList.remove("busy"); paintLogo(dm)');   /* nor the logo's way back, as the page's own sample does */
    };
    /* the last message, or number `i`, with the pointer on it: its buttons show on hover. Returns a finder for them */
    x.hover = async (K, i = -1) => {
      const b = [...K.dMsgs.querySelectorAll(".bubble")].at(i);
      b.scrollIntoView({ block: "center" }); await x.wait(300);
      await x.point(x.middle(b));
      b.dispatchEvent(new x.win.PointerEvent("pointerover", { bubbles: true })); await x.wait(500);
      return { b, button: a => K.dMsgs.querySelector(`.mact [data-a="${a}"]`) };
    };
    /* ask on the side of the chat; done when the answer stands there */
    x.side = async (K, q, text) => {
      await x.click(K.C.el.querySelector("#demo-plus"), 600);
      await x.click(K.C.el.querySelector("#plus-side"), 500);
      const ask = x.$(".cside:not([hidden]) .cside-in");
      await x.type(ask, q); await x.wait(300);
      /* the answer is cut from the page's filler words: swap them for the moment of asking */
      const words = x.D.dk("LOREM"), own = words.splice(0, words.length, ...text.split(" "));
      try { x.key(ask, "Enter"); } finally { words.splice(0, words.length, ...own); }
      await x.until(() => !x.$(".cside .cside-acts").hidden);
      await x.wait(600);
    };

    /* ---------- the Hub ---------- */
    /* open it on all canvases. Its lists outlive a scene, so what an earlier one moved, archived or added is taken back first, with the Hub's own keys */
    x.hub = async () => {
      const M = win.ClerseMenu, nav = id => x.$(`.cm-sidebar [data-act="nav"][data-id="${id}"]`), press = k => x.key(win, k);
      const counts = () => [...doc.querySelectorAll(".cm-sidebar [data-act='nav']")].filter(e => e.dataset.id !== "c:" + NEW_COLL).map(e => e.dataset.id + (e.querySelector(".l + .c")?.textContent || "")).join();
      M.open("home", 1);
      hubStart ||= counts();
      for (let i = 0; i < 60 && counts() !== hubStart && x.$(".cm-toast")?.textContent !== "Nothing to undo"; i++) press("u");
      if (nav("c:" + NEW_COLL)) { nav("c:" + NEW_COLL).click(); press("d"); press("d"); }
      nav("recent").click();   /* whatever list was left open */
      await x.wait(1100);
    };
    x.nav = id => () => x.$(`.cm-sidebar [data-act="nav"][data-id="${id}"]`);
    x.canvas = name => () => [...doc.querySelectorAll(".cm-main .cm-tr")].find(r => r.querySelector(".nm .tx").textContent === name);
    /* drag a row of the Hub onto something: the browser's own drag and drop, unlike the windows on the canvas */
    x.carry = async (from, to) => {
      const data = new win.DataTransfer(), send = (el, type) => { const at = x.middle(el); return el.dispatchEvent(new win.DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data, clientX: at.x, clientY: at.y })); };
      await x.point(x.middle(from()));
      send(from(), "dragstart"); await x.wait(200);
      try {
        await x.point(x.middle(to()));
        send(to(), "dragover"); await x.wait(500);
        send(to(), "drop");
      } finally { send(x.$(".cm-main"), "dragend"); }
      await x.wait(900);
    };

    /* drag by the middle of a small thing, or by the left end of a header */
    x.dragBy = (el, points) => { const r = el.getBoundingClientRect(); return x.drag(el, { x: r.left + Math.min(r.width / 2, 60), y: r.top + r.height / 2 }, points); };
    return x;
  };

  /* ---------- the scenes ---------- */
  const scenes = {
    "cv-cam": { title: "Pan, zoom and move windows", async play(x) {
      await x.D.prefillSimple(); await x.wait(900);
      const play = x.$("#play"), r = play.getBoundingClientRect(), from = { x: r.left + r.width * 0.5, y: r.bottom - 90 };
      await x.drag(play, from, [{ x: from.x - 220, y: from.y - 110 }, { x: from.x + 40, y: from.y - 20 }], 1);   /* the middle button pans */
      const [zoomOut, , zoomIn] = x.doc.querySelectorAll(".pb-zoom button");
      await x.click(zoomIn, 300); await x.click(zoomIn, 700);
      await x.click(zoomOut, 300); await x.click(zoomOut, 500);
      /* a View card pulled out of the section floats on the canvas */
      const card = [...x.doc.querySelectorAll(".tview.insec")].find(v => v.offsetWidth && v.querySelector("textarea")) || x.$(".tview.insec");
      const head = card.querySelector(".tf-head, .vhead"), h = head.getBoundingClientRect(), s = x.$(".psection").getBoundingClientRect();   /* lands under the section, clear of the bottom bar */
      await x.drag(head, { x: h.left + 40, y: h.top + h.height / 2 }, [{ x: s.right - 140, y: s.bottom + 40 }]);
    } },

    "cv-tile": { title: "Move a window to another place", async play(x) {
      await x.D.prefillSimple(); await x.wait(900);
      const chat = x.win.__chats.cur.el.getBoundingClientRect(), views = x.$(".vpanel").getBoundingClientRect();
      /* over the Views first: the box shows the place there, then it glides on to the place under the chat */
      await x.dragBy(x.$(".bwin.insec > .bw-head"), [{ x: views.right - 40, y: views.top + views.height / 2, hold: 500 }, { x: chat.left + chat.width / 2, y: chat.bottom - 40, hold: 700 }]);
      x.fit(x.win.__chats.cur); await x.wait(700);
    } },

    "cv-fold": { title: "Minimise the Views, or fill the screen", async play(x) {
      await x.D.prefillSimple(); await x.wait(900);
      await x.click(x.$(".vpanel .vpmin"), 1100);
      await x.click(x.$(".vsym:not([hidden])"), 900);
      const full = x.$("#win-max");
      await x.click(full, 1700);
      await x.click(full, 900);
    } },

    "cv-focus": { title: "Focus on one chat", async play(x) {
      await x.D.prefillSimple(); await x.wait(900);
      await x.click(x.$(".pb-fbtn"), 2200);
      await x.click(x.$(".pb-focus"), 1000);
    } },

    "br-new": { title: "Branch from a message", async play(x) {
      const K = await x.chat(false, 3);
      const { button } = await x.hover(K, 1);
      await x.click(button("branch"), 900);
      x.fit(K.C); await x.wait(700);
      /* an empty window, the message's text in its box: change it and send */
      const b = K.C.branches.at(-1), box = b.pane.dInput;
      box.value = ""; await x.type(box, "What if each tool had its own timeout?"); await x.wait(250);
      await x.click(b.el.querySelector("#demo-send"), 0);
      b.pane.SCRIPTS.map = () => b.pane.sayLine("Then a small table keyed by tool works: Bash 30 s, Edit 120 s, and anything else uses the default."); b.pane.runScript("map");
      await x.until(() => !b.pane.busy(), 15000); await x.wait(400);
    } },

    "br-fold": { title: "Minimise a branch to its message", async play(x) {
      await x.D.prefillSimple(); await x.wait(900);
      await x.click(x.$(".bwin.insec .bw-fold"), 1300);
      const main = x.$("#win .cwin-msgs");
      await x.click(() => main.querySelector(".batt .ba-x"), 1500);   /* the counter flips to the branch, shown in the chat itself */
      const w = x.$("#win").getBoundingClientRect();
      await x.dragBy(main.querySelector(".batt .ba-n"), [{ x: w.right + 90, y: w.top + w.height * 0.4, hold: 600 }]);   /* the counter, pulled out: the branch has its own window again */
      x.fit(x.win.__chats.cur); await x.wait(600);
    } },

    "br-pull": { title: "Drag a message out", async play(x) {
      const K = await x.chat(false, 2);
      const { b } = await x.hover(K), r = b.getBoundingClientRect(), w = K.C.el.getBoundingClientRect();
      await x.drag(b, { x: r.left + 30, y: r.top + r.height / 2 }, [{ x: w.right + 90, y: w.top + w.height * 0.4, hold: 600 }], 0, { ctrlKey: true });
      x.fit(K.C); await x.wait(700);
    } },

    "bt-ask": { title: "Ask a side question", async play(x) {
      const K = await x.chat(false, 2);
      await x.side(K, "What does clamp do to a bad value?", "It moves the value to the nearest allowed one instead of rejecting it, so a typo can never switch the timeout off");
    } },

    "bt-pin": { title: "Keep a side answer as a note", async play(x) {
      const K = await x.chat(false, 2);
      await x.side(K, "Which file reads the timeout default?", "It is PermissionTimeouts::default in timeouts.rs and the settings loader only overrides it when the key is there");
      await x.click(x.$(".cside #side-view"), 900);
      x.fit(K.C); await x.wait(700);
    } },

    "vw-card": { title: "Files, diffs and notes as cards", async play(x) {
      const K = await x.chat(true, 2);
      x.answer(K, () => K.runOneEdit("crates/clerse-ui/src/views/input.rs"));
      await x.idle(K); await x.wait(300);
      await x.click(K.dMsgs.querySelector(".tgroup .tsum"), 500);   /* the files it read, as a list */
      await x.click(() => x.$(".tpanel .tp-list [data-i]"), 700);
      await x.click(x.$(".tpanel .cside-x"), 300);
      await x.click(K.dMsgs.querySelector(".tedit .trow"), 700);   /* an edit opens its diff */
      await x.click(K.C.el.querySelector("#demo-plus"), 500);
      await x.click(K.C.el.querySelector("#plus-note"), 700);
      const note = [...x.doc.querySelectorAll(".tview textarea")].pop();
      await x.type(note, "Check the late answer case.");
      x.fit(K.C); await x.wait(600);
    } },

    "vw-window": { title: "A second Views window", async play(x) {
      await x.D.prefillSimple(); await x.wait(400);
      const C = x.win.__chats.cur;
      C.dk("dock(branches[0])"); await x.wait(500);   /* the sample's branch, folded away: it leaves room */
      x.fit(C); await x.wait(700);
      await x.click(x.$("#rl-new"), 500);
      await x.click(x.$('.pb-menu [data-k="view"]'), 700);
      x.fit(C); await x.wait(700);
      const shown = () => [...x.doc.querySelectorAll(".vpanel")].filter(w => w.offsetWidth), r = shown()[0].getBoundingClientRect();
      await x.dragBy(x.$(".vptab .tf-t.on"), [{ x: r.right - 25, y: r.top + r.height / 2, hold: 600 }]);   /* the new one opens as a tab: out of the row it has a place of its own */
      await x.wait(500); x.fit(C); await x.wait(700);
      const [first, second] = shown();
      const at = el => { const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; };
      const note = [...x.doc.querySelectorAll(".tview.insec")].find(v => v.querySelector("textarea"));
      await x.dragBy(note.querySelector(".tf-head, .vhead"), [at(first), { ...at(second), hold: 700 }]);
      await x.wait(600);
    } },

    "vw-note": { title: "Write a note, or make one of a reply", async play(x) {
      const K = await x.chat(false, 2);
      await x.click(K.C.el.querySelector("#demo-plus"), 500);
      await x.click(K.C.el.querySelector("#plus-note"), 700);
      await x.type(x.$(".tview.insec textarea"), "Ask how long people really wait."); await x.wait(300);
      x.fit(K.C); await x.wait(700);
      const reply = [...K.dMsgs.querySelectorAll(".prose")].pop(); reply.scrollIntoView({ block: "center" }); await x.wait(300);
      const r = reply.getBoundingClientRect(), v = x.$(".vpanel").getBoundingClientRect();
      await x.drag(reply, { x: r.left + 40, y: r.top + 14 }, [{ x: v.left + v.width / 2, y: v.bottom - 50, hold: 700 }], 0, { ctrlKey: true });
      x.fit(K.C); await x.wait(700);
    } },

    "ch-live": { title: "Watch the answer arrive", async play(x) {
      const K = await x.chat(false, 1);
      await x.ask(K, "What happens when the timer fires?", async () => {
        await K.sayLine("The daemon answers the request itself: it denies it, removes the entry from the map and writes one line to the log.");
        await K.sayLine("Claude then sees a normal denial, so the turn goes on without the tool. If you click Allow a moment too late, nothing happens: the entry is already gone.");
      });
      await x.idle(K); await x.wait(500);
    } },

    "ch-tools": { title: "What Claude read and changed", async play(x) {
      const K = await x.chat(true, 2);
      await x.made(K, () => K.send("Enter should always continue the chat."), async () => {
        await K.runEdits();
        await K.sayLine("Done in three files. Enter always continues now, and the queue has a file of its own.");
      });
      await x.wait(700);
      for (const [line, file] of [[0, 0], [1, 1]]) {   /* what it read, then what it changed */
        await x.click(K.dMsgs.querySelectorAll(".tgroup .tsum")[line], 900);
        await x.click(() => x.doc.querySelectorAll(".tpanel .tp-list [data-i]")[file], 700);
        await x.click(x.$(".tpanel .cside-x"), 300);
      }
      x.fit(K.C); await x.wait(700);
    } },

    "ch-plan": { title: "Follow the plan", async play(x) {
      const K = await x.chat(false, 2);
      const steps = ["Change what Enter does", "Update the composer test", "Run the daemon tests"];
      await x.ask(K, "Enter should always continue the chat.", async () => {
        await K.sayLine("Three steps, one after another.");
        K.planSet(steps);
        for (const i of [0, 1]) { K.planStep(i); await K.runOneEdit(["crates/clerse-ui/src/views/input.rs", "crates/clerse-ui/tests/composer.rs"][i]); K.planStep(i, "done"); }
        K.planStep(2); await K.runCmd("run"); K.planStep(2, "done");
        await K.sayLine("Enter always continues now, and all tests pass.");
      });
      const card = K.C.el.querySelector("#demo-prog");
      await x.until(() => !card.hidden); await x.wait(300);
      await x.click(card.querySelector(".cp-head"), 0);
      await x.idle(K); await x.wait(500);
    } },

    "ch-ask": { title: "Answer a question", async play(x) {
      const K = await x.chat(false, 2);
      await x.ask(K, "The composer test fails. Can you fix it?", K.SCRIPTS.question);   /* the page's own question */
      await x.until(() => x.$(".tq")); await x.wait(1500);
      await x.click(x.$('.tq [data-i="0"]'), 0);
      await x.idle(K); await x.wait(500);
    } },

    "ch-retry": { title: "Try a message again", async play(x) {
      const K = await x.chat(false, 2), { button } = await x.hover(K);
      await x.click(button("retry"), 0);
      x.answer(K, () => K.sayLine("One change is enough: clamp the value where the settings load, and let the timer read it from there."));
      await x.idle(K); await x.wait(400);
      /* the new answer took the place of the old one; u brings the old one back, ctrl + r the new one */
      x.win.document.activeElement?.blur?.();
      x.key(x.doc.body, "u"); await x.wait(1400);
      x.key(x.doc.body, "r", { ctrlKey: true }); await x.wait(900);
    } },

    "perm-card": { title: "Approve a command", async play(x) {
      const K = await x.chat(false, 2);
      await x.ask(K, "Clear the old screenshots.", async () => {
        await K.sayLine("They are all in one folder, so one command does it.");
        await K.runCmd("ask");   /* waits for the card */
        await K.sayLine("Done: 48 old files are gone.");
      });
      await x.until(() => x.$(".tperm")); await x.wait(1800);
      await x.click(x.$('.tperm [data-k="y"]'), 0);
      await x.idle(K); await x.wait(500);
    } },

    "ag-strip": { title: "Watch the subagents", async play(x) {
      const K = await x.chat(false, 2);
      K.agCast(K.main, { stuck: 7 }); await x.wait(1800);   /* one of the three gets stuck while you look at the list */
      await x.click(K.main.ags.chip, 600);
      await x.until(() => K.main.ags.list.some(a => a.s === "stuck")); await x.wait(1300);
      await x.click(() => K.lib.querySelector(".ag-r"), 1400);   /* it is first in the list now */
    } },

    "co-slash": { title: "The composer and its / menu", async play(x) {
      const K = await x.chat(false, 2), ta = K.dInput;
      await x.click(ta, 200);
      await x.type(ta, "/"); await x.wait(900);
      for (let i = 0; i < 4; i++) { x.key(ta, "ArrowDown"); await x.wait(260); }
      await x.type(ta, "mod", 200); await x.wait(700);
      await x.click(x.$(".csug button"), 1600);   /* /model opens the model picker */
      ta.focus({ preventScroll: true }); await x.click(ta, 300);
      await x.type(ta, "/"); await x.wait(500);
    } },

    "co-send": { title: "Send, and write the next one", async play(x) {
      const K = await x.chat(false, 1), asked = () => K.dMsgs.querySelectorAll(".bubble").length;
      await x.ask(K, "Let Enter always continue the chat.", async () => {
        await K.runOneEdit("crates/clerse-ui/src/views/input.rs");
        await K.sayLine("Done. Enter goes on with the chat you are in now, also when a branch is open beside it, and the old switch is gone.");
      });
      await x.type(K.dInput, "Then update the composer test."); await x.wait(250);
      x.key(K.dInput, "Enter");   /* it waits above the text box and goes when the answer ends */
      await x.until(() => asked() === 3, 20000);
      x.answer(K, async () => {
        await K.runOneEdit("crates/clerse-ui/tests/composer.rs");
        await K.sayLine("Updated: it now expects Enter to continue, and it passes.");
      });
      await x.idle(K); await x.wait(500);
    } },

    "co-model": { title: "Pick an account, a model and the effort", async play(x) {
      const K = await x.chat(false, 2), pop = s => () => K.C.el.querySelector("#pop-model " + s), open = K.C.el.querySelector("#demo-model");
      await x.click(open, 1100);
      await x.click(pop('[data-acct="3"]'), 1000);   /* each account has its own models */
      await x.click(pop('[data-acct="1"]'), 1000);
      await x.click(pop('[data-row="0"]'), 1100);    /* the name in the text box changes */
      await x.click(open, 700);
      await x.click(pop('[data-sub="3"]'), 800);
    } },

    "co-files": { title: "Name a file, add a picture", async play(x) {
      const K = await x.chat(false, 2), ta = K.dInput;
      await x.click(ta, 200);
      await x.type(ta, "Does the card fit? See @"); await x.wait(900);
      await x.type(ta, "set", 160); await x.wait(500);
      await x.click(x.$(".csug button"), 700);
      /* a screenshot from the clipboard: one of the map's own pictures */
      const img = new Image(), paper = document.createElement("canvas"); img.src = "pictures/perm-card.webp"; await img.decode();
      paper.width = img.naturalWidth; paper.height = img.naturalHeight; paper.getContext("2d").drawImage(img, 0, 0);
      const blob = await new Promise(r => paper.toBlob(r)), clip = new x.win.DataTransfer(); await x.wait(0);
      clip.items.add(new x.win.File([blob], "permission-card.png", { type: "image/png" }));
      ta.dispatchEvent(new x.win.ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: clip })); await x.wait(900);
    } },

    "co-clear": { title: "Start fresh in the same window", async play(x) {
      const K = await x.chat(false, 2), ta = K.dInput;
      await x.click(ta, 200);
      await x.type(ta, "/cl", 160); await x.wait(800);
      await x.click(x.$(".csug button"), 0);
      await x.until(() => x.$("#win.empty")); await x.wait(1200);
    } },

    "hub-collections": { title: "A new collection", async play(x) {
      await x.hub();
      await x.click(x.$('.cm-sidebar [data-act="addcoll"]'), 500);
      const name = x.$(".cm-cinput");
      await x.type(name, NEW_COLL, 90); await x.wait(300);
      x.key(name, "Enter"); await x.wait(700);
      await x.carry(x.canvas("linalg-notes"), x.nav("c:" + NEW_COLL));
      await x.click(x.nav("c:" + NEW_COLL), 900);
    } },

    "hub-mark": { title: "Move a few canvases together", async play(x) {
      await x.hub();
      await x.click(x.canvas("nvim-config"), 500);
      for (const k of [" ", " ", "j", "j", "j", " "]) { x.key(x.win, k); await x.wait(320); }   /* space marks and goes one down */
      await x.wait(500);
      await x.carry(x.canvas("nvim-config"), x.nav("c:Learning"));   /* one of them takes the others along */
      await x.click(x.nav("c:Learning"), 900);
    } },

    "hub-archive": { title: "Put a canvas away", async play(x) {
      await x.hub();
      await x.click(x.canvas("linalg-notes"), 700);
      x.key(x.win, "d"); await x.wait(200); x.key(x.win, "d"); await x.wait(1300);
      await x.click(x.nav("archive"), 1200);
    } },

    "hub-list": { title: "Canvases and collections", async play(x) {
      await x.hub();
      for (let i = 0; i < 3; i++) { x.key(x.win, "j"); await x.wait(450); }
      await x.click(x.$('.cm-sidebar [data-id="c:Desktop"]'), 1700);
      await x.click(x.$('.cm-sidebar [data-id="c:Clerse"]'), 800);
    } },

    "hub-waiting": { title: "Everything that waits for you", async play(x) {
      const K = await x.chat(false, 2);
      /* the chat asks what the first entry of the sample list says, and you are in another chat */
      x.answer(K, async () => {
        await K.sayLine("Next, clippy on the daemon.");
        const said = await K.runCmd({ cmd: "cargo clippy -p clerse-daemon -- -D warnings", ask: true, secs: 1.4, ok: true, meta: "no warnings", out: ["    Finished `dev` profile target(s) in 1.32s"] });
        await K.sayLine(said === "ok" ? "Clippy is clean." : "Then I'll leave clippy out.");
      });
      await x.until(() => x.$(".tperm"));
      x.D.newChat(); x.doc.activeElement.blur(); await x.wait(700);
      await x.click(x.$("#rl-inbox"), 1100);
      const row = i => () => x.doc.querySelectorAll(".wt .wr")[i];
      await x.click(() => row(2)().querySelector(".wr-l"), 1000);
      await x.click(() => row(0)().querySelector(".wr-l"), 900);
      await x.click(() => row(0)().querySelector('[data-k="Enter"]'), 1000);
    } },

    "perm-modes": { title: "Permission modes", async play(x) {
      const K = await x.chat(false, 2), pill = K.C.el.querySelector(".pmode");
      await x.wait(500);
      for (let i = 0; i < 2; i++) await x.click(pill, 1600);   /* auto, bypass and back to auto */
    } },

    "set-usage": { title: "Usage and cost", async play(x) {
      x.win.ClerseMenu.open("settings", 0); await x.wait(700);
      await x.click(x.$('.cm-sheet [data-act="snav"][data-i="2"]'), 1900);
      await x.click(x.$('.cm-sheet [data-act="snav"][data-i="3"]'), 1400);
      const by = i => () => x.$(`.cm-sheet [data-act="cby"][data-i="${i}"]`);
      by(0)().scrollIntoView({ block: "center", behavior: "smooth" }); await x.wait(800);
      await x.click(by(2), 1200);   /* where it went: by model, then by canvas again */
      await x.click(by(0), 500);
    } },
  };

  /* ---------- running them ---------- */
  const undot = () => { if (dot) dot.remove(); dot = null; };
  const clean = win => {   /* the same start for every scene: no menu, no pointer, one empty chat */
    const M = win.ClerseMenu;
    undot(); M.close(); M.resetInbox();
    if (win.document.activeElement) win.document.activeElement.blur();
    win.__demo.run(() => {});   /* stops a demo of the page itself, should one run */
    win.__demo.reset();
  };
  const play = scene => async (win, live = () => true) => {
    run++; putBack();
    const mine = run;
    keep(win);
    try {
      if (win.document.querySelector("#clf").dataset.ws !== "filled") win.document.querySelector('#wsnav button[data-ws="filled"]').click();   /* the visitor opened the demo canvas from the Hub */
      win.localStorage.removeItem(SECT);   /* the default window layout, not one the visitor saved on the Clerse screen */
    } catch (e) {}
    try {
      clean(win);
      const x = tools(win, live);
      await x.wait(300);   /* the menu's fade */
      await scene(x);
    } catch (e) {
      if (e !== STOP) throw e;
    } finally {
      if (mine === run) { undot(); putBack(); }   /* a newer scene has already done this and owns both now */
    }
  };
  Object.values(scenes).forEach(s => { s.play = play(s.play); });

  const prepare = async win => {
    const doc = win.document;
    for (let i = 0; i < 100 && !(win.__demo && win.__chats && win.ClerseMenu && doc.body.dataset.tab); i++) await sleep(50);
    run++; putBack(); keep(win);
    try {
      if (doc.body.dataset.tab !== "play") { doc.querySelector('.tabs button[data-tab="play"]').click(); await sleep(60); }
      if (doc.querySelector("#clf").dataset.ws !== "filled") doc.querySelector('#wsnav button[data-ws="filled"]').click();
      win.__setFs(true);
      doc.querySelectorAll(".pfs").forEach(e => { e.style.display = "none"; });   /* the preview's fullscreen button is not part of the app */
      const splash = doc.querySelector("#wsplash");
      for (let i = 0; i < 100 && !splash.hidden; i++) { win.dispatchEvent(new win.PointerEvent("pointerdown")); await sleep(100); }   /* a press skips it */
      win.dispatchEvent(new win.PointerEvent("pointerup"));   /* or the page thinks a button is still held */
      win.ClerseMenu.close(); await sleep(200);
    } finally { putBack(); }
  };
  const stop = win => { run++; undot(); putBack(); if (win && win.__demo) win.__demo.run(() => {}); };

  window.ClerseMapDemos = { page: "../versions/ux/index.html", size: { w: 1280, h: 800 }, prepare, scenes, stop };
})();
