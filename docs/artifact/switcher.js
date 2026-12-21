/* Bottom bar: Clerse (= the UX version), Workhub (opens to Animation, Tour, Preview), then Blank/Prefilled and v0/UX.
   Deck and Before have no button (owner 2026-12-18); the deck still opens from a #slide-N link.
   Mouse for switching. Keyboard: the backtick key (`) shows or hides the bar, so the canvas can use the full height.
   Ignored while typing in a text field, and inside the frames too. The hidden state is kept across reloads.
   UX is the default on every load; a #slide-N link opens the deck. */
(() => {
  const H = 34;
  const css = document.createElement("style");
  css.textContent = `
    html:not([data-sw]) body { visibility: hidden; }   /* until the first screen is chosen, so the page behind never flashes */
    html { --sw-h: ${H}px; --bar-h: ${H}px; }
    html[data-bar="off"] { --bar-h: 0px; }
    html[data-bar="off"] .sw-bar { display: none; }
    .sw-bar { position: fixed; left: 0; right: 0; bottom: 0; height: ${H}px; z-index: 2147483647; display: flex; justify-content: center; align-items: center; gap: 4px;
      background: #141313; border-top: 1px solid #393736; font: 12.5px Geist, system-ui, sans-serif; }
    .sw-bar button { padding: 4px 14px; border: 0; border-radius: 7px; background: none; color: #A9A7A2; font: inherit; cursor: pointer; }
    .sw-bar button:hover { background: #292827; color: #ECEBE7; }
    .sw-bar button[aria-pressed="true"] { background: #2F221E; color: #F1E3C8; }
    body { padding-bottom: var(--bar-h) !important; }
    #deck, .cm-root { bottom: var(--bar-h) !important; }
    .navrow .tabs { display: none !important; }
    iframe[src="before.html"] { height: calc(100% - var(--bar-h)) !important; }
    html:not([data-sw="hub"]) iframe[src="before.html"] { display: none !important; }
    .sw-sep { width: 1px; height: 16px; margin: 0 8px; background: #393736; }
    .sw-slot { display: inline-grid; }   /* both groups share one cell, so opening Workhub swaps them and no button moves */
    .sw-slot > span { grid-area: 1 / 1; justify-self: start; display: flex; align-items: center; gap: 4px; }
    .sw-bar:not([data-wh="open"]) .sw-wh, .sw-bar[data-wh="open"] .sw-hub { visibility: hidden; }
    .sw-bar button:disabled { opacity: .35; cursor: default; background: none; }
    .sw-bar button[data-wh-btn] svg { width: 9px; height: 9px; margin-left: 6px; transition: transform .15s; }
    .sw-bar[data-wh="open"] button[data-wh-btn] svg { transform: rotate(90deg); }
    #sw-pv, #sw-tour, #sw-ux { position: fixed; left: 0; right: 0; top: 0; bottom: var(--bar-h); width: 100%; height: calc(100% - var(--bar-h)); border: 0; z-index: 2147483646; background: #131211; }
    html:not([data-sw="preview"]) #sw-pv, html:not([data-sw="tour"]) #sw-tour, html:not([data-sw="ux"]) #sw-ux { display: none; }
    .sw-hint { position: fixed; right: 12px; bottom: 9px; z-index: 2147483647; font: 12px Geist, system-ui, sans-serif; color: #A9A7A2; opacity: 0; transition: opacity .4s; pointer-events: none; }
    .sw-hint.on { opacity: .55; }`;
  document.head.appendChild(css);

  const bar = document.createElement("nav");
  bar.className = "sw-bar"; bar.setAttribute("aria-label", "Screens");
  /* data-m = the screen: "ux" = ux.html, "hub" = v0 (this page). The tour drives v0 through button[data-m="hub"], so that name stays.
     Demo/Blank/Prefilled mirrors #wsnav of the version on screen. */
  const WORKHUB = [["anim", "Animation", "Launch animation sheet"], ["tour", "Tour", "Walk through the deferred items"], ["preview", "Preview", "One-off design previews; they never change the Clerse screen"]];
  const btn = ([m, t, title]) => `<button type="button" data-m="${m}" title="${title}">${t}</button>`;
  bar.innerHTML = `<button type="button" data-m="ux" data-clerse>Clerse</button>`
    + `<button type="button" data-wh-btn aria-expanded="false" title="Animation, Tour, Preview">Workhub<svg viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 1l4 4-4 4"/></svg></button>`
    + `<span class="sw-slot"><span class="sw-wh"><span class="sw-sep"></span>${WORKHUB.map(btn).join("")}</span>`
    + `<span class="sw-hub"><span class="sw-sep"></span><button type="button" data-ws="demo" title="UX only: one branch, three Views">Demo</button><button type="button" data-ws="blank">Blank</button><button type="button" data-ws="filled">Prefilled</button>`
    + `<span class="sw-sep"></span>${btn(["hub", "v0", "The v0 version"])}${btn(["ux", "UX", "The UX version: the default"])}</span></span>`;
  const setWorkhub = open => { bar.dataset.wh = open ? "open" : ""; bar.querySelector("[data-wh-btn]").setAttribute("aria-expanded", open); };
  const wsDoc = () => bar.dataset.m === "hub" ? document : document.getElementById("sw-ux")?.contentDocument;
  const wsBtn = v => wsDoc()?.querySelector(`#wsnav [data-ws="${v}"]`);
  const syncMirror = () => bar.querySelectorAll("[data-ws]").forEach(b => {
    const o = wsBtn(b.dataset.ws);
    if (b.dataset.ws === "demo") b.disabled = !o;   /* v0 has no Demo workspace; dimmed, not removed, so v0 and UX stay put */
    b.setAttribute("aria-pressed", !!o && (o.getAttribute("aria-pressed") === "true" || o.getAttribute("aria-selected") === "true")); });

  /* Backtick toggles the bar. Keys typed into a field are left alone; a frame's keys are caught by its own window (see bindFrame) */
  const BAR_KEY = "clerse.bar";
  const hint = document.createElement("div");
  hint.className = "sw-hint"; hint.textContent = "` shows the bar"; hint.setAttribute("aria-hidden", "true");
  let hintTimer = 0;
  const setBar = (on, showHint) => {
    document.documentElement.dataset.bar = on ? "on" : "off";
    try { localStorage.setItem(BAR_KEY, on ? "on" : "off"); } catch (e) {}
    clearTimeout(hintTimer); hint.classList.toggle("on", !on && !!showHint);
    if (!on && showHint) hintTimer = setTimeout(() => hint.classList.remove("on"), 2500);
  };
  const isTyping = t => !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
  const onKey = e => {
    if (e.key !== "`" || e.repeat || e.ctrlKey || e.metaKey || e.altKey || isTyping(e.target)) return;
    e.preventDefault();
    setBar(document.documentElement.dataset.bar === "off", true);
  };
  const bindFrame = f => {   /* the frame's own window takes the key while it has focus; re-bound after each load of the frame */
    const attach = () => { try { f.contentWindow.addEventListener("keydown", onKey, true); } catch (e) {} };
    f.addEventListener("load", attach); attach();
  };

  const tab = t => { const b = document.querySelector(`.tabs button[data-tab="${t}"]`); if (b) b.click(); };
  const menu = (f, a) => { try { window.ClerseMenu && ClerseMenu[f](a); } catch (e) {} };
  const deck = f => { try { window.DECK && DECK[f](); } catch (e) {} };
  const FRAME = { ux: ["sw-ux", "ux.html", "UX concept"], preview: ["sw-pv", "previews.html", "Design previews"], tour: ["sw-tour", "tour.html", "Tour: deferred items"] };
  addEventListener("message", e => { if (e.source === document.getElementById("sw-tour")?.contentWindow && e.data?.sw === "hub") go("ux"); });   /* the tour's "Open Clerse" */
  const go = m => {
    bar.dataset.m = m; document.documentElement.dataset.sw = m; bar.querySelectorAll("button[data-m]").forEach(b => b.setAttribute("aria-pressed", b.dataset.m === m || (m === "hub" && "clerse" in b.dataset)));
    const inWh = WORKHUB.some(([k]) => k === m);
    setWorkhub(inWh); bar.querySelector("[data-wh-btn]").setAttribute("aria-pressed", inWh);
    if (m === "deck") { menu("close"); deck("show"); return; }
    deck("hide");
    if (/^#slide-/.test(location.hash)) history.replaceState(null, "", location.pathname + location.search);
    syncMirror();
    if (m === "hub") { tab("play"); menu("open", "home"); }
    else if (FRAME[m]) {   /* previews and the tour live in their own pages: own data, never the v0 screen; the frame is kept, so its state survives a trip to Clerse */
      menu("close");
      const [id, src, title] = FRAME[m];
      if (!document.getElementById(id)) { const f = document.createElement("iframe"); f.id = id; f.src = src; f.title = title; document.body.appendChild(f); bindFrame(f); f.addEventListener("load", () => setTimeout(syncMirror, 50)); }
      setTimeout(() => { const f = document.getElementById(id); try { f.contentWindow.focus(); } catch (e) {} }, 50);
    }
    else { menu("close"); tab("anim"); }
  };
  bar.addEventListener("click", e => {
    const b = e.target.closest("button"); if (!b) return;
    if (b.dataset.m) return go(b.dataset.m);
    if ("whBtn" in b.dataset) return setWorkhub(bar.dataset.wh !== "open");
    if (b.dataset.ws) { if (bar.dataset.m !== "hub") go("ux"); wsBtn(b.dataset.ws)?.click(); setTimeout(syncMirror, 50); }
  });

  addEventListener("keydown", onKey, true);
  /* after the page's own load handler has picked its tab */
  addEventListener("load", () => {
    let saved = null; try { saved = localStorage.getItem(BAR_KEY); } catch (e) {}
    setBar(saved !== "off", false);
    document.body.append(bar, hint);
    document.querySelectorAll("iframe").forEach(bindFrame);   /* the Before frame, already in the page */
    setTimeout(() => { go(/^#slide-\d+$/.test(location.hash) ? "deck" : "ux"); syncMirror(); }, 0);
  });
})();
