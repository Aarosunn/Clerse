/* The shell. Bottom bar: Clerse (= the default version), Workhub (opens to Animation, Tour, Preview, Feature map), then Blank/Prefilled and the versions.
   Every screen is its own page in a frame; the frame is kept, so its state survives a trip to another screen.
   The deck has no button (owner 2026-12-18); it opens from a #slide-N link.
   Mouse for switching. Keyboard: the backtick key (`) shows or hides the bar, so the canvas can use the full height.
   Ignored while typing in a text field, and inside the frames too. The hidden state is kept across reloads.
   DEFAULT opens on every load; a #slide-N link opens the deck. */
(() => {
  /* The versions, in bar order: [id, label, folder in versions/, tooltip, hidden]. A new iteration = copy a folder and add its line here.
     hidden = no button in the bar, the page is only kept for history; delete the word to bring the button back.
     "hub" = v0: its page also holds the Animation sheet, which the tour finds through the frame #sw-hub, so that id stays. */
  const VERSIONS = [
    ["before", "Before", "before", "The frozen snapshot from before v0", "hidden"],
    ["hub", "v0", "v0", "The v0 version", "hidden"],
    ["ux", "UX", "ux", "The UX version: the page v3 grew from"],
    ["v3", "v3", "v3", "The app as it is in v0.2.0, plus drawings in the chat: open the canvas called drawings"],
  ];
  const DEFAULT = "v3";
  const WORKHUB = [["anim", "Animation", "Launch animation sheet"], ["tour", "Tour", "Your review list: what to decide and what to test by hand"], ["preview", "Preview", "One-off design previews; they never change the Clerse screen"], ["map", "Feature map", "Every feature and plan on one canvas"]];
  /* screen -> [frame id, page]. Animation is a sheet inside v0's page, so the two share a frame and the hash picks. */
  const FRAME = {
    anim: ["sw-hub", "versions/v0/index.html#animation"],
    tour: ["sw-tour", "tour/tour.html"],
    preview: ["sw-preview", "preview/previews.html"],
    map: ["sw-map", "map/map.html"],
  };
  VERSIONS.forEach(([m, , dir]) => { FRAME[m] = ["sw-" + m, `versions/${dir}/index.html#playground`]; });
  const TITLE = Object.fromEntries([...VERSIONS, ...WORKHUB].map(([m, t]) => [m, t]));
  const isVersion = m => VERSIONS.some(([k]) => k === m);
  const SLIDE = /^#slide-\d+$/;

  const H = 34;
  const css = document.createElement("style");
  css.textContent = `
    html { --bar-h: ${H}px; }
    html[data-bar="off"] { --bar-h: 0px; }
    html[data-bar="off"] .sw-bar { display: none; }
    .sw-bar { position: fixed; left: 0; right: 0; bottom: 0; height: ${H}px; box-sizing: border-box; z-index: 2; display: flex; justify-content: center; align-items: center; gap: 4px;
      background: #141313; border-top: 1px solid #393736; font: 12.5px Geist, system-ui, sans-serif; }
    .sw-bar button { padding: 4px 14px; border: 0; border-radius: 7px; background: none; color: #A9A7A2; font: inherit; cursor: pointer; }
    .sw-bar button:hover { background: #292827; color: #ECEBE7; }
    .sw-bar button[aria-pressed="true"] { background: #2F221E; color: #F1E3C8; }
    .sw-sep { width: 1px; height: 16px; margin: 0 8px; background: #393736; }
    .sw-slot { display: inline-grid; }   /* both groups share one cell, so opening Workhub swaps them and no button moves */
    .sw-slot > span { grid-area: 1 / 1; justify-self: start; display: flex; align-items: center; gap: 4px; }
    .sw-bar:not([data-wh="open"]) .sw-wh, .sw-bar[data-wh="open"] .sw-hub { visibility: hidden; }
    .sw-bar button[data-wh-btn] svg { width: 9px; height: 9px; margin-left: 6px; transition: transform .15s; }
    .sw-bar[data-wh="open"] button[data-wh-btn] svg { transform: rotate(90deg); }
    .sw-frame { position: fixed; left: 0; top: 0; width: 100%; height: calc(100% - var(--bar-h)); border: 0; background: #131211; }
    .sw-frame:not(.on) { display: none; }
    .sw-hint { position: fixed; right: 12px; bottom: 9px; z-index: 2; font: 12px Geist, system-ui, sans-serif; color: #A9A7A2; opacity: 0; transition: opacity .4s; pointer-events: none; }
    .sw-hint.on { opacity: .55; }`;
  document.head.appendChild(css);

  const bar = document.createElement("nav");
  bar.className = "sw-bar"; bar.setAttribute("aria-label", "Screens");
  /* data-m = the screen. Blank/Prefilled mirrors #wsnav of the version on screen. */
  const btn = ([m, t, , title]) => `<button type="button" data-m="${m}" title="${title}">${t}</button>`;
  bar.innerHTML = `<button type="button" data-m="${DEFAULT}" data-clerse>Clerse</button>`
    + `<button type="button" data-wh-btn aria-expanded="false" title="Animation, Tour, Preview, Feature map">Workhub<svg viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 1l4 4-4 4"/></svg></button>`
    + `<span class="sw-slot"><span class="sw-wh"><span class="sw-sep"></span>${WORKHUB.map(([m, t, title]) => btn([m, t, , title])).join("")}</span>`
    + `<span class="sw-hub"><span class="sw-sep"></span><button type="button" data-ws="blank">Blank</button><button type="button" data-ws="filled">Prefilled</button>`
    + `<span class="sw-sep"></span>${VERSIONS.filter(v => v[4] !== "hidden").map(btn).join("")}</span></span>`;
  const setWorkhub = open => { bar.dataset.wh = open ? "open" : ""; bar.querySelector("[data-wh-btn]").setAttribute("aria-expanded", open); };
  const wsBtn = v => document.getElementById("sw-" + (isVersion(bar.dataset.m) ? bar.dataset.m : DEFAULT))?.contentDocument?.querySelector(`#wsnav [data-ws="${v}"]`);
  const syncMirror = () => bar.querySelectorAll("[data-ws]").forEach(b => {
    const o = wsBtn(b.dataset.ws);
    b.setAttribute("aria-pressed", !!o && (o.getAttribute("aria-pressed") === "true" || o.getAttribute("aria-selected") === "true")); });

  /* Backtick toggles the bar. Keys typed into a field are left alone; a frame's keys are caught by its own window (see open) */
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

  /* show a screen's frame, made on its first visit */
  const open = (id, src, title) => {
    let f = document.getElementById(id);
    if (!f) {
      f = document.createElement("iframe"); f.id = id; f.className = "sw-frame"; f.title = title; f.allow = "fullscreen"; f.src = src;
      f.addEventListener("load", () => {   /* bound on load only: Chrome drops keys for a listener that was already on the frame's empty first page */
        try { f.contentWindow.addEventListener("keydown", onKey, true); } catch (e) {}
        setTimeout(syncMirror, 50);
      });
      document.body.appendChild(f);
    } else if (src.includes("#")) f.contentWindow.location.replace(new URL(src, location.href));   /* same page, so this only moves its hash */
    document.querySelectorAll(".sw-frame").forEach(o => o.classList.toggle("on", o === f));
    setTimeout(() => f.contentWindow.focus(), 50);
    return f;
  };
  const go = m => {
    bar.dataset.m = m; document.documentElement.dataset.sw = m;
    bar.querySelectorAll("button[data-m]").forEach(b => b.setAttribute("aria-pressed", "clerse" in b.dataset ? isVersion(m) : b.dataset.m === m));
    const inWh = WORKHUB.some(([k]) => k === m);
    setWorkhub(inWh); bar.querySelector("[data-wh-btn]").setAttribute("aria-pressed", inWh);
    if (m === "deck") { open("sw-deck", "deck/demo/index.html" + location.search + location.hash, "Deck"); return; }
    if (SLIDE.test(location.hash)) history.replaceState(null, "", location.pathname + location.search);
    const f = open(...FRAME[m], TITLE[m]);
    if (m === "hub") try { f.contentWindow.ClerseMenu?.open("home"); } catch (e) {}   /* v0 opens on Home on every visit */
    syncMirror();
  };
  bar.addEventListener("click", e => {
    const b = e.target.closest("button"); if (!b) return;
    if (b.dataset.m) return go(b.dataset.m);
    if ("whBtn" in b.dataset) return setWorkhub(bar.dataset.wh !== "open");
    if (b.dataset.ws) { if (!isVersion(bar.dataset.m)) go(DEFAULT); wsBtn(b.dataset.ws)?.click(); setTimeout(syncMirror, 50); }
  });
  /* the deck reports its slide, so the address bar always holds a link to it */
  addEventListener("message", e => {
    if (e.data?.sw === "slide" && bar.dataset.m === "deck" && e.source === document.getElementById("sw-deck").contentWindow) history.replaceState(null, "", "#slide-" + e.data.n);
  });
  addEventListener("hashchange", () => { if (SLIDE.test(location.hash)) go("deck"); });
  addEventListener("keydown", onKey, true);

  let saved = null; try { saved = localStorage.getItem(BAR_KEY); } catch (e) {}
  setBar(saved !== "off", false);
  document.body.append(bar, hint);
  go(SLIDE.test(location.hash) ? "deck" : DEFAULT);
})();
