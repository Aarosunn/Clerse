#!/usr/bin/env node
/* Regression check for artifact/ux.html (the UX preview). Asserts the bugs fixed so far stay fixed,
   at three window sizes, with a clean console. Plan: docs/plans/ux-run.md.

   Run:  (cd artifact && python3 -m http.server 8766 &)   then   node scripts/ux-check.js
   Env:  UX_URL (default http://localhost:8766/ux.html), PLAYWRIGHT_CORE, CHROME (paths; defaults below).
   Exit code 0 = all pass. Add a check here whenever a UX bug is fixed. */
const HOME = process.env.HOME;
const { chromium } = require(process.env.PLAYWRIGHT_CORE || HOME + "/.npm/_npx/e41f203b7505f1fb/node_modules/playwright-core");
const EXE = process.env.CHROME || HOME + "/.cache/ms-playwright/chromium_headless_shell-1259/chrome-headless-shell-linux64/chrome-headless-shell";
const URL = process.env.UX_URL || "http://localhost:8766/ux.html";
const SIZES = (process.env.UX_SIZES || "1600x1000,1366x768,1920x1080").split(",").map(s => s.split("x").map(Number));   /* UX_SIZES=1920x1080 runs one size */

/* Runs in the page. Returns [{ name, ok, got }]. Lengths are world px (screen px / zoom). */
const inPage = async (size) => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: got === undefined ? "" : String(got) });
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const R = e => e.getBoundingClientRect(), cs = (e, p) => getComputedStyle(e, p);
  const C = window.__chats.cur, S = C.sect, sec = document.querySelector(".psection");
  const zoom = R(sec).width / sec.offsetWidth, near = (a, b, t = 1.5) => Math.abs(a - b) <= t;
  const cards = () => [...document.querySelectorAll(".tview.insec")].filter(v => v.style.display !== "none" && !v.classList.contains("pfold") && !v.classList.contains("sfold"));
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
  cards()[0].querySelector(".tp-body").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })); await sleep(120);
  add("cards: no lit selected card", cols().length === 1, cols());

  /* 2. the box's top border runs under the file header */
  for (const [i, v] of cards().entries()) {
    const t = v.querySelector(".tf-t.on"), hd = v.querySelector(".tf-head"), body = v.querySelector(".tp-body"), af = cs(hd, "::after");
    add(`card ${i}: header tab top -2px`, cs(t).top === "-2px", cs(t).top);
    add(`card ${i}: seam line over the header edge`, af.height === "2px" && af.zIndex === "9" && af.right === "12px", [af.height, af.zIndex, af.right]);
    add(`card ${i}: body starts at the header's bottom`, near(R(body).top, R(hd).bottom, 2.5 * zoom), (R(body).top - R(hd).bottom).toFixed(1));
    add(`card ${i}: no dead strip above the header`, near(R(t).top, R(v).top, 2.5 * zoom), ((R(t).top - R(v).top) / zoom).toFixed(1));
    /* 3. short grey header that ends before the first button */
    add(`card ${i}: header 28px`, near(t.offsetHeight, 28, 0.6), t.offsetHeight);
    add(`card ${i}: header grey #262422`, cs(t).backgroundColor === "rgb(38, 36, 34)", cs(t).backgroundColor);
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
  { const body = cards().map(v => v.querySelector(".tp-body")).find(b => b.scrollHeight > b.clientHeight + 4);
    if (body) { body.scrollTop = 60; await sleep(80); add("scrolled card: content clipped inside the box", /auto|scroll|hidden/.test(cs(body).overflowY) && body.scrollTop > 0, cs(body).overflowY + " " + body.scrollTop); body.scrollTop = 0; }
    else add("scrolled card: content clipped inside the box", true, "no card overflows at this size"); }

  /* 6. fold buttons */
  const vpmin = document.querySelector(".vpanel .vpmin"), smin = document.querySelector(".psection .smin"), vptab = document.querySelector(".vpanel .vptab");
  const minR = Math.max(...cards().map(v => R(v.querySelector(".tv-min")).right));
  add("Views fold button over the cards' minimise", near(R(vpmin).right, minR, 2), (R(vpmin).right - minR).toFixed(1));
  { const tailEnd = R(vptab.querySelector(".ctab-bg")).right - 10 * zoom, gap = (R(vpmin).left - tailEnd) / zoom;
    add("Views tab tail ends ~16px before its fold button", gap >= 14 && gap <= 40, gap.toFixed(1)); }
  add("section fold button above the frame, top right", R(smin).bottom <= R(sec).top + 2 && R(sec).right - R(smin).right < 40 * zoom && R(smin).right <= R(sec).right, [(R(sec).top - R(smin).bottom).toFixed(1), (R(sec).right - R(smin).right).toFixed(1)]);
  const snap = () => JSON.stringify([...document.querySelectorAll(".psection, .cwin, .tview.insec, .vpanel")].map(e => [e.style.left, e.style.top, e.style.width, e.style.height]));
  /* folds and reflows glide: wait until nothing moves any more (frames can run slow under load, so no fixed wait) */
  const live = () => snap() + [...document.querySelectorAll(".tview, .cwin, .vpanel")].map(e => e.style.clipPath + (e.classList.contains("anim") ? "a" : "")).join() + document.querySelectorAll(".vstub").length;
  const settle = async () => { await sleep(350); for (let i = 0, same = 0, last = ""; i < 40 && same < 3; i++) { const now = live(); same = now === last ? same + 1 : 0; last = now; await sleep(120); } };
  { const a = snap(); vpmin.click(); await settle(); const folded = !!S.vfold && cards().length === 0; vpmin.click(); await settle();
    add("Views fold hides the cards", folded, folded); add("Views unfold restores the layout exactly", snap() === a, snap() === a ? "same" : "differs"); }
  { const a = snap(); smin.click(); await settle(); const folded = !!S.sfold && sec.offsetHeight < 80; smin.click(); await settle();
    add("section fold shrinks to its tab", folded, sec.offsetHeight); add("section unfold restores the layout exactly", snap() === a, snap() === a ? "same" : "differs"); }

  /* A5. folds glide: between the click and the end state there are in-between frames (no snap), and nothing stays clipped afterwards */
  { const panel = document.querySelector(".vpanel"), seen = async (el, click) => { const h0 = el.offsetHeight, hs = []; let on = true; const tick = () => { hs.push(el.offsetHeight); if (on) requestAnimationFrame(tick); }; click(); requestAnimationFrame(tick); await settle(); on = false; const h1 = el.offsetHeight; return { h0, h1, mid: hs.filter(h => h > Math.min(h0, h1) + 2 && h < Math.max(h0, h1) - 2).length }; };
    const a = await seen(panel, () => vpmin.click()), b = await seen(panel, () => vpmin.click());
    add("Views fold glides (in-between frames)", a.mid >= 2 && b.mid >= 2 && a.h1 < a.h0 && b.h1 === a.h0, [a, b]);
    const c = await seen(sec, () => smin.click()), d = await seen(sec, () => smin.click());
    add("section fold glides (in-between frames)", c.mid >= 2 && d.mid >= 2 && c.h1 < c.h0 && d.h1 === c.h0, [c, d].map(x => JSON.stringify(x)));
    const clipped = [...document.querySelectorAll(".tview, .cwin, .vpanel")].filter(e => e.style.clipPath).length;
    add("after a glide nothing stays clipped", clipped === 0, clipped); }

  /* A2. a minimised View leaves a stub in the Views window; the stub brings it back */
  { const a = snap(), all = cards(), n = all.length, panel = document.querySelector(".vpanel"); all[0].querySelector(".tv-min").click(); await settle();
    const stubs = () => [...document.querySelectorAll(".vpanel .vstub")].filter(vis), s1 = stubs();
    add("minimise: one stub in the Views window", s1.length === 1 && cs(all[0]).visibility === "hidden" && cards().filter(v => cs(v).visibility !== "hidden").length === n - 1, s1.length);
    if (s1[0]) { const sr = R(s1[0]), over = cards().filter(v => cs(v).visibility !== "hidden" && R(v).bottom > sr.top + 1).length, pr = R(panel);
      add("minimise: stub inside the window, under the cards", over === 0 && sr.bottom <= pr.bottom && sr.left >= pr.left && sr.right <= pr.right, [over, "stub top " + Math.round(sr.top), all.map(v => v.className.replace("tfloat tview ", "") + " " + [v.style.top, v.style.height].join(",") + " bottom " + Math.round(R(v).bottom)).join(" / "), "sig " + S.sig]);
      add("minimise: stub names the View", s1[0].textContent.trim().length > 2, s1[0].textContent.trim()); }
    for (const v of all.slice(1)) { v.querySelector(".tv-min").click(); await settle(); }   /* one at a time, as a person would */
    add("minimise all: the window is its tab and a stub row", stubs().length === n && panel.offsetHeight < 70 && panel.offsetHeight > 30, [stubs().length, panel.offsetHeight, all.map(v => v.className.replace("tfloat tview ", "") + ":" + v.offsetHeight).join(" / ")]);
    for (let k = 0; k < n; k++) { const s = stubs()[0]; if (!s) break; s.click(); await settle(); }
    add("stubs bring every View back", stubs().length === 0 && cards().filter(v => cs(v).visibility !== "hidden").length === n, cards().length);
    add("restore: every View open again in its tile", JSON.parse(snap()).length === JSON.parse(a).length && cards().every(v => v.offsetHeight > 100), cards().map(v => v.offsetHeight)); }

  /* 7. start size */
  { const fx = C.el.offsetWidth / (sec.offsetWidth - 28);
    add("start: chat ~52% of the section", fx > 0.46 && fx < 0.56, fx.toFixed(3)); }
  if (size === "1600x1000") {
    const cut = cards().map(v => v.querySelector(".tf-t.on > span")).filter(s => s.scrollWidth > s.clientWidth + 1).map(s => s.textContent.trim());
    add("start: card titles not truncated", cut.length === 0, cut);
  }
  return out;
};

/* A4. the section layout survives a reload: gutter ratio, section size, both folds. Runs in Node: it reloads the page. */
const toCanvas = async page => { await page.waitForTimeout(6000); await page.getByText("Canvas", { exact: true }).first().click(); await page.waitForTimeout(1500); };
const sect = page => page.evaluate(() => { const S = window.__chats.cur.sect; return { fx: +S.fx.toFixed(4), w: Math.round(S.w), h: Math.round(S.sfold ? S.h0 : S.h), vfold: !!S.vfold, sfold: !!S.sfold, hs: S.hs.map(Math.round).join() }; });
const persist = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const drag = async (sel, dx, dy) => { const b = await page.locator(sel).first().boundingBox(), x = b.x + Math.min(b.width / 2, 30), y = b.y + Math.min(b.height / 2, 30);   /* near the top/left end: the chat's scroll thumb floats over the gutter's middle */ await page.mouse.move(x, y); await page.mouse.down(); await page.mouse.move(x + dx / 2, y + dy / 2); await page.mouse.move(x + dx, y + dy); await page.mouse.up(); await page.waitForTimeout(300); };
  const s0 = await sect(page);
  await drag(".psection .sgut.v", 50, 0); await drag(".psection .sgut.h", 0, -30); await drag(".psection .shd.e", 40, 0);
  const s1 = await sect(page); add("gutters and edge drag change the layout", s1.fx !== s0.fx && s1.w !== s0.w && s1.hs !== s0.hs, [s0, s1]);
  await page.reload(); await toCanvas(page);
  const s2 = await sect(page); add("reload keeps size and gutter ratios", s2.fx === s1.fx && s2.w === s1.w && s2.h === s1.h && s2.hs === s1.hs, [s1, s2]);
  await page.click(".vpanel .vpmin"); await page.waitForTimeout(1600); await page.reload(); await toCanvas(page);
  const s3 = await sect(page); add("reload keeps the Views window folded", s3.vfold && await page.locator(".vpanel.folded").count() === 1, s3);
  await page.click(".vpanel .vpmin"); await page.waitForTimeout(1600); await page.click(".psection .smin"); await page.waitForTimeout(1600); await page.reload(); await toCanvas(page);
  const s4 = await sect(page); add("reload keeps the section folded", s4.sfold && !s4.vfold && await page.locator(".psection.sfolded").count() === 1, s4);
  await page.click(".psection .smin"); await page.waitForTimeout(1600);
  const s5 = await sect(page); add("unfold after reload restores the saved layout", !s5.sfold && s5.h === s1.h && s5.hs === s1.hs, [s1, s5]);
  { const b = await page.locator(".psection .sgut.h").first().boundingBox(); await page.mouse.dblclick(b.x + 30, b.y + b.height / 2); await page.waitForTimeout(1600); }
  const s6 = await sect(page); add("double-click on a gutter puts the default layout back", s6.fx === s0.fx && s6.w === s0.w && s6.h === s0.h && s6.hs === s0.hs, [s0, s6]);
  await page.reload(); await toCanvas(page);
  const s7 = await sect(page); add("the default layout is what a reload then shows", s7.fx === s0.fx && s7.w === s0.w && s7.hs === s0.hs, [s0, s7]);
  return out;
};

/* B. drag and drop with the real mouse: reorder cards, pull one out (loose), drop it back in; the chat is the section's anchor. */
const dnd = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const slow = async (x0, y0, x1, y1, n = 8) => { for (let k = 1; k <= n; k++) { await page.mouse.move(x0 + (x1 - x0) * k / n, y0 + (y1 - y0) * k / n); await page.waitForTimeout(25); } };
  const still = async () => { await page.waitForTimeout(400); for (let i = 0, same = 0, last = ""; i < 40 && same < 3; i++) { const now = await page.evaluate(() => [...document.querySelectorAll(".tview, .cwin, .psection")].map(e => e.style.cssText).join()); same = now === last ? same + 1 : 0; last = now; await page.waitForTimeout(120); } };
  const st = () => page.evaluate(() => { const R = e => e.getBoundingClientRect(), p = R(document.querySelector(".vpanel")), C = window.__chats.cur, sec = R(document.querySelector(".psection")), w = R(C.el);
    const tiled = [...document.querySelectorAll(".tview.insec")].filter(v => getComputedStyle(v).visibility !== "hidden").map(v => ({ n: v.getAttribute("aria-label"), r: R(v) })).sort((a, b) => a.r.top - b.r.top || a.r.left - b.r.left);
    return { order: tiled.map(t => t.n), inside: tiled.every(t => t.r.left >= p.left && t.r.right <= p.right + 1 && t.r.top >= p.top && t.r.bottom <= p.bottom + 1), loose: [...document.querySelectorAll(".tview:not(.insec)")].filter(v => v.offsetWidth).length,
      mark: !document.querySelector(".vmark").hidden, tab: document.querySelector(".vptab span").textContent, chatDx: Math.round(w.left - sec.left), chatDy: Math.round(w.top - sec.top), secX: Math.round(sec.left), secY: Math.round(sec.top), dragging: document.querySelectorAll(".cdrag, .dragging").length }; });
  const head = async i => { const b = await page.locator(".tview.insec .tf-head").nth(i).boundingBox(); return { x: b.x + 40, y: b.y + b.height / 2 }; };
  const s0 = await st();
  /* reorder: card 0 onto the right half of card 1 */
  { const a = await head(0), b = await page.locator(".tview.insec").nth(1).boundingBox(); await page.mouse.move(a.x, a.y); await page.mouse.down(); await slow(a.x, a.y, b.x + b.width * 0.8, b.y + b.height * 0.4);
    const mid = await st(); await page.mouse.up(); await still(); const s1 = await st();
    add("card drag shows the insertion bar", mid.mark && mid.dragging > 0, mid);
    add("card drop reorders: first two cards swapped, all tiled inside the window", s1.order[0] === s0.order[1] && s1.order[1] === s0.order[0] && s1.order.length === s0.order.length && s1.inside && !s1.mark && s1.dragging === 0, [s0.order, s1.order, s1.inside]); }
  /* a press on the header that does not move is not a drag */
  { const a = await head(0); await page.mouse.move(a.x, a.y); await page.mouse.down(); await page.mouse.up(); await still(); const s = await st(); add("a click on a card header moves nothing", s.inside && s.loose === 0 && s.dragging === 0, s.order); }
  /* out: drop a card outside the section frame */
  const s1 = await st();
  { const a = await head(0), s = await page.locator(".psection").boundingBox(), vp = page.viewportSize(); await page.mouse.move(a.x, a.y); await page.mouse.down(); await slow(a.x, a.y, Math.min(vp.width - 20, s.x + s.width + 70), s.y + s.height * 0.55); await page.mouse.up(); await still();
    const s2 = await st(); add("card dropped outside the section floats loose; the rest re-tile", s2.loose === 1 && s2.order.length === s1.order.length - 1 && s2.inside && s2.tab === "Views · " + (s1.order.length - 1), s2);
    const pressed = await page.locator(".tview:not(.insec) .tv-link").first().getAttribute("aria-pressed"); add("the loose View is unlinked", pressed === "false", pressed); }
  /* back in: drag the loose View's head onto the Views window */
  { const b = await page.locator(".tview:not(.insec) .vhead").first().boundingBox(), p = await page.locator(".vpanel").boundingBox(), x0 = b.x + 30, y0 = b.y + b.height / 2; await page.mouse.move(x0, y0); await page.mouse.down(); await slow(x0, y0, p.x + 40, p.y + 40);
    const mid = await st(); await page.mouse.up(); await still(); const s3 = await st();
    add("loose View over the Views window shows the insertion bar", mid.mark, mid.mark);
    add("loose View dropped on the Views window tiles again", s3.loose === 0 && s3.order.length === s1.order.length && s3.inside && !s3.mark && s3.tab === "Views · " + s1.order.length, s3); }
  /* B7. the chat is the anchor: its tab does not drag it out; the section's tab moves the section and the chat together */
  { const a = await st(), t = await page.locator("#win .cwin-head .ctab").boundingBox(); await page.mouse.move(t.x + 30, t.y + t.height / 2); await page.mouse.down(); await slow(t.x + 30, t.y + t.height / 2, t.x + 150, t.y + 90); await page.mouse.up(); await still();
    const b = await st(); add("chat tab drag does not pull the chat out of its section", b.chatDx === a.chatDx && b.chatDy === a.chatDy, [a.chatDx, a.chatDy, b.chatDx, b.chatDy]);
    const g = await page.locator(".psection > span").first().boundingBox(); await page.mouse.move(g.x + 20, g.y + g.height / 2); await page.mouse.down(); await slow(g.x + 20, g.y + g.height / 2, g.x + 60, g.y + g.height / 2 + 30); await page.mouse.up(); await still();
    const c = await st(); add("section tab drag moves the section with its chat", (c.secX !== b.secX || c.secY !== b.secY) && c.chatDx === b.chatDx && c.chatDy === b.chatDy && c.inside, [b.secX, b.secY, c.secX, c.secY]); }
  return out;
};

/* E3-E5. hover action rows (yours: retry edit copy branch; reply: copy hide edit branch), hide a reply to one line, edit a reply for display only. */
const actions = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const wait = ms => page.waitForTimeout(ms);
  const hover = async sel => { const i = await page.evaluate(sel => { const box = document.querySelector("#win .cwin-msgs").getBoundingClientRect(); return [...document.querySelectorAll(sel)].findIndex(e => { const r = e.getBoundingClientRect(); return r.height > 0 && r.top > box.top + 30 && r.top + 40 < box.bottom; }); }, sel);
    const b = await page.locator(sel).nth(Math.max(0, i)).boundingBox(); await page.mouse.move(b.x + Math.min(60, b.width / 2), b.y + Math.min(14, b.height / 2)); await wait(250); return i; };
  const st = () => page.evaluate(() => { const C = window.__chats.cur, shown = e => !!e && e.classList.contains("show"), R = e => e.getBoundingClientRect(), ra = document.querySelector(".ract"), ma = C.msgs.querySelector(".mact:not(.ract)"), f = document.querySelector(".rfold"), mk = document.querySelector(".rmark"), box = R(C.msgs), pl = R([...C.msgs.querySelectorAll(".prose")].find(p => R(p).width > 0)).left;   /* pl: where reply text starts (the canvas is zoomed, so compare positions, not pixel sizes) */
    return { ract: shown(ra), ractBtns: ra ? [...ra.querySelectorAll("button")].filter(b => !b.hidden).map(b => b.dataset.a).join() : "", mact: shown(ma), mactBtns: [...ma.querySelectorAll("button")].map(b => b.dataset.a).join(), mactIn: shown(ma) && R(ma).left >= box.left && R(ma).right <= box.right,
      folds: document.querySelectorAll(".rfold").length, foldH: f ? f.offsetHeight : 0, foldLeft: f ? Math.round(R(f).left - pl) : -99, hidden: C.msgs.querySelectorAll(".prose.rhid").length,
      mark: mk ? mk.textContent : "", markLeft: mk ? Math.round(R(mk).left - pl) : -99, edited: [...C.msgs.querySelectorAll(".prose.redited")].map(p => p.textContent).join(), branches: C.branches.length }; });
  const s0 = await st();
  await hover("#win .cwin-msgs .prose"); let s = await st();
  add("hovering a reply shows its row: copy, hide, edit, branch", s.ract && s.ractBtns === "copy,hide,edit,branch", s);
  await hover("#win .cwin-msgs .bubble"); s = await st();
  add("hovering your message shows its row: retry, edit, copy, branch, inside the chat", s.mact && s.mactBtns === "retry,edit,copy,branch" && s.mactIn, s);
  await hover("#win .cwin-msgs .prose"); await page.click('.ract [data-a="hide"]'); await wait(300); s = await st();
  add("hide folds the reply to one line on the left", s.folds === 1 && s.hidden === 1 && s.foldH === 28 && Math.abs(s.foldLeft) <= 2, s);
  await page.click(".rfold"); await wait(300); s = await st();
  add("clicking the line opens the reply again", s.folds === 0 && s.hidden === 0, s);
  await hover("#win .cwin-msgs .prose"); await page.click('.ract [data-a="edit"]'); await wait(200); await page.keyboard.press("Control+a"); await page.keyboard.type("Short version."); await page.keyboard.press("Enter"); await wait(300); s = await st();
  add("editing a reply shows the edit with an edited mark on the left", s.edited === "Short version." && /^edited/.test(s.mark) && Math.abs(s.markLeft) <= 2, s);
  await page.click(".rmark button"); await wait(200); s = await st();
  add("the toggle shows the original again (it is kept)", s.edited === "" && /^original/.test(s.mark), s);
  await page.click(".rmark button"); await wait(200); s = await st();
  add("and back to the edit", s.edited === "Short version.", s);
  await hover("#win .cwin-msgs .prose"); await page.click('.ract [data-a="edit"]'); await page.keyboard.type(" zzz"); await page.keyboard.press("Escape"); await wait(200); s = await st();
  add("Esc cancels a reply edit", s.edited === "Short version.", s);
  await hover("#win .cwin-msgs .prose"); await page.click('.ract [data-a="branch"]'); await wait(1500); s = await st();
  add("the branch button on a reply opens a branch", s.branches === s0.branches + 1, [s0.branches, s.branches]);
  await hover("#win .cwin-msgs .bubble"); await page.click('#win .cwin-msgs .mact:not(.ract) [data-a="branch"]'); await wait(1500); s = await st();
  add("the branch button on your message opens a branch", s.branches === s0.branches + 2, [s0.branches, s.branches]);
  return out;
};

/* C + D. rename by double-click (Enter saves, Esc cancels, empty reverts; section and chat share one name) and undo/redo (u, Ctrl+R) for rename, fold and drag. */
const renameUndo = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) });
  const wait = ms => page.waitForTimeout(ms);
  const still = async () => { await wait(400); for (let i = 0, same = 0, last = ""; i < 40 && same < 3; i++) { const now = await page.evaluate(() => [...document.querySelectorAll(".tview, .cwin, .psection, .vpanel")].map(e => e.style.cssText + e.className).join()); same = now === last ? same + 1 : 0; last = now; await wait(120); } };
  const L = () => page.evaluate(() => { const C = window.__chats.cur, S = C.sect, R = e => e.getBoundingClientRect(), after = s => getComputedStyle(document.querySelector(s), "::after").content.replace(/"/g, "");
    const tiled = [...document.querySelectorAll(".tview.insec")].filter(v => getComputedStyle(v).visibility !== "hidden").map(v => ({ n: v.querySelector(".tf-t.on > span").textContent.trim(), r: R(v) })).sort((a, b) => a.r.top - b.r.top || a.r.left - b.r.left);
    return { sec: document.querySelector(".psection > span").textContent, crumb: document.querySelector(".pcrumb .tt").textContent, title: C.titleEl.textContent, chatTab: after("#win .cwin-head .ctab"), branch: after(".bwin.insec .bw-head > .ctab"), views: document.querySelector(".vptab > span").textContent,
      cards: tiled.map(t => t.n), loose: [...document.querySelectorAll(".tview:not(.insec)")].filter(v => v.offsetWidth).length, editors: document.querySelectorAll(".sx-in").length, vfold: !!S.vfold, sfold: !!S.sfold, fx: +S.fx.toFixed(4), w: Math.round(S.w), undo: window.__undo.st.length }; });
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
  add("undo and redo the Views fold", f1.vfold && !f2.vfold && f3.vfold && same(s0, f2, ["cards"]), [f1.vfold, f2.vfold, f3.vfold]);
  await page.click(".psection .smin"); await still(); const g1 = await L(); await u(); const g2 = await L(); add("undo the section fold", g1.sfold && !g2.sfold && same(s0, g2, ["cards", "w"]), [g1.sfold, g2.sfold]);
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
    const hb = await page.locator(".tview:not(.insec) .vhead").first().boundingBox(), pb = await page.locator(".vpanel").boundingBox(); await page.mouse.move(hb.x + 30, hb.y + hb.height / 2); await page.mouse.down(); await slow(hb.x + 30, hb.y + hb.height / 2, pb.x + 40, pb.y + 40); await page.mouse.up(); await still();
    const o4 = await L(); await u(); const o5 = await L(); add("redo the pull-out, drop it back in, one u floats it again", o3.loose === 1 && o4.loose === 0 && o5.loose === 1 && o5.undo === o3.undo, [o3.loose, o4.loose, o5.loose, o3.undo, o5.undo]);
    await u(); const o6 = await L(); add("and one more u tiles it where it started", o6.loose === 0 && same(s0, o6, ["cards"]), o6.cards); }
  { const gb = await page.locator(".psection .sgut.v").boundingBox(); await page.mouse.move(gb.x + gb.width / 2, gb.y + 30); await page.mouse.down(); await slow(gb.x + gb.width / 2, gb.y + 30, gb.x + gb.width / 2 + 60, gb.y + 30, 4); await page.mouse.up(); await still();
    const d1 = await L(); await u(); const d2 = await L(); add("undo a gutter drag", d1.fx !== s0.fx && d2.fx === s0.fx, [s0.fx, d1.fx, d2.fx]); }
  return out;
};

(async () => {
  const browser = await chromium.launch({ executablePath: EXE });
  let fails = 0; const matrix = [];
  for (const [w, h] of SIZES) {
    const ctx = await browser.newContext({ viewport: { width: w, height: h } }), page = await ctx.newPage(), errors = [];
    page.on("console", m => { if (m.type() === "error") errors.push(m.text()); });
    page.on("pageerror", e => errors.push("pageerror: " + e.message));
    await page.goto(URL); await page.waitForTimeout(6000);   /* launch splash */
    await page.getByText("Canvas", { exact: true }).first().click(); await page.waitForTimeout(1500);
    let res; try { res = await page.evaluate(inPage, `${w}x${h}`); } catch (e) { res = [{ name: "checks ran", ok: false, got: e.message.split("\n")[0] }]; }
    try { res.push(...await dnd(page)); } catch (e) { res.push({ name: "drag and drop checks ran", ok: false, got: e.message.split("\n")[0] }); }
    await page.evaluate(() => localStorage.removeItem("ux-clerse-sect")); await page.reload(); await toCanvas(page);   /* a fresh layout */
    try { res.push(...await renameUndo(page)); } catch (e) { res.push({ name: "rename and undo checks ran", ok: false, got: e.message.split("\n")[0] }); }
    await page.evaluate(() => localStorage.removeItem("ux-clerse-sect")); await page.reload(); await toCanvas(page);
    try { res.push(...await actions(page)); } catch (e) { res.push({ name: "message action checks ran", ok: false, got: e.message.split("\n")[0] }); }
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
