/* What v3 shows and the ux version does not: the app's v0.2.0, drawings in the chat, and dragging a card to open canvas. ux-check.js runs this when the page it checks is v3. */
module.exports = async page => {
  const out = [], add = (name, ok, got) => out.push({ name, ok: !!ok, got: JSON.stringify(got) }), wait = ms => page.waitForTimeout(ms);
  const here = (f, a) => page.evaluate(([s, a]) => { const el = window.__chats.cur.el, q = x => [...el.querySelectorAll(x)]; return new Function("el", "q", "a", "return (" + s + ")(el, q, a)")(el, q, a); }, [f.toString(), a]);
  const last = sel => here((el, q, s) => q(s).map(e => e.textContent.trim()).pop() ?? null, sel), all = sel => here((el, q, s) => q(s).map(e => e.textContent.trim()), sel);
  const click = sel => here((el, q, s) => { const b = q(s).pop(); b && b.click(); return !!b; }, sel);
  const until = async (f, ms = 15000) => { for (const t0 = Date.now(); Date.now() - t0 < ms;) { if (await f()) return true; await wait(100); } return false; };
  const shown = (sel, ms) => until(() => last(sel).then(t => t !== null), ms), idle = ms => until(() => here(el => !el.classList.contains("busy")), ms || 30000);
  const box = () => here((el, q) => q(".ccomposer textarea")[0].value), stat = () => here((el, q) => { const s = q(".cstat")[0]; return s.hidden ? "" : s.textContent; });
  const send = async t => { await here((el, q) => { const i = q(".ccomposer textarea")[0]; i.value = ""; i.focus(); }); await page.keyboard.type(t); await page.keyboard.press("Enter"); };
  const blur = () => page.evaluate(() => document.activeElement.blur()), key = k => page.keyboard.press(k);
  const model = async (acct, row) => { await click("#demo-model"); await wait(200); await here((el, q, a) => q("[data-acct]").find(e => e.textContent.trim() === a).click(), acct); await click(`#pop-model [data-row="${row}"]`); await wait(250); };

  const splash = () => page.evaluate(() => document.getElementById("wsplash").hidden), reload = async () => { await page.reload(); await wait(500); await until(splash); await wait(300); await page.evaluate(() => window.ClerseMenu.close()); await wait(500); };   /* the canvas behind the Hub, with its two chats */
  await reload();

  /* agents: Stop ends them after the answer too, and what they find is told */
  add("agents that work on: the send button stops them", (await here((el, q) => q("#demo-send")[0].title)) === "Stop 2 agents", await here((el, q) => q("#demo-send")[0].title));
  await click("#demo-send"); await wait(200); add("and ends them, with no answer running", await here(el => !el.classList.contains("agstop") && !el.classList.contains("busy")), await last(".agchip span"));
  await click(".pmode"); await send("demo subagents"); await wait(900); add("Stop names the agents it ends", /^Stop, also ends 3 agents$/.test(await here((el, q) => q("#demo-send")[0].title)), "");
  await idle(); await click(".pmode"); await shown(".tright"); add("back in auto: what still has the rights of bypass", /Reviewer.*still works with the rights of Bypass/.test(await last(".tright")), await all(".tright"));
  const told = await until(() => all(".prose").then(L => L.some(t => /4 callers outside the bridge/.test(t))), 25000); add("an agent is done: the chat goes on by itself", told && (await all(".tnews")).some(t => /Explorer.*finished/.test(t)), await all(".tnews"));
  await idle(); await click(".tright button"); await wait(300); add("its Stop ends them", !(await all(".tright")).length, await all(".tright"));

  /* permission cards */
  await send("demo ask"); await shown(".tperm"); add("a card says how far always reaches", /always allow Bash in this project: any command, also outside its folder/.test(await last(".tperm")), await last(".tperm")); await key("n"); await idle();
  await send("demo ask rule"); await shown(".tperm"); await key("a"); await wait(200); const rule = await last(".tperm"); add("a rule that always asks offers no always, nor by its key", rule && /wants this asked every time/.test(rule) && !(await all(".tperm-keys kbd")).includes("a"), rule); await key("y"); await idle();

  /* questions */
  await send("demo question"); await shown(".tq"); await key("4"); await page.keyboard.type("Ask me on Friday"); await key("Enter"); await wait(200); add("a question takes your own words", (await last(".tperm-said")) === "You chose: \u201cAsk me on Friday\u201d", await last(".tperm-said")); await idle();
  await send("demo question several"); await shown(".tq"); await key("Enter"); const none = await last(".tq-opts button"); await key("1"); await key("3"); await key("Enter"); await wait(200); add("several answers: done needs one, then sends all", /nothing is picked yet/.test(none) && (await last(".tperm-said")) === "You chose: Bash, Web pages and searches", [none, await last(".tperm-said")]); await idle();

  /* a folder's own settings */
  const n0 = (await all(".bubble")).length; await send("demo folder"); await shown(".tfold-c"); await click(".tfold-b button:last-child"); await wait(200); add("Not now sends nothing and gives the text back", (await all(".bubble")).length === n0 && (await box()) === "demo folder" && !(await last(".tfold-c")), [await box()]);

  /* failures, the queue, the links, the summary */
  await send("demo error limit"); await shown(".terr"); add("a failed answer says until when", /^Rate limited until \d+:\d\d$/.test(await last(".terr span")) && /^errorturn failed: You've hit your 5-hour limit/.test(await stat()), [await last(".terr span"), await stat()]);
  await send("long"); await wait(400); await send("one"); await send("two"); await click(".cq-x"); await wait(150); const gone = await stat(), empty = !(await last(".cqueued")); await blur(); await key("u"); await wait(150);
  add("the x empties the queue and u brings it back", empty && /^2 queued messages removed/.test(gone) && (await all(".cq-text > div")).join() === "one,two", [gone, await all(".cq-text > div")]); await click(".cq-x"); await click("#demo-send"); await wait(300);
  await send("demo link"); await shown(".prose a"); await idle(); await page.locator(".prose a[data-url]").first().click(); await wait(250); const card = await page.evaluate(() => document.querySelector(".lnk")?.textContent); await page.mouse.click(5, 5); add("a link shows its address before it opens", /^https:\/\/.*OpenCopy$/.test(card) && !(await page.evaluate(() => document.querySelector(".lnk"))), card);
  await send("/compact"); await key("Enter"); await shown(".tline"); await idle(); add("a summary is said in the chat", /^Claude summarised the chat so far, .* to .* tokens$/.test(await last(".tline")), await last(".tline"));

  /* another agent */
  await click(".pmode"); await model("Codex", 0); const off = [await last("#demo-cue"), await last(".pmode")]; await send("quick"); await wait(300); add("another agent: bypass is off, a line says who answers", /^Bypass off here/.test(off[0]) && off[1] === "auto" && (await last(".tline")) === "now on Codex", [off, await last(".tline")]); await idle();
  await model("Claude", 1); await click(".pmode");

  /* files, branches */
  await here((el, q) => { const d = new DataTransfer(); d.items.add(new File(["a"], "notes.txt", { type: "text/plain" })); q(".ccomposer textarea")[0].dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); }); await wait(200); add("a copied file is pasted as an attachment", /notes\.txt/.test(await last("#demo-chips") || ""), await last("#demo-chips")); await click("#demo-chips [data-rm]");

  /* the daemon goes away; what you typed stays, also over a reload */
  await page.evaluate(() => dispatchEvent(new Event("clersemenu:lost"))); await wait(200); await send("typed while away"); await wait(150); const away = [await stat(), await box()]; await until(() => stat().then(t => /^ready/.test(t)), 9000);
  add("no daemon: the message stays in its box, then it is back", away[0] === "not connected \u2014 prompt kept" && away[1] === "typed while away" && /^ready/.test(await stat()), [away, await stat()]);
  await reload(); add("unsent text is there after a reload", (await box()) === "typed while away", await box()); await here((el, q) => { q(".ccomposer textarea")[0].value = ""; });

  /* the Hub's folder question opens in its chat */
  await page.evaluate(() => window.ClerseMenu.open("inbox")); await wait(500); const n = await page.evaluate(() => window.ClerseMenu.pending); for (let i = 1; i < n; i++) await key("j"); await key("Enter"); const up = await shown(".tfold-c", 6000); await click(".tfold-b button:first-child"); await wait(300);
  add("Waiting opens the folder question in its chat; the answer clears it there", up && await page.evaluate(() => window.ClerseMenu.pending) === n - 1, [up, n, await page.evaluate(() => window.ClerseMenu.pending)]);

  /* the chat used last */
  const names = await page.evaluate(() => { const L = window.__chats.list; window.__chats.select(L[1]); return L.map(c => c.titleEl.textContent.trim()); }); await reload(); const now = await page.evaluate(() => window.__chats.cur.titleEl.textContent.trim()); add("a reload opens with the chat used last", names.length > 1 && now === names[1], [names, now]);

  /* drawings: they have a canvas of their own, the second in the Hub */
  const row = page.locator(".cm-tr").nth(1); await page.evaluate(() => window.ClerseMenu.open("home")); await wait(500); const rowName = await row.textContent(); for (let i = 0; i < 3 && await page.evaluate(() => document.querySelector(".clf").dataset.ws) !== "drawings"; i++) { await row.click().catch(() => {}); await wait(700); }
  const fresh = () => here(el => [document.querySelector(".clf").dataset.ws, el.classList.contains("empty")].join()); await until(async () => (await fresh()) === "drawings,true"); await wait(600); add("the second canvas is the one for drawings, an empty chat", /^drawings/.test(rowName) && (await fresh()) === "drawings,true", [rowName, await fresh()]);
  const figs = () => page.evaluate(() => [...document.querySelectorAll(".gx")].map(g => ({ at: g.closest(".tview") ? "card" : "chat", w: g.offsetWidth, parts: g.querySelectorAll("svg > :not(defs)").length, words: [...g.querySelectorAll("text")].map(t => t.textContent).join(" ") }))), fig = async () => (await figs()).at(-1) || {};
  const WORDS = [/^Insert 5 .*BST after inserting 5/, /^Full adder .*Truth table/, /^RC low-pass filter .*Gain/];
  await page.evaluate(() => { const S = window.__steps = {}, seen = () => { const g = [...document.querySelectorAll(".gx")], f = g.at(-1), n = f ? f.querySelectorAll("svg > :not(defs)").length : 0, L = S[g.length] ||= []; if (n && n !== L.at(-1)?.[0]) L.push([n, window.__chats.cur.el.classList.contains("busy")]); }; new MutationObserver(seen).observe(window.__chats.cur.el, { childList: true, subtree: true }); });
  for (let i = 0; i < 3; i++) { const name = ["demo tree", "demo adder", "demo RC"][i]; await send(name); await until(async () => (await figs()).length === i + 1); await idle(); const f = await fig(), steps = await page.evaluate(n => window.__steps[n], i + 1) || []; add(`it draws, part by part, while the answer comes: ${name}`, steps.length >= 8 && steps[0]?.[0] < f.parts / 2 && steps.every(s => s[1]) && f.parts > 60 && WORDS[i].test(f.words), [steps.map(s => s[0]).join(" "), f.words]); }
  await click(".gx-btw"); await wait(300); await page.locator("#side-gx button", { hasText: "high-pass" }).click(); const high = await until(async () => /^RC high-pass/.test((await fig()).words), 6000); await until(() => page.evaluate(() => !document.getElementById("side-acts").hidden)); await key("Escape"); await wait(300); await blur(); await key("u"); const low = await until(async () => /^RC low-pass/.test((await fig()).words), 4000); add("btw changes a drawing in place, u takes it back", high && low, [high, low]);
  const from = await page.locator(".gx-slot .gx").last().boundingBox(), size = page.viewportSize(); await page.mouse.move(from.x + 40, from.y + 14); await page.mouse.down(); await page.mouse.move(from.x + 90, from.y + 40, { steps: 4 }); await page.mouse.move(size.width - 150, size.height * 0.3, { steps: 12 }); await wait(300); await page.mouse.up(); await wait(800); const out1 = await fig(), views = await page.evaluate(() => document.querySelectorAll(".tview").length);
  await page.evaluate(() => [...document.querySelectorAll(".tview")].pop()?.querySelector(".tv-x").click()); await wait(600); const back = (await figs()).filter(f => f.at === "chat").length; add("a drawing drags out as a card; closing the card puts it back in the chat", (await figs()).length === 3 && views === 1 && back === 3, [out1, views, back]);
  await send("Draw a full adder with logic gates."); await until(async () => (await figs()).length === 4); await wait(300); await key("Control+c"); await wait(2500); const cut = (await fig()).parts; await wait(800); add("stop ends a drawing half-way, and it stays", !(await here(el => el.classList.contains("busy"))) && cut < 100 && (await fig()).parts === cut, cut);

  const prefilled = async () => { await page.evaluate(() => window.ClerseMenu.open("home")); await wait(500); for (let i = 0; i < 3 && await page.evaluate(() => document.querySelector(".clf").dataset.ws) !== "demo"; i++) { await page.locator(".cm-tr", { hasText: "demo" }).first().click().catch(() => {}); await wait(900); } await reload(); await page.evaluate(() => { const L = window.__chats.list; window.__chats.select(L[0]); }); await wait(900);
    const cut = () => page.evaluate(() => { const r = document.querySelector(".psection:not(.dim)").getBoundingClientRect(); return r.right > innerWidth - 20; }); await page.keyboard.down("Control"); for (let i = 0; i < 8 && await cut(); i++) { await page.mouse.move(100, 280); await page.mouse.wheel(0, 40); await wait(150); } await page.keyboard.up("Control"); await wait(400); };   /* a narrow window: zoom out until the Views are in sight */

  {
  /* a View card on open canvas: no box, its full size in the hand, and letting go moves nothing. Every frame counts */
  await prefilled(); await page.evaluate(() => { window.__watch = f => { const L = window.__frames = [], step = () => { L.push(f()); if (window.__frames === L && L.length < 600) requestAnimationFrame(step); }; step(); }; window.__box = () => { const m = document.querySelector(".bmark"), cs = getComputedStyle(m); return cs.display === "none" ? 0 : +cs.opacity; };
    window.__at = e => { if (!e) return [0, 0, 0, 0, 0, 0]; const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height, getComputedStyle(e).opacity * 100, getComputedStyle(e.querySelector(".tp-body")).opacity * 100]; }; window.__card = [...document.querySelectorAll(".tview.insec:not(.dim)")].find(e => /note/.test(e.getAttribute("aria-label"))); });
  const grip = () => page.evaluate(() => { const r = window.__card.querySelector(".tf-head").getBoundingClientRect(); return [r.x + 30, r.y + r.height / 2]; }), frames = () => page.evaluate(() => { const L = window.__frames; window.__frames = null; return L; }), boxOn = () => page.evaluate(() => window.__box());
  const spread = L => Math.max(...L[0].map((_, i) => Math.max(...L.map(f => f[i])) - Math.min(...L.map(f => f[i])))), sect = await page.evaluate(() => { const r = document.querySelector(".psection:not(.dim)").getBoundingClientRect(); return [r.right, r.bottom]; }), open = [sect[0] - 260, sect[1] + 40];
  const take = async (to, steps = 12) => { const g = await grip(); await page.mouse.move(...g); await page.mouse.down(); await page.mouse.move(...to, { steps }); await wait(350); }, letGo = async () => { await page.evaluate(() => window.__watch(() => window.__at(window.__card))); await wait(60); await page.mouse.up(); await wait(700); return frames(); };
  await take(open); const tileBox = await boxOn(), L1 = await letGo(); add("a card pulled out to open canvas: no box, and it stays where it is let go", tileBox === 0 && L1.length > 5 && spread(L1) < 0.6, [tileBox, L1.length, spread(L1), L1[0], L1.at(-1)]);
  await page.evaluate(() => window.__watch(() => window.__box())); await take([open[0] - 60, open[1] + 12]); const seen = Math.max(...await frames()), L2 = await letGo(); add("a loose card moved: never a box, no jump", seen === 0 && Math.abs(L1.at(-1)[0] - L2.at(-1)[0] - 60) < 1 && L2.length > 5 && spread(L2) < 0.6, [seen, L2.length, spread(L2), L1.at(-1), L2.at(-1)]);
  const place = await page.evaluate(() => { const r = [...document.querySelectorAll(".tview.insec:not(.dim)")].find(e => e.offsetWidth).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height * 0.85]; }), wide = await page.evaluate(() => window.__card.getBoundingClientRect().width); await take(place); const over = [await boxOn(), await page.evaluate(() => window.__card.getBoundingClientRect().width)];
  await page.mouse.move(...open, { steps: 8 }); await wait(350); const away = [await boxOn(), await page.evaluate(() => window.__card.getBoundingClientRect().width)]; await page.mouse.move(...place, { steps: 8 }); await wait(350); await page.mouse.up(); await wait(1200);
  add("over a place to dock the box is there and the card is small; away from it neither; it docks", over[0] === 1 && over[1] < wide * 0.6 && away[0] === 0 && Math.abs(away[1] - wide) < 1 && await page.evaluate(() => window.__card.classList.contains("insec")), [wide, over, away]);
  for (let i = 0; i < 3; i++) { await key("u"); await wait(900); } const t0 = await page.evaluate(() => window.__at(window.__card)); await take(open); await key("Escape"); await page.mouse.up(); await wait(900); const t1 = await page.evaluate(() => window.__at(window.__card)); add("Esc puts a card back into its tile, at its size", spread([t0, t1]) < 0.6 && Math.abs(t0[2] - wide) > 5 && await page.evaluate(() => window.__card.classList.contains("insec")), [t0, t1]);
  { const m = await page.evaluate(() => { const M = window.__chats.cur.msgs, b = M.getBoundingClientRect(), r = [...M.querySelectorAll(":scope > .prose")].map(e => e.getBoundingClientRect()).find(r => r.height && r.top > b.top + 20 && r.bottom < b.bottom); return [r.x + 30, r.y + 5]; }); await page.keyboard.down("Control"); await page.mouse.move(...m); await page.mouse.down(); await page.mouse.move(...open, { steps: 12 }); await wait(400); const box = await boxOn();
    await page.evaluate(() => window.__watch(() => window.__at([...document.querySelectorAll(".tview.vcard")].pop()))); await wait(60); await page.mouse.up(); await page.keyboard.up("Control"); await wait(700); const L = await frames(); add("a reply pulled out to open canvas: no box, no jump, no flash", box === 0 && L.length > 5 && spread(L) < 0.6, [box, L.length, spread(L), L[0], L.at(-1)]); await blur(); await key("u"); await wait(900); }
  }
  return out;
};
