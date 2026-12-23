#!/usr/bin/env node
/* Regression check for docs/artifact/versions/ux/index.html (the UX preview). Asserts the bugs fixed so far stay fixed,
   at three window sizes, with a clean console.

   Run:  (cd docs/artifact && python3 -m http.server 8766 &)   then   node dev/scripts/test/ux-check.js
   Env:  UX_URL (default http://localhost:8766/versions/ux/index.html), PLAYWRIGHT_CORE, CHROME (paths; defaults below).
   Exit code 0 = all pass. Add a check here whenever a UX bug is fixed. */
const HOME = process.env.HOME;
const { chromium } = require(process.env.PLAYWRIGHT_CORE || HOME + "/.npm/_npx/e41f203b7505f1fb/node_modules/playwright-core");
const EXE = process.env.CHROME || HOME + "/.cache/ms-playwright/chromium_headless_shell-1259/chrome-headless-shell-linux64/chrome-headless-shell";
const URL = process.env.UX_URL || "http://localhost:8766/versions/ux/index.html";
const SIZES = (process.env.UX_SIZES || "1600x1000,1366x768,1920x1080").split(",").map(s => s.split("x").map(Number));   /* UX_SIZES=1920x1080 runs one size */

/* Runs in the page. Returns [{ name, ok, got }]. Lengths are world px (screen px / zoom). */
const inPage = async (size) => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: got === undefined ? "" : String(got) });
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const R = e => e.getBoundingClientRect(), cs = (e, p) => getComputedStyle(e, p);
  const C = window.__chats.cur, S = C.sect, sec = document.querySelector(".psection");
  const zoom = R(sec).width / sec.offsetWidth, near = (a, b, t = 1.5) => Math.abs(a - b) <= t;
  const cards = () => [...document.querySelectorAll(".tview.insec")].filter(v => v.style.display !== "none" && !v.classList.contains("wmin"));
  const vis = b => b.offsetWidth > 0 && cs(b).display !== "none";

  /* 0. as loaded, before anything re-tiles: every tile sits inside the section frame (a branch tile once landed 27px low: a nudge glide kept adding to its tiled spot) */
  { const f = R(sec), outside = [...document.querySelectorAll(".cwin.insec, .tview.insec, .vpanel")].filter(e => e.offsetWidth && cs(e).visibility !== "hidden").filter(e => { const r = R(e); return r.left < f.left - 1 || r.right > f.right + 1 || r.bottom > f.bottom + 1 || r.top < f.top - 1; }).map(e => e.className.split(" ").slice(0, 2).join("."));
    add("tiles: all inside the section frame", outside.length === 0, outside); }

  /* E6. no right-side branch ring, no branch handle beside a reply, no f key: branching is the action-row button only */
  { const right = [...document.querySelectorAll('.rzone[data-side="r"], .radial[data-side="r"], .bhandle')].filter(e => cs(e).display !== "none").length, left = document.querySelectorAll('.rzone[data-side="l"]').length;
    add("right-side branch ring and branch handle are gone; the left ring stays", right === 0 && left > 0, [right, left]);
    const n0 = C.branches.length, p = C.msgs.querySelector(".prose"); p.dispatchEvent(new PointerEvent("pointerover", { bubbles: true })); await sleep(60);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "f", bubbles: true })); await sleep(200);
    add("the f key makes no branch", C.branches.length === n0, [n0, C.branches.length]); }

  /* 1. Views cards: one border colour, also after a card is clicked (no lit selected card) */
  const cols = () => [...new Set(cards().map(v => cs(v.querySelector(".tp-body")).borderTopColor))];
  add("cards: one border colour", cols().length === 1, cols());
  /* the chat is selected: its cards' headers are lit; a click on a card selects its Views window instead, and the headers go grey (owner 2026-12-21) */
  const heads = () => cards().map(v => cs(v.querySelector(".tf-t.on")).backgroundColor), winLit = () => document.querySelector(".vpanel").classList.contains("sel");
  add("chat selected: every card's header is quiet brick #5A3029, the Views window is not selected", heads().every(c => c === "rgb(90, 48, 41)") && !winLit(), [heads(), winLit()]);
  cards()[0].querySelector(".tp-body").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })); await sleep(120);
  add("cards: no lit selected card", cols().length === 1, cols());
  await sleep(400);   /* the header's colour fades */
  add("a card clicked: its Views window is selected", winLit(), winLit());

  /* 2. the box's top border runs under the file header */
  for (const [i, v] of cards().entries()) {
    const t = v.querySelector(".tf-t.on"), hd = v.querySelector(".tf-head"), body = v.querySelector(".tp-body"), af = cs(hd, "::after");
    add(`card ${i}: header tab top -2px`, cs(t).top === "-2px", cs(t).top);
    add(`card ${i}: seam line over the header edge`, af.height === "2px" && af.zIndex === "9" && af.right === "12px", [af.height, af.zIndex, af.right]);
    add(`card ${i}: body starts at the header's bottom`, near(R(body).top, R(hd).bottom, 2.5 * zoom), (R(body).top - R(hd).bottom).toFixed(1));
    add(`card ${i}: no dead strip above the header`, near(R(t).top, R(v).top, 2.5 * zoom), ((R(t).top - R(v).top) / zoom).toFixed(1));
    /* 3. short grey header that ends before the first button */
    add(`card ${i}: header 28px`, near(t.offsetHeight, 28, 0.6), t.offsetHeight);
    add(`card ${i}: header grey #262422, its window is selected`, cs(t).backgroundColor === "rgb(38, 36, 34)", cs(t).backgroundColor);
    const curve = t.querySelector(".tf-curve"), tail = Math.max(R(t).right, curve ? R(curve).right : 0);
    const btns = [...v.querySelectorAll(".vctl button")].filter(vis), gap = (Math.min(...btns.map(b => R(b).left)) - tail) / zoom;
    add(`card ${i}: tail ends ~16px before the first button`, gap >= 14 && gap <= 40, gap.toFixed(1));
    add(`card ${i}: buttons are chain and minimise only`, btns.map(b => b.className).join() === "tv-link,tv-min", btns.map(b => b.className));
    /* 5. scroll does not chain to the chat behind */
    add(`card ${i}: overscroll contained`, cs(body).overscrollBehaviorY === "contain", cs(body).overscrollBehaviorY);
    /* 4. chain button: clickable, does nothing, hover keeps the chain icon */
    const link = v.querySelector(".tv-link"), before = link.getAttribute("aria-pressed"); link.click(); await sleep(60);
    add(`card ${i}: chain click changes nothing`, link.getAttribute("aria-pressed") === before, link.getAttribute("aria-pressed"));
    link.classList.add("hov"); const shown = [...link.querySelectorAll("svg")].filter(s => cs(s).display !== "none"); link.classList.remove("hov");
    add(`card ${i}: chain hover keeps the chain icon`, shown.length === 1 && !shown[0].classList.contains("ul") && R(shown[0]).width > 6, shown.map(s => s.getAttribute("class") || "chain"));
  }
  /* scrolled text stays under the seam line: the body clips its own content */
  { const body = cards().map(v => v.querySelector(".tp-body")).find(Boolean), filler = document.createElement("div");
    filler.style.cssText = "height:3000px;flex:none"; if (body) body.append(filler);
    if (body && body.scrollHeight > body.clientHeight + 4) { body.scrollTop = 60; await sleep(80); add("scrolled card: content clipped inside the box", /auto|scroll|hidden/.test(cs(body).overflowY) && body.scrollTop > 0, cs(body).overflowY + " " + body.scrollTop); body.scrollTop = 0; }
    else add("scrolled card: content clipped inside the box", false, body ? "a card with 3000px of content does not overflow" : "no card on screen");
    filler.remove(); }

  /* 6. the Views window's buttons: add, minimise (to a round symbol at the section's top right), close. A section itself does not fold (owner 2026-12-21) */
  const vpmin = document.querySelector(".vpanel .vpmin"), vpx = document.querySelector(".vpanel .vpx"), sym = () => document.querySelector(".psection .vsym:not([hidden])"), vptab = document.querySelector(".vpanel .vptab");
  const minR = Math.max(...cards().map(v => R(v.querySelector(".tv-min")).right));
  add("Views close button over the cards' minimise", near(R(vpx).right, minR, 2), (R(vpx).right - minR).toFixed(1));
  { const vpadd = document.querySelector(".vpanel .vpadd"), tailEnd = R(vptab.querySelector(".ctab-bg")).right - 10 * zoom, gap = (R(vpadd).left - tailEnd) / zoom, seat = (R(vpmin).left - R(vpadd).right) / zoom;
    /* the Views window's + sits between the tab and the minimise button since 317d1ec0 (2026-12-19): the tail ends ~16px before the +, which sits 4px left of the minimise button */
    add("Views tab tail ends ~16px before its first button (the +), which sits just left of the minimise button", gap >= 14 && gap <= 40 && seat >= 0 && seat <= 8, [gap.toFixed(1), seat.toFixed(1)]); }
  add("the section has no fold button, no window is minimised yet", !document.querySelector(".psection .smin") && !sym(), !!sym());
  const snap = () => JSON.stringify([...document.querySelectorAll(".psection, .cwin, .tview.insec, .vpanel")].map(e => [e.style.left, e.style.top, e.style.width, e.style.height]));
  /* folds and reflows glide: wait until nothing moves any more (frames can run slow under load, so no fixed wait) */
  const live = () => snap() + [...document.querySelectorAll(".tview, .cwin, .vpanel")].map(e => e.style.clipPath + (e.classList.contains("anim") ? "a" : "")).join() + document.querySelector(".vpanel").hidden;
  const settle = async () => { await sleep(350); for (let i = 0, same = 0, last = ""; i < 40 && same < 3; i++) { const now = live(); same = now === last ? same + 1 : 0; last = now; await sleep(120); } };
  { const a = snap(), w0 = sec.offsetWidth; vpmin.click(); await settle(); const gone = cs(document.querySelector(".vpanel")).visibility === "hidden" && cards().length === 0, y = sym();
    add("minimise hides the Views window and its cards, the section keeps its width", gone && sec.offsetWidth === w0, [gone, w0, sec.offsetWidth]);
    add("one round symbol above the frame, top right", !!y && document.querySelectorAll(".psection .vsym:not([hidden])").length === 1 && R(y).bottom <= R(sec).top + 2 && R(sec).right - R(y).right < 40 * zoom && R(y).right <= R(sec).right, y && [(R(sec).top - R(y).bottom).toFixed(1), (R(sec).right - R(y).right).toFixed(1)]);
    y.click(); await settle(); add("a click on the symbol restores the layout exactly", snap() === a && !sym(), snap() === a ? "same" : "differs"); }

  /* A5. folds glide: between the click and the end state there are in-between frames (no snap), and nothing stays clipped afterwards */
  { const el = document.querySelector("#win"), seen = async click => { const w0 = el.offsetWidth, ws = []; let on = true; const tick = () => { ws.push(el.offsetWidth); if (on) requestAnimationFrame(tick); }; click(); requestAnimationFrame(tick); await settle(); on = false; const w1 = el.offsetWidth; return { w0, w1, mid: ws.filter(w => w > Math.min(w0, w1) + 2 && w < Math.max(w0, w1) - 2).length }; };
    const a = await seen(() => vpmin.click()), b = await seen(() => sym().click());
    add("minimise and bring back glide: the chat widens and narrows (in-between frames)", a.mid >= 2 && b.mid >= 2 && a.w1 > a.w0 && b.w1 === a.w0, [a, b]);
    const clipped = [...document.querySelectorAll(".tview, .cwin, .vpanel")].filter(e => e.style.clipPath).length;
    add("after a glide nothing stays clipped", clipped === 0, clipped); }

  /* A2, reversed 2026-12-18 (batch 3): a minimised card disappears from the Views window with no stub; the Views list (left radial, key a) still lists it and brings it back */
  { const a = snap(), all = cards(), n = all.length, panel = document.querySelector(".vpanel"), shown = () => cards().filter(v => cs(v).visibility !== "hidden"), tab = () => panel.querySelector(".vptab span").textContent;
    const fills = () => { const p = R(panel), area = shown().reduce((s, v) => s + R(v).width * R(v).height, 0); return area / (p.width * p.height); };   /* the cards left take the room the minimised one had */
    all[0].querySelector(".tv-min").click(); await settle();
    add("minimise: the card is gone, no stub, the rest fill the window", cs(all[0]).visibility === "hidden" && shown().length === n - 1 && document.querySelectorAll(".vstub").length === 0 && tab().endsWith(" · " + (n - 1)) && fills() > 0.8, [shown().length, document.querySelectorAll(".vstub").length, tab(), fills().toFixed(2)]);
    const listBtn = document.querySelector('.radial[data-side="l"] .rbtn[data-k="art"]');   /* the left radial's Views button (the main chat's ring is the first) */
    listBtn.click(); await sleep(300);
    const rows = st => [...document.querySelectorAll(".vlib .vl-r")].filter(r => r.dataset.s === st);
    add("minimise: the Views list still lists it, as minimised", !document.querySelector(".vlib").hidden && rows("minimised").length === 1 && rows("open").length === n - 1, [rows("minimised").length, rows("open").length]);
    for (const v of all.slice(1)) { v.querySelector(".tv-min").click(); await settle(); }   /* one at a time, as a person would */
    add("minimise all: the Views window goes away", (panel.hidden || panel.offsetWidth === 0) && shown().length === 0 && rows("minimised").length === n, [panel.hidden, shown().length, rows("minimised").length]);
    for (let k = 0; k < n; k++) { const r = rows("minimised")[0]; if (!r) break; r.click(); await settle(); }
    add("the Views list brings every View back", rows("minimised").length === 0 && shown().length === n && !panel.hidden && tab().endsWith(" · " + n), [rows("minimised").length, shown().length, tab()]);
    listBtn.click(); await settle();
    add("restore: every View open again in its tile", JSON.parse(snap()).length === JSON.parse(a).length && cards().every(v => v.offsetHeight > 100), cards().map(v => v.offsetHeight)); }

  /* 7. start size */
  /* batch 2 (decision 3): an open branch is a chat tile in the row beside the chat, so the 52% is the chat against the chat plus the Views column */
  { const pw = document.querySelector(".vpanel").offsetWidth, fx = C.el.offsetWidth / (C.el.offsetWidth + 14 + pw), R = e => e.getBoundingClientRect(), open = C.branches.filter(b => cs(b.el).display !== "none");
    add("start: chat ~52% of chat + Views column", fx > 0.46 && fx < 0.56, fx.toFixed(3));
    const row = open.every(b => Math.abs(R(b.el).bottom - R(C.el).bottom) < 2 && R(b.el).left > R(C.el).right && R(b.el).right < R(document.querySelector(".vpanel")).left && Math.abs(b.el.offsetWidth - C.el.offsetWidth) <= 2);
    add("open branches are chat tiles in the row: between the chat and the Views window, same width and bottom", open.length > 0 && row, open.map(b => [b.el.offsetWidth, C.el.offsetWidth]));
    { const n = document.querySelectorAll(".psection .sgut.st").length, want = C.sect.splits.length, leaves = n => !n ? 0 : n.k ? 1 : leaves(n.a) + leaves(n.b), tl = leaves(C.sect.tree), vl = C.vwins.reduce((n, W) => n + leaves(W.tree), 0);   /* 2026-12-16: tiles and cards sit in split trees; n leaves = n - 1 splits, each with one gutter to drag */
      add("every split has its gutter: tiles right of the chat and the cards in the Views window", n === want && want === Math.max(0, tl - 1) + Math.max(0, vl - 1) && tl === open.length + 1 && vl === cards().length, [n, want, tl, vl]); } }
  if (size === "1600x1000") {
    const cut = cards().map(v => v.querySelector(".tf-t.on > span")).filter(s => s.scrollWidth > s.clientWidth + 1).map(s => s.textContent.trim());
    add("start: card titles not truncated", cut.length === 0, cut);
  }
  return out;
};

/* A4. the section layout survives a reload: gutter ratio, section size, a minimised Views window. Runs in Node: it reloads the page. */
/* UX_TRACE=1 prints where the section is on screen while the page loads (for chasing a camera that ends up off after a reload). */
const trace = async (page, tag) => { if (!process.env.UX_TRACE) return; console.log("   trace", tag, await page.evaluate(() => { const s = document.querySelector(".psection"), C = window.__chats && window.__chats.cur; if (!s || !C || !C.sect) return "no section"; const r = s.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right), "z", (C.el.getBoundingClientRect().width / C.el.offsetWidth).toFixed(3), "tab", document.body.dataset.tab, "nb", C.sect.nb, "branches", C.branches.length, "hover", [...document.querySelectorAll(":hover")].pop()?.className].join(" "); }).catch(e => "err " + e.message.split("\n")[0])); };
const toCanvas = async page => { for (let i = 0; i < 6; i++) { await page.waitForTimeout(1000); await trace(page, "load+" + (i + 1) + "s"); } await page.locator(".cm-tr.cur").click(); /* the "demo" row: the Hub's cursor starts on it */ await trace(page, "clicked"); await page.waitForTimeout(750); await trace(page, "+750"); await page.waitForTimeout(750); await trace(page, "+1500"); };
const sect = page => page.evaluate(() => { const S = window.__chats.cur.sect; return { fx: +S.fx.toFixed(4), w: Math.round(S.w), h: Math.round(S.h), min: window.__chats.cur.vwins.some(W => W.min), hs: S.hs.map(Math.round).join() }; });
const persist = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const rest = async sel => { for (let i = 0, last = ""; i < 30; i++) { const now = JSON.stringify(await page.locator(sel).first().boundingBox()); if (now === last) return; last = now; await page.waitForTimeout(150); } };   /* the handle has stopped moving (camera and glides at rest) */
  const tops = [];   /* what the pointer is over at each press (reported if a drag does nothing) */
  const drag = async (sel, dx, dy) => { await rest(sel); const b = await page.locator(sel).first().boundingBox(); tops.push(await page.evaluate(([x, y]) => document.elementsFromPoint(x, y).slice(0, 2).map(e => e.tagName + "." + (e.className.baseVal ?? e.className)).join(" < "), [b.x + Math.min(b.width / 2, 30), b.y + Math.min(b.height / 2, 30)]) + " @" + [b.x, b.y, b.width, b.height].map(Math.round).join() + " " + await page.evaluate(() => { const C = window.__chats.cur, S = C.sect, r = document.querySelector(".psection").getBoundingClientRect(); return ["scr", Math.round(r.left), "world", Math.round(S.x), Math.round(S.w), "nb", S.nb, "z", (C.el.getBoundingClientRect().width / C.el.offsetWidth).toFixed(3), "branches", C.branches.length, "scrolled", [...document.querySelectorAll("*")].filter(e => e.scrollLeft && !e.closest(".cwin, .tview")).map(e => (e.className || e.tagName) + ":" + e.scrollLeft).join("|")].join(" "); })); const x = b.x + Math.min(b.width / 2, 30), y = b.y + Math.min(b.height / 2, 30);   /* near the top/left end: the chat's scroll thumb floats over the gutter's middle */ await page.mouse.move(x, y); await page.mouse.down(); await page.mouse.move(x + dx / 2, y + dy / 2); await page.mouse.move(x + dx, y + dy); await page.mouse.up(); await page.waitForTimeout(300); };
  const s0 = await sect(page);
  await drag(".psection .sgut.v:not(.st)", 50, 0); await drag(".psection .shd.s", 0, 30); await drag(".psection .shd.e", 40, 0);   /* batch 2: the column is one window, so the height changes by the bottom edge, not a gutter between tiles */
  const s1 = await sect(page); add("gutters and edge drag change the layout", s1.fx !== s0.fx && s1.w !== s0.w && s1.hs !== s0.hs, [s0, s1, tops, await page.evaluate(() => window.__camLog || "set UX_TRACE=1 for the camera log")]);
  await page.reload(); await toCanvas(page);
  const s2 = await sect(page); add("reload keeps size and gutter ratios", s2.fx === s1.fx && s2.w === s1.w && s2.h === s1.h && s2.hs === s1.hs, [s1, s2]);
  await page.click(".vpanel .vpmin"); await page.waitForTimeout(1600); await page.reload(); await toCanvas(page);
  const s3 = await sect(page); add("reload keeps the Views window minimised, the section with its width", s3.min && s3.w === s1.w && await page.locator(".vsym:not([hidden])").count() === 1, [s1, s3]);
  await page.click(".vsym:not([hidden])"); await page.waitForTimeout(1600);
  const s5 = await sect(page); add("bringing it back after the reload restores the saved layout", !s5.min && s5.fx === s1.fx && s5.w === s1.w && s5.h === s1.h && s5.hs === s1.hs, [s1, s5]);
  { const b = await page.locator(".psection .sgut.v:not(.st)").first().boundingBox(); await page.mouse.dblclick(b.x + b.width / 2, b.y + 30); await page.waitForTimeout(1600); }
  const s6 = await sect(page); add("double-click on a gutter puts the default layout back", s6.fx === s0.fx && s6.w === s0.w && s6.h === s0.h && s6.hs === s0.hs, [s0, s6]);
  await page.reload(); await toCanvas(page);
  const s7 = await sect(page); add("the default layout is what a reload then shows", s7.fx === s0.fx && s7.w === s0.w && s7.hs === s0.hs, [s0, s7]);
  return out;
};

/* B. drag and drop with the real mouse: reorder cards, pull one out (loose), drop it back in; the chat is the section's anchor. */
const dnd = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const slow = async (x0, y0, x1, y1, n = 8) => { for (let k = 1; k <= n; k++) { await page.mouse.move(x0 + (x1 - x0) * k / n, y0 + (y1 - y0) * k / n); await page.waitForTimeout(25); } };
  const still = async () => { await page.waitForTimeout(600); for (let i = 0, same = 0, last = ""; i < 60 && same < 6; i++) {   /* at rest = layout and camera unchanged for 6 samples (~0.75s): the headless page can freeze ~0.5s mid camera fit after a new tile */ const now = await page.evaluate(() => [...document.querySelectorAll(".tview, .cwin, .psection")].map(e => e.style.cssText).join()); same = now === last ? same + 1 : 0; last = now; await page.waitForTimeout(120); } };
  const st = () => page.evaluate(() => { const R = e => e.getBoundingClientRect(), p = R(document.querySelector(".vpanel")), C = window.__chats.cur, sec = R(document.querySelector(".psection")), w = R(C.el);
    const tiled = [...document.querySelectorAll(".tview.insec")].filter(v => getComputedStyle(v).visibility !== "hidden").map(v => ({ n: v.getAttribute("aria-label"), r: R(v) })).sort((a, b) => a.r.top - b.r.top || a.r.left - b.r.left);
    return { order: tiled.map(t => t.n), dom: [...document.querySelectorAll(".tview.insec")].map(v => v.getAttribute("aria-label")), at: Object.fromEntries(tiled.map(t => [t.n, [t.r.left, t.r.top, t.r.right, t.r.bottom].map(Math.round)])), inside: tiled.every(t => t.r.left >= p.left && t.r.right <= p.right + 1 && t.r.top >= p.top && t.r.bottom <= p.bottom + 1), loose: [...document.querySelectorAll(".tview:not(.insec)")].filter(v => v.offsetWidth).length,
      mark: (() => { const m = document.querySelector(".bmark"), r = R(m); return getComputedStyle(m).display !== "none" && r.width > 30 && r.height > 30 && r.left >= p.left - 1 && r.right <= p.right + 1; })(), bar: !document.querySelector(".vmark").hidden, tab: document.querySelector(".vptab span").textContent, chatDx: Math.round(w.left - sec.left), chatDy: Math.round(w.top - sec.top), secX: Math.round(sec.left), secY: Math.round(sec.top), dragging: document.querySelectorAll(".cdrag, .dragging").length }; });
  const head = async i => { const b = await page.locator(".tview.insec .tf-head").nth(i).boundingBox(); return { x: b.x + 40, y: b.y + b.height / 2 }; };
  const s0 = await st();
  /* reorder: card 0 onto the right half of card 1 */
  { const a = await head(0), b = await page.locator(".tview.insec").nth(1).boundingBox(); await page.mouse.move(a.x, a.y); await page.mouse.down(); await slow(a.x, a.y, b.x + b.width * 0.8, b.y + b.height * 0.4);
    const mid = await st(); await page.mouse.up(); await still(); const s1 = await st();
    add("card drag shows the landing box inside the Views window (no bar)", mid.mark && !mid.bar && mid.dragging > 0, mid);
    const A = s1.at[s0.dom[0]], B = s1.at[s0.dom[1]];   /* 2026-12-18: whatever the grid, the dragged card lands directly right of the card it was dropped on (same row, 8px gutter) */
    add("card drop moves the card: it lands directly right of its target, all tiled inside the window", !!A && !!B && Math.abs(A[1] - B[1]) <= 2 && Math.abs(A[3] - B[3]) <= 2 && A[0] >= B[2] && A[0] - B[2] < 24 && JSON.stringify(s1.at) !== JSON.stringify(s0.at) && s1.order.length === s0.order.length && s1.inside && !s1.mark && s1.dragging === 0, [s0.at, s1.at, s1.inside]); }
  /* a press on the header that does not move is not a drag */
  { const a = await head(0); await page.mouse.move(a.x, a.y); await page.mouse.down(); await page.mouse.up(); await still(); const s = await st(); add("a click on a card header moves nothing", s.inside && s.loose === 0 && s.dragging === 0, s.order); }
  /* out: drop a card outside the section frame */
  const s1 = await st();
  { const a = await head(0), s = await page.locator(".psection").boundingBox(), vp = page.viewportSize(); await page.mouse.move(a.x, a.y); await page.mouse.down(); await slow(a.x, a.y, Math.min(vp.width - 20, s.x + s.width + 70), s.y + s.height * 0.55); await page.mouse.up(); await still();
    const s2 = await st(); add("card dropped outside the section floats loose; the rest re-tile", s2.loose === 1 && s2.order.length === s1.order.length - 1 && s2.inside && s2.tab === "Views · " + (s1.order.length - 1), s2);
    const pressed = await page.locator(".tview:not(.insec) .tv-link").first().getAttribute("aria-pressed"); add("the loose View is unlinked", pressed === "false", pressed);
    /* batch 3 (2026-12-18): a loose View looks like a card: the grey 28px file header, the box under it, no folder tab; its buttons are chain and close */
    const look = await page.evaluate(() => { const v = [...document.querySelectorAll(".tview:not(.insec)")].find(e => e.offsetWidth), cs = e => getComputedStyle(e), R = e => e.getBoundingClientRect(), t = v.querySelector(".tf-t.on"), body = v.querySelector(".tp-body"), hd = v.querySelector(".tf-head"), z = R(v).width / v.offsetWidth;
      return { h: t.offsetHeight, bg: cs(t).backgroundColor, folder: cs(v.querySelector(".vhead > .ctab")).display, btns: [...v.querySelectorAll(".vctl button")].filter(b => cs(b).display !== "none" && b.offsetWidth).map(b => b.className).join(), border: cs(body).borderTopWidth, seam: Math.round((R(body).top - R(hd).bottom) / z), top: Math.round((R(t).top - R(v).top) / z), frame: cs(v.querySelector(".vbody")).borderTopWidth }; });
    add("the loose View looks like a card: grey 28px file header, box under it, no folder tab, chain and close only", Math.abs(look.h - 28) < 1 && look.bg === "rgb(38, 36, 34)" && look.folder === "none" && look.btns === "tv-link,tv-x" && look.border === "2px" && Math.abs(look.seam) <= 3 && Math.abs(look.top) <= 3 && look.frame === "0px", look); }
  /* back in: drag the loose View by its file header onto the Views window */
  { const b = await page.locator(".tview:not(.insec) .tf-head").first().boundingBox(), p = await page.locator(".vpanel").boundingBox(), x0 = b.x + 30, y0 = b.y + b.height / 2; await page.mouse.move(x0, y0); await page.mouse.down(); await slow(x0, y0, p.x + 40, p.y + 40);
    const mid = await st(); await page.mouse.up(); await still(); const s3 = await st();
    add("loose View over the Views window shows the landing box", mid.mark && !mid.bar, [mid.mark, mid.bar]);
    add("loose View dropped on the Views window tiles again", s3.loose === 0 && s3.order.length === s1.order.length && s3.inside && !s3.mark && s3.tab === "Views · " + s1.order.length, s3); }
  /* B7. the chat is the anchor: its tab does not drag it out; the section's tab moves the section and the chat together */
  { const a = await st(), t = await page.locator("#win .cwin-head .ctab").boundingBox(); await page.mouse.move(t.x + 30, t.y + t.height / 2); await page.mouse.down(); await slow(t.x + 30, t.y + t.height / 2, t.x + 150, t.y + 90); await page.mouse.up(); await still();
    const b = await st(); add("chat tab drag does not pull the chat out of its section", b.chatDx === a.chatDx && b.chatDy === a.chatDy, [a.chatDx, a.chatDy, b.chatDx, b.chatDy]);
    const g = await page.locator(".psection > span").first().boundingBox(); await page.mouse.move(g.x + 20, g.y + g.height / 2); await page.mouse.down(); await slow(g.x + 20, g.y + g.height / 2, g.x + 60, g.y + g.height / 2 + 30); await page.mouse.up(); await still();
    const c = await st(); add("section tab drag moves the section with its chat", (c.secX !== b.secX || c.secY !== b.secY) && c.chatDx === b.chatDx && c.chatDy === b.chatDy && c.inside, [b.secX, b.secY, c.secX, c.secY]); }
  /* batch 3 (2026-12-18): everything dragged onto the Views window tiles, also a View made from the Add menu (free, never in the section before) */
  { const a = await st(); await page.evaluate(() => window.__chats.cur.addView("note")); await still(); const m = await st();
    const hb = await page.locator(".tview.vcard .tf-head").first().boundingBox(), p = await page.locator(".vpanel").boundingBox(), x0 = hb.x + 30, y0 = hb.y + hb.height / 2;
    await page.mouse.move(x0, y0); await page.mouse.down(); await slow(x0, y0, p.x + p.width * 0.25, p.y + p.height * 0.3);   /* over a card, not the gutter between them */ await page.mouse.up(); await still(); const z = await st();
    add("a View from the Add menu floats as a card, and dragged onto the Views window it tiles", m.loose === 1 && z.loose === 0 && z.order.length === a.order.length + 1 && z.inside && z.tab === "Views · " + (a.order.length + 1), [a.order.length, m.loose, z.loose, z.order.length, z.inside, z.tab]);   /* the landing box is asserted in the pull-out and back check above */
    await page.evaluate(() => document.activeElement && document.activeElement.blur());   /* the new note has the caret: u would be typed into it */ await page.keyboard.press("u"); await still(); const y = await st(); add("u floats it again", y.loose === 1 && y.order.length === a.order.length, [y.loose, y.order.length]); }
  return out;
};

/* A drag released inside the window it started in is cancelled (f800f3b0, 2026-12-19), so drags that must land end this far right of the chat window. */
const outsideX = page => page.evaluate(() => document.querySelector("#win").getBoundingClientRect().right + 80);

/* E3-E5. hover action rows (yours: retry edit copy branch; reply: copy hide edit branch), hide a reply to one line, edit a reply for display only. */
const actions = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const wait = ms => page.waitForTimeout(ms);
  const hover = async sel => { const i = await page.evaluate(sel => { const box = document.querySelector("#win .cwin-msgs").getBoundingClientRect(); return [...document.querySelectorAll(sel)].findIndex(e => { const r = e.getBoundingClientRect(); return r.height > 0 && r.top > box.top + 30 && r.top + 40 < box.bottom; }); }, sel);
    const b = await page.locator(sel).nth(Math.max(0, i)).boundingBox(); await page.mouse.move(b.x + Math.min(60, b.width / 2), b.y + Math.min(14, b.height / 2)); await wait(250); return i; };
  const st = () => page.evaluate(() => { const C = window.__chats.cur, shown = e => !!e && e.classList.contains("show"), R = e => e.getBoundingClientRect(), ra = document.querySelector(".ract"), ma = C.msgs.querySelector(".mact:not(.ract)"), f = document.querySelector(".rfold"), mk = document.querySelector(".rmark"), box = R(C.msgs), pl = R([...C.msgs.querySelectorAll(".prose")].find(p => R(p).width > 0)).left;   /* pl: where reply text starts (the canvas is zoomed, so compare positions, not pixel sizes) */
    return { ract: shown(ra), ractBtns: ra ? [...ra.querySelectorAll("button")].filter(b => !b.hidden).map(b => b.dataset.a).join() : "", mact: shown(ma), mactBtns: [...ma.querySelectorAll("button")].map(b => b.dataset.a).join(), mactIn: shown(ma) && R(ma).left >= box.left && R(ma).right <= box.right,
      folds: document.querySelectorAll(".rfold").length, foldH: f ? f.offsetHeight : 0, foldLeft: f ? Math.round(R(f).left - pl) : -99, foldText: f ? f.textContent : "", foldSeen: f ? C.msgs.innerText.includes(window.__hidTxt || "\u0000") : false, hidden: C.msgs.querySelectorAll(".prose.rhid").length,
      marks: document.querySelectorAll(".rmark").length, markOn: mk ? mk.getAttribute("aria-pressed") : "", markIn: !!mk && !!mk.closest(".prose"), markTag: mk ? mk.tagName : "", markText: mk ? mk.textContent : "x",
      markGap: mk ? (() => { const rg = document.createRange(); let n = mk.previousSibling; while (n && n.nodeType !== 3) n = n.lastChild || n.previousSibling; if (!n) return -99; rg.setStart(n, Math.max(0, n.length - 1)); rg.setEnd(n, n.length); const q = rg.getBoundingClientRect(), m = R(mk); return { dx: Math.round((m.left - q.right) / (m.width / mk.offsetWidth)), sameLine: m.top < q.bottom && m.bottom > q.top }; })() : -99, edited: [...C.msgs.querySelectorAll(".prose.redited")].map(p => p.textContent).join(), branches: C.branches.length }; });
  const s0 = await st();
  await hover("#win .cwin-msgs .prose"); let s = await st();
  add("hovering a reply shows its row: copy, hide, edit (no branch: a branch starts from one of your messages)", s.ract && s.ractBtns === "copy,hide,edit", s);
  await hover("#win .cwin-msgs .bubble"); s = await st();
  add("hovering your message shows its row: retry, edit, copy, branch, inside the chat", s.mact && s.mactBtns === "retry,edit,copy,branch" && s.mactIn, s);
  const hi = await hover("#win .cwin-msgs .prose"); await page.evaluate(i => { window.__hidTxt = document.querySelectorAll("#win .cwin-msgs .prose")[i].innerText.trim().slice(0, 30); }, Math.max(0, hi));
  await page.click('.ract [data-a="hide"]'); await wait(300); s = await st();
  add("hide folds the reply to one bare line: none of its text stays on screen", s.folds === 1 && s.hidden === 1 && s.foldH === 16 && Math.abs(s.foldLeft) <= 2 && s.foldText === "" && !s.foldSeen, s);
  await page.click(".rfold"); await wait(300); s = await st();
  add("clicking the line opens the reply again", s.folds === 0 && s.hidden === 0, s);
  await hover("#win .cwin-msgs .prose"); await page.click('.ract [data-a="edit"]'); await wait(200); await page.keyboard.press("Control+a"); await page.keyboard.type("Short version."); await page.keyboard.press("Enter"); await wait(300); s = await st();
  const oneToggle = s => s.marks === 1 && s.markTag === "BUTTON" && s.markIn && s.markText === "" && s.markGap.sameLine && s.markGap.dx >= 2 && s.markGap.dx <= 12;   /* one icon button, on the last line, just right of the last character */
  add("editing a reply shows the edit with one toggle right after the text", s.edited === "Short version." && s.markOn === "true" && oneToggle(s), s);
  await page.click(".rmark"); await wait(200); s = await st();
  add("the toggle shows the original again (it is kept), still one toggle at the text end", s.edited === "" && s.markOn === "false" && oneToggle(s), s);
  { const over = await page.evaluate(() => { const ra = document.querySelector(".ract"), mk = document.querySelector(".rmark"); if (!ra.classList.contains("show")) return 0; const a = ra.getBoundingClientRect(), p = mk.closest(".prose").getBoundingClientRect(); return Math.round(p.bottom - a.top); });
    add("the action row stays below the reply when the toggle changes its height", over <= 0, over); }
  await page.click(".rmark"); await wait(200); s = await st();
  add("and back to the edit", s.edited === "Short version." && s.markOn === "true" && oneToggle(s), s);
  await hover("#win .cwin-msgs .prose"); await page.click('.ract [data-a="edit"]'); await page.keyboard.type(" zzz"); await page.keyboard.press("Escape"); await wait(200); s = await st();
  add("Esc cancels a reply edit", s.edited === "Short version.", s);
  /* 2026-12-21: the branch button opens a new branch: an empty window with the message's text in its box; the chat keeps the message and gets no counter. Ctrl-drag of your message makes the same */
  const ver = () => page.evaluate(() => { const C = window.__chats.cur, ta = C.msgs.querySelector(".bubble.editing textarea"), tile = C.branches.at(-1); return { branches: C.branches.length, batt: [...C.msgs.querySelectorAll(".batt .ba-n")].map(n => n.textContent).join(), edit: !!ta, box: tile ? tile.pane.dInput.value : null, own: C.msgs.querySelectorAll(":scope > .bubble, :scope > .prose").length, folds: C.msgs.querySelectorAll(".rfold").length, cards: [...document.querySelectorAll(".tview.insec")].filter(v => v.offsetWidth).length, blob: !!document.querySelector("[data-mini]") && document.querySelector("[data-mini]").getBoundingClientRect().height > 40, blobText: (document.querySelector("[data-mini] .cinput") || {}).value || "",
    tileMsgs: tile ? tile.msgs.querySelectorAll(".bb, .bp").length : 0 }; });
  const v0 = await ver();
  const txt0 = await page.evaluate(i => document.querySelectorAll("#win .cwin-msgs .bubble")[i].textContent.trim(), Math.max(0, await hover("#win .cwin-msgs .bubble"))); await page.click('#win .cwin-msgs .mact:not(.ract) [data-a="branch"]'); await wait(1500); let v = await ver();
  add("the branch button on your message opens an empty window with its text in the box; the chat stays as it was, no counter", v.branches === v0.branches + 1 && v.box === txt0 && v.tileMsgs === 0 && v.batt === "" && !v.edit && v.own === v0.own, [v0, v, txt0]);
  await page.evaluate(() => document.activeElement.blur()); await page.keyboard.press("u"); await wait(1500); v = await ver();
  add("u takes the new branch away", v.batt === "" && !v.edit && v.branches === v0.branches && v.own === v0.own, v);
  /* Ctrl-drag: your message makes a new branch, as the button does; a reply becomes a note View and folds to its line. The pointer carries a miniature of what it becomes. A reply is let go over the Views window: a card has no place over a branch. */
  const overViews = () => page.evaluate(() => { const r = [...document.querySelectorAll(".vpanel")].find(e => e.offsetWidth).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height * .9]; });
  const cdrag = async (sel, views) => { const i = await hover(sel), b = await page.locator(sel).nth(Math.max(0, i)).boundingBox(), x = b.x + Math.min(60, b.width / 2), y = b.y + Math.min(14, b.height / 2); await page.keyboard.down("Control"); await page.mouse.move(x, y); await page.mouse.down(); const to = views ? await overViews() : [await outsideX(page), y + 50]; await page.mouse.move(to[0], to[1], { steps: 5 }); await wait(300); const mid = await ver(); await page.mouse.up(); await page.keyboard.up("Control"); await wait(1500); return mid; };
  { const txt = await page.evaluate(i => document.querySelectorAll("#win .cwin-msgs .bubble")[i].textContent.trim(), Math.max(0, await hover("#win .cwin-msgs .bubble"))), mid = await cdrag("#win .cwin-msgs .bubble"); v = await ver();
    add("Ctrl-drag on your message carries a blob with its words", mid.blob && txt.startsWith(mid.blobText.slice(0, 20)) && mid.blobText.length > 3, [mid.blob, mid.blobText]);
    add("and opens a new branch: empty, the text in its box, the message still in the chat", v.branches === v0.branches + 1 && v.box === txt && v.tileMsgs === 0 && v.own === v0.own, [v0, v, txt]); }
  { const mid = await cdrag("#win .cwin-msgs .prose:not(.redited)", true);   /* not the edited reply: its short text ends in the edit toggle, right where the press would land */ v = await ver();
    add("Ctrl-drag on a reply makes a note View and folds the reply to its line", mid.blob && v.cards === v0.cards + 1 && v.folds === v0.folds + 1, [v0, v]);
    await page.click(".rfold"); await wait(300); }
  return out;
};

/* E1, E2, E7 + 2026-12-21. The counter left of your message is for its branches only: minimising a branch tile puts it there, flipping shows it in place (its own messages move there),
   its chip or dragging the counter out opens it as a chat tile. Retry replaces the answer, u brings it back. */
const versions = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const still = async () => { await page.waitForTimeout(600); for (let i = 0, same = 0, last = ""; i < 60 && same < 6; i++) {   /* at rest = layout and camera unchanged for 6 samples (~0.75s): the headless page can freeze ~0.5s mid camera fit after a new tile */ const now = await page.evaluate(() => [...document.querySelectorAll(".tview, .cwin, .psection, .vpanel")].map(e => e.style.cssText + e.className).join() + JSON.stringify(document.querySelector(".psection").getBoundingClientRect()));   /* the rect: the camera (pan, zoom) must be at rest too */ same = now === last ? same + 1 : 0; last = now; await page.waitForTimeout(120); } };
  const idle = async () => { for (let i = 0; i < 120; i++) { if (await page.evaluate(() => !document.querySelector("#win .cwin-msgs .typing, #win .cwin-msgs .thinking") && window.__chats.cur.state !== "working")) break; await page.waitForTimeout(250); } await page.waitForTimeout(600); };
  const st = () => page.evaluate(() => { const C = window.__chats.cur, S = C.sect, R = e => e.getBoundingClientRect(), vis = e => getComputedStyle(e).display !== "none", sec = R(document.querySelector(".psection")), open = C.branches.filter(b => vis(b.el));
    const batt = [...C.msgs.querySelectorAll(":scope > .batt")].map(s => { const r = R(s), b = R(s.previousElementSibling); return { t: s.querySelector(".ba-n").textContent, msg: s.previousElementSibling.textContent.trim().slice(0, 40), left: r.right <= b.left + 1, mid: r.top >= b.top - 2 && r.bottom <= b.bottom + 2, in: r.left >= R(C.msgs).left, br: !!s.querySelector(".ba-br") }; });
    return { tiles: open.length, inside: open.every(b => R(b.el).left >= sec.left && R(b.el).right <= sec.right + 1 && R(b.el).bottom <= sec.bottom + 1), docked: C.branches.filter(b => b.docked).length, n: C.branches.length, batt, away: C.branches.filter(b => b.docked && !b.msgs.querySelector(".bb")).length, /* branches whose messages stand in the chat */ note: !!C.msgs.querySelector(".brnote"), prose: C.msgs.querySelectorAll(":scope > .prose").length, last: ([...C.msgs.querySelectorAll(":scope > .prose")].pop() || {}).textContent,
      chatW: C.el.offsetWidth, panelW: document.querySelector(".vpanel").offsetWidth, panelIn: R(document.querySelector(".vpanel")).right <= sec.right + 1, chips: document.querySelectorAll(".bwin.insec.min").length }; });
  const s0 = await st();
  await page.click(".bwin.insec .bw-fold"); await still(); let s = await st();
  add("folding a branch docks it: no tile, no chip, the message's switcher reads 1/2", s.tiles === s0.tiles - 1 && s.docked === 1 && s.chips === 0 && s.batt.length === 1 && s.batt[0].t === "1/2", s);
  add("the switcher sits left of the message, level with it, inside the chat", s.batt[0] && s.batt[0].left && s.batt[0].mid && s.batt[0].in, s.batt);
  add("the chat and the Views window take the room when a tile leaves", s.chatW > s0.chatW + 2 && s.panelW > s0.panelW + 2 && s.panelIn, [s0.chatW, s.chatW, s0.panelW, s.panelW]);
  const msg1 = s.batt[0] && s.batt[0].msg;
  await page.click(".batt .ba-x"); await still(); s = await st();
  add("flipping to the branch swaps the message itself and what is under it (2/2, another message text, no note line, no branch icon)", s.batt[0].t === "2/2" && !s.batt[0].br && s.batt[0].msg !== msg1 && s.batt[0].msg.length > 3 && s.away === 1 && !s.note && s.last !== s0.last, [msg1, s]);
  await page.click(".batt .ba-p"); await still(); s = await st();
  add("flipping back restores the message and the chat's own messages", s.batt[0].t === "1/2" && s.batt[0].msg === msg1 && s.away === 0 && s.prose === s0.prose, s);
  await page.keyboard.press("u"); await still(); s = await st();
  add("u undoes the fold: the tile is back, the switcher is gone", s.tiles === s0.tiles && s.docked === 0 && s.batt.length === 0 && s.inside, s);
  await page.keyboard.press("Control+r"); await still(); s = await st();
  add("Ctrl+R folds it again", s.docked === 1 && s.batt.length === 1, s);
  await page.click(".batt .ba-x"); await still();
  { const b = await page.locator(".batt .ba-n").boundingBox(); await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2); await page.mouse.down(); await page.mouse.move(await outsideX(page), b.y + 90, { steps: 6 });
    const ghost = await page.evaluate(() => { const g = document.querySelector("[data-mini]"); return !!g && g.getBoundingClientRect().width > 0; }); await page.mouse.up(); await still(); s = await st();
    add("dragging the counter out carries a blob and opens the version as a chat tile", ghost && s.tiles === s0.tiles && s.docked === 0 && s.batt.length === 0 && s.away === 0 && s.prose === s0.prose && s.inside, [ghost, s]); }
  /* retry replaces the answer: no counter; u brings the old answer back */
  await page.evaluate(() => { const C = window.__chats.cur, b = [...C.msgs.querySelectorAll(":scope > .bubble")].pop(); b.scrollIntoView({ block: "center" }); }); await page.waitForTimeout(300);
  { const b = await page.locator("#win .cwin-msgs > .bubble").last().boundingBox(); await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2); await page.waitForTimeout(300); await page.click('#win .cwin-msgs .mact:not(.ract) [data-a="retry"]'); }
  await page.waitForTimeout(800); await idle(); await still(); s = await st();
  add("retry replaces the answer: as many messages as before, another answer, no counter", s.batt.length === 0 && s.prose === s0.prose && s.last !== s0.last && s.n === s0.n, [s0, s]);
  await page.keyboard.press("u"); await still(); s = await st();
  add("u brings the old answer back", s.batt.length === 0 && s.prose === s0.prose && s.last === s0.last, [s0, s]);
  await page.locator("#win .cwin-msgs > .bubble").last().hover(); await page.waitForTimeout(300); await page.click('#win .cwin-msgs .mact:not(.ract) [data-a="branch"]'); await still(); s = await st();
  add("a second branch is a chat tile of its own, inside the section", s.tiles === s0.tiles + 1 && s.n === s0.n + 1 && s.batt.length === 0 && s.inside && s.panelIn, s);
  await page.evaluate(() => document.activeElement.blur());
  /* B9, 2026-12-16: tiles split as a tiling window manager splits them. A branch tile's header dropped on the bottom half of another tile stacks it under that tile;
     a see-through box shows the landing place first and the tile lands exactly there. The main chat stays the left column. u puts it back. */
  { const geo = () => page.evaluate(() => { const C = window.__chats.cur, R = e => e.getBoundingClientRect(), q = e => { const r = R(e); return [r.left, r.top, r.width, r.height].map(Math.round); }, m = document.querySelector(".bmark");
      return { tiles: [...document.querySelectorAll(".bwin.insec")].filter(e => getComputedStyle(e).display !== "none").map(q), chatRight: Math.round(R(C.el).right), mark: getComputedStyle(m).display !== "none" ? q(m) : null, tree: (function sig(n) { return !n ? "" : n.k ? (n.k.vp ? "P" : "B") : n.dir + "(" + sig(n.a) + "," + sig(n.b) + ")"; })(C.sect.tree) }; });
    const g0 = await geo(), hs = page.locator(".bwin.insec > .bw-head"), a = await hs.nth(1).boundingBox(), t = g0.tiles[0];
    await page.mouse.move(a.x + a.width / 4, a.y + a.height / 2); await page.mouse.down(); await page.mouse.move(a.x + a.width / 4 - 40, a.y + 20, { steps: 3 });   /* a quarter along: on the tab, clear of the header's buttons at any zoom */ await page.mouse.move(t[0] + t[2] / 2, t[1] + t[3] - 24, { steps: 8 }); await page.waitForTimeout(300);
    const mid = await geo(); await page.mouse.up(); await still(); const g1 = await geo(), A = g1.tiles[1], B = g1.tiles[0], near = (p, q, d = 3) => !!p && !!q && p.every((v, i) => Math.abs(v - q[i]) <= d);
    add("dragging a tile over another's bottom half shows the landing box under it", !!mid.mark && mid.mark[1] > t[1] + t[3] / 3 && mid.mark[2] > 40 && mid.mark[3] > 40, [t, mid.mark]);
    add("the tile lands exactly where the box was: stacked under the other tile, same column", near(A, mid.mark) && Math.abs(A[0] - B[0]) <= 2 && Math.abs(A[2] - B[2]) <= 2 && A[1] >= B[1] + B[3] - 2 && /v\(B,B\)/.test(g1.tree), [mid.mark, g1]);
    add("the main chat is still the left column", g1.tiles.every(q => q[0] > g1.chatRight), g1);
    await page.keyboard.press("u"); await still(); const g2 = await geo();
    add("u puts the tiles back as they were", g2.tree === g0.tree && g2.tiles.every((q, i) => near(q, g0.tiles[i])), [g0, g2]); }
  return out;
};

/* C + D. rename by double-click (Enter saves, Esc cancels, empty reverts; section and chat share one name) and undo/redo (u, Ctrl+R) for rename, fold and drag. */
const renameUndo = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const wait = ms => page.waitForTimeout(ms);
  const still = async () => { await wait(400); for (let i = 0, same = 0, last = ""; i < 40 && same < 3; i++) { const now = await page.evaluate(() => [...document.querySelectorAll(".tview, .cwin, .psection, .vpanel")].map(e => e.style.cssText + e.className).join() + JSON.stringify(document.querySelector(".psection").getBoundingClientRect()));   /* the rect: the camera (pan, zoom) must be at rest too */ same = now === last ? same + 1 : 0; last = now; await wait(120); } };
  const L = () => page.evaluate(() => { const C = window.__chats.cur, S = C.sect, R = e => e.getBoundingClientRect(), after = s => getComputedStyle(document.querySelector(s), "::after").content.replace(/"/g, "");
    const tiled = [...document.querySelectorAll(".tview.insec")].filter(v => getComputedStyle(v).visibility !== "hidden").map(v => ({ n: v.querySelector(".tf-t.on > span").textContent.trim(), r: R(v) })).sort((a, b) => a.r.top - b.r.top || a.r.left - b.r.left);
    return { sec: document.querySelector(".psection > span").textContent, crumb: document.querySelector(".pcrumb .tt").textContent, title: C.titleEl.textContent, chatTab: after("#win .cwin-head .ctab"), branch: after(".bwin.insec .bw-head > .ctab"), views: document.querySelector(".vptab > span").textContent,
      cards: tiled.map(t => t.n), loose: [...document.querySelectorAll(".tview:not(.insec)")].filter(v => v.offsetWidth).length, editors: document.querySelectorAll(".sx-in").length, vmin: window.__chats.cur.vwins.some(W => W.min), fx: +S.fx.toFixed(4), w: Math.round(S.w), undo: window.__undo.st.length }; });
  const same = (a, b, keys) => keys.every(k => JSON.stringify(a[k]) === JSON.stringify(b[k]));
  const dbl = async (sel, dx = 30) => { const b = await page.locator(sel).first().boundingBox(); await page.mouse.dblclick(b.x + dx, b.y + b.height / 2); await wait(250); };
  const type = async (text, key = "Enter") => { if (text) await page.keyboard.type(text); else await page.keyboard.press("Backspace"); await page.keyboard.press(key); await wait(300); };
  const u = async () => { await page.keyboard.press("u"); await still(); }, redo = async () => { await page.keyboard.press("Control+r"); await still(); };
  const NAMES = ["sec", "crumb", "title", "chatTab", "branch", "views", "cards"];
  const s0 = await L();
  await dbl(".psection > span"); const ed = (await L()).editors; await type("Timeouts v2"); const a = await L();
  add("rename section: field opens, Enter saves; section, chat and crumb share the name", ed === 1 && a.editors === 0 && a.sec === "Timeouts v2" && a.title === "Timeouts v2" && a.crumb === "Timeouts v2" && a.chatTab === "Chat", a);
  await dbl("#win .cwin-head .ctab"); await type("Timeouts v3"); const b = await L(); add("rename from the Chat tab renames the same shared name", b.sec === "Timeouts v3" && b.title === "Timeouts v3", b);
  await dbl(".psection > span"); await type("zzz", "Escape"); const c = await L(); add("rename: Esc cancels", same(b, c, NAMES) && c.editors === 0, c.sec);
  await dbl(".psection > span"); await type("", "Enter"); const d = await L(); add("rename: an empty name changes nothing", same(b, d, NAMES) && d.editors === 0, d.sec);
  await dbl(".bwin.insec .bw-head > .ctab"); await type("Per-tool table"); await dbl(".vpanel .vptab"); await type("Evidence"); await dbl(".tview.insec .tf-head"); await type("SIGTERM note"); const e = await L();
  add("rename branch, Views window and a card", e.branch === "Per-tool table" && e.views.startsWith("Evidence · ") && e.cards.includes("SIGTERM note") && e.sec === "Timeouts v3", e);
  await page.mouse.click(5, 5); await u(); const f = await L(); add("u undoes the last rename only", f.cards.join() === s0.cards.join() && f.views.startsWith("Evidence"), f);
  await redo(); const g = await L(); add("Ctrl+R redoes it", same(e, g, NAMES), g.cards);
  for (let i = 0; i < 5; i++) await u(); const h = await L(); add("u five times puts every name back", same(s0, h, NAMES), h);
  /* folds */
  await page.click(".vpanel .vpmin"); await still(); const f1 = await L(); await u(); const f2 = await L(); await redo(); const f3 = await L(); await u();
  add("undo and redo a minimised Views window", f1.vmin && !f2.vmin && f3.vmin && same(s0, f2, ["cards"]), [f1.vmin, f2.vmin, f3.vmin]);
  /* minimise */
  await page.click(".tview.insec .tv-min"); await still(); const m1 = await L(); await u(); const m2 = await L(); add("undo a minimise", m1.cards.length === s0.cards.length - 1 && same(s0, m2, ["cards"]), [m1.cards, m2.cards]);
  /* drags */
  const slow = async (x0, y0, x1, y1, n = 8) => { for (let k = 1; k <= n; k++) { await page.mouse.move(x0 + (x1 - x0) * k / n, y0 + (y1 - y0) * k / n); await wait(25); } };
  const head = async i => { const b = await page.locator(".tview.insec .tf-head").nth(i).boundingBox(); return { x: b.x + 40, y: b.y + b.height / 2 }; };
  { const p = await head(0), q = await page.locator(".tview.insec").nth(1).boundingBox(); await page.mouse.move(p.x, p.y); await page.mouse.down(); await slow(p.x, p.y, q.x + q.width * 0.8, q.y + q.height * 0.4); await page.mouse.up(); await still();
    const r1 = await L(); await u(); const r2 = await L(); await redo(); const r3 = await L(); await u(); add("undo and redo a card reorder", r1.cards.join() !== s0.cards.join() && same(s0, r2, ["cards"]) && same(r1, r3, ["cards"]), [r1.cards, r2.cards]); }
  { const p = await head(0), s = await page.locator(".psection").boundingBox(), vp = page.viewportSize(); await page.mouse.move(p.x, p.y); await page.mouse.down(); await slow(p.x, p.y, Math.min(vp.width - 20, s.x + s.width + 70), s.y + s.height * 0.55); await page.mouse.up(); await still();
    const o1 = await L(); await u(); const o2 = await L(); add("undo pulling a card out: it tiles again at its old place", o1.loose === 1 && o2.loose === 0 && same(s0, o2, ["cards"]), [o1.loose, o2.cards]);
    await redo(); const o3 = await L();
    const hb = await page.locator(".tview:not(.insec) .tf-head").first().boundingBox(), pb = await page.locator(".vpanel").boundingBox(); await page.mouse.move(hb.x + 30, hb.y + hb.height / 2); await page.mouse.down(); await slow(hb.x + 30, hb.y + hb.height / 2, pb.x + 40, pb.y + 40); await page.mouse.up(); await still();
    const o4 = await L(); await u(); const o5 = await L(); add("redo the pull-out, drop it back in, one u floats it again", o3.loose === 1 && o4.loose === 0 && o5.loose === 1 && o5.undo === o3.undo, [o3.loose, o4.loose, o5.loose, o3.undo, o5.undo]);
    await u(); const o6 = await L(); add("and one more u tiles it where it started", o6.loose === 0 && same(s0, o6, ["cards"]), o6.cards); }
  { const gb = await page.locator(".psection .sgut.v:not(.st)").boundingBox(); await page.mouse.move(gb.x + gb.width / 2, gb.y + 30); await page.mouse.down(); await slow(gb.x + gb.width / 2, gb.y + 30, gb.x + gb.width / 2 + 60, gb.y + 30, 4); await page.mouse.up(); await still();
    const d1 = await L(); await u(); const d2 = await L(); add("undo a gutter drag", d1.fx !== s0.fx && d2.fx === s0.fx, [s0.fx, d1.fx, d2.fx]); }
  return out;
};

(async () => {
  const browser = await chromium.launch({ executablePath: EXE });
  let fails = 0; const matrix = [];
  for (const [w, h] of SIZES) {
    const ctx = await browser.newContext({ viewport: { width: w, height: h } }), page = await ctx.newPage(), errors = [];
    if (process.env.UX_TRACE) await page.addInitScript(() => {   /* who moves the camera: log every frame, timer or input event during which the canvas transform jumps sideways by more than 200px */
      const log = window.__camLog = [], tx = () => { const c = document.querySelector(".pcam"); if (!c) return null; const m = /translate\(([-\d.]+)px/.exec(c.style.transform || ""); return m ? +m[1] : null; };
      const wrap = (cb, what) => { const st = new Error().stack.split("\n").slice(2, 6).map(s => s.trim().replace(/^at /, "").replace(/http:\/\/localhost:\d+\//, "")).join(" << "); return function (...a) { const x0 = tx(), r = cb.apply(this, a), x1 = tx(); if (x0 !== null && x1 !== null && Math.abs(x1 - x0) > 200) log.push(`${what} ${Math.round(x0)}->${Math.round(x1)} t=${Math.round(performance.now())} by ${st}`); return r; }; };
      const raf = window.requestAnimationFrame.bind(window), st = window.setTimeout.bind(window);
      const ev2 = window.__camEv = [], where = () => new Error().stack.split("\n").slice(2, 5).map(s => s.trim().replace(/^at /, "").replace(/http:\/\/localhost:\d+\//, "").replace(/ \(.*:(\d+):\d+\)/, ":$1")).join(" < "), caf = window.cancelAnimationFrame.bind(window);
      window.cancelAnimationFrame = id => { if (id) { ev2.push(`cancel t=${Math.round(performance.now())} ${where()}`); if (ev2.length > 60) ev2.shift(); } return caf(id); };   /* who stops a camera animation */
      window.addEventListener("pointerdown", e => { ev2.push(`pointerdown t=${Math.round(performance.now())} ${e.target.className}`); }, true);
      const raf0 = raf; void raf0;
      window.requestAnimationFrame = cb => { const w = where(); if (/^camFit|< camFit/.test(w) && !/^step/.test(w)) { ev2.push(`camFit t=${Math.round(performance.now())} ${w}`); if (ev2.length > 60) ev2.shift(); } return raf(wrap(cb, "frame")); };
      if (0) window.requestAnimationFrame = cb => raf(wrap(cb, "frame")); window.setTimeout = (cb, ms, ...a) => st(typeof cb === "function" ? wrap(cb, "timer " + ms) : cb, ms, ...a);
      ["keydown", "pointerdown", "pointermove", "pointerup", "click", "wheel", "dblclick"].forEach(k => { let x0 = null; window.addEventListener(k, () => { x0 = tx(); }, true); window.addEventListener(k, e => { const x1 = tx(); if (x0 !== null && x1 !== null && Math.abs(x1 - x0) > 200) log.push(`event ${k} ${e.key || ""} ${Math.round(e.clientX || 0)},${Math.round(e.clientY || 0)} on ${e.target.className} ${Math.round(x0)}->${Math.round(x1)} t=${Math.round(performance.now())}`); }); });
    });
    page.on("console", m => { if (m.type() === "error") errors.push(m.text()); });
    page.on("pageerror", e => errors.push("pageerror: " + e.message));
    await page.goto(URL); await page.waitForTimeout(6000);   /* launch splash */
    await page.locator(".cm-tr.cur").click(); await page.waitForTimeout(1500);   /* the "demo" canvas */
    let res; try { res = await page.evaluate(inPage, `${w}x${h}`); } catch (e) { res = [{ name: "checks ran", ok: false, got: e.message.split("\n")[0] }]; }
    try { res.push(...await dnd(page)); } catch (e) { res.push({ name: "drag and drop checks ran", ok: false, got: e.message.split("\n")[0] }); }
    await page.evaluate(() => localStorage.removeItem("ux-clerse-sect")); await page.reload(); await toCanvas(page);   /* a fresh layout */
    try { res.push(...await renameUndo(page)); } catch (e) { res.push({ name: "rename and undo checks ran", ok: false, got: e.message.split("\n")[0] }); }
    await page.evaluate(() => localStorage.removeItem("ux-clerse-sect")); await page.reload(); await toCanvas(page);
    try { res.push(...await actions(page)); } catch (e) { res.push({ name: "message action checks ran", ok: false, got: e.message.split("\n").slice(0, 4).join(" | ") }); }   /* the call log names what could not be clicked */
    await page.evaluate(() => localStorage.removeItem("ux-clerse-sect")); await page.reload(); await toCanvas(page);
    try { res.push(...await versions(page)); } catch (e) { res.push({ name: "version switcher checks ran", ok: false, got: e.message.split("\n")[0] }); }
    await page.evaluate(() => localStorage.removeItem("ux-clerse-sect")); await page.reload(); await toCanvas(page);   /* a fresh layout for the reload checks */
    try { res.push(...await persist(page)); } catch (e) { res.push({ name: "persist checks ran", ok: false, got: e.message.split("\n")[0] }); }
    res.push({ name: "console clean", ok: errors.length === 0, got: errors.slice(0, 3).join(" | ") });
    const bad = res.filter(r => !r.ok); fails += bad.length; matrix.push({ size: `${w}x${h}`, pass: res.length - bad.length, total: res.length, bad });
    console.log(`${bad.length ? "FAIL" : "ok  "} ${w}x${h}: ${res.length - bad.length}/${res.length}`);
    bad.forEach(r => console.log(`     - ${r.name}  (got: ${r.got})`));
    if (process.env.UX_VERBOSE) res.forEach(r => console.log(`     ${r.ok ? "+" : "-"} ${r.name}  ${r.got}`));
    await ctx.close();
  }
  await browser.close();
  if (process.env.UX_JSON) require("fs").writeFileSync(process.env.UX_JSON, JSON.stringify(matrix, null, 1));
  console.log(fails ? `\n${fails} check(s) failed` : "\nall checks pass");
  process.exit(fails ? 1 : 0);
})();
