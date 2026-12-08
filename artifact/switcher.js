/* Bottom bar: switch between the deck, the Hub (the app preview) and the launch animation sheet.
   Mouse only, no key. Hub is the default; a #slide-N link opens the deck. */
(() => {
  const H = 34;
  const css = document.createElement("style");
  css.textContent = `
    .sw-bar { position: fixed; left: 0; right: 0; bottom: 0; height: ${H}px; z-index: 2147483647; display: flex; justify-content: center; align-items: center; gap: 4px;
      background: #141313; border-top: 1px solid #393736; font: 12.5px Geist, system-ui, sans-serif; }
    .sw-bar button { padding: 4px 14px; border: 0; border-radius: 7px; background: none; color: #A9A7A2; font: inherit; cursor: pointer; }
    .sw-bar button:hover { background: #292827; color: #ECEBE7; }
    .sw-bar button[aria-pressed="true"] { background: #2F221E; color: #F1E3C8; }
    html { --sw-h: ${H}px; }
    body { padding-bottom: ${H}px !important; }
    #deck, .cm-root { bottom: ${H}px !important; }
    .navrow .tabs { display: none !important; }
    iframe[src="before.html"] { height: calc(100% - ${H}px) !important; }
    html:not([data-sw="hub"]) iframe[src="before.html"] { display: none !important; }
    .sw-sep { width: 1px; height: 16px; margin: 0 8px; background: #393736; }
    .sw-bar .sw-hub { display: contents; }
    .sw-bar:not([data-m="hub"]) .sw-hub { display: none; }
    #sw-pv, #sw-tour { position: fixed; left: 0; right: 0; top: 0; bottom: ${H}px; width: 100%; height: calc(100% - ${H}px); border: 0; z-index: 2147483646; background: #131211; }
    html:not([data-sw="preview"]) #sw-pv, html:not([data-sw="tour"]) #sw-tour { display: none; }`;
  document.head.appendChild(css);

  const bar = document.createElement("nav");
  bar.className = "sw-bar"; bar.setAttribute("aria-label", "Screens");
  const MODES = [["deck", "Deck"], ["hub", "Clerse"], ["anim", "Animation"]];
  /* Tour: the owner's walk through the deferred items (tour.html). Hub only: mirrors of the page's Blank/Prefilled and Before/v0: "Before" = before.html, a frozen snapshot of the preview on 2026-12-04; v0 = this live page (the page's own After), where every change goes */
  const MIRROR = [["#wsnav", "ws", [["blank", "Blank"], ["filled", "Prefilled"]]], ["#ba-seg", "v", [["before", "Before"], ["after", "v0"]]]];
  bar.innerHTML = MODES.map(([m, t]) => `<button type="button" data-m="${m}">${t}</button>`).join("")
    + `<button type="button" data-m="tour" title="Walk through the deferred items">Tour</button>`
    + `<button type="button" data-m="preview" title="One-off design previews; they never change the Clerse screen">Preview</button>`
    + `<span class="sw-hub">${MIRROR.map(([, k, opts]) => `<span class="sw-sep"></span>` + opts.map(([v, t]) => `<button type="button" data-${k}="${v}">${t}</button>`).join("")).join("")}`
    + `</span>`;
  /* Blank/Prefilled acts on the version on screen: the frozen Before frame when it is shown, else this page */
  const docFor = k => { const f = document.querySelector('iframe[src="before.html"]'); return k === "ws" && f && f.style.display !== "none" && f.contentDocument ? f.contentDocument : document; };
  const syncMirror = () => MIRROR.forEach(([sel, k]) => bar.querySelectorAll(`[data-${k}]`).forEach(b => {
    const o = docFor(k).querySelector(`${sel} [data-${k}="${b.dataset[k]}"]`);
    b.setAttribute("aria-pressed", !!o && (o.getAttribute("aria-pressed") === "true" || o.getAttribute("aria-selected") === "true")); }));

  const tab = t => { const b = document.querySelector(`.tabs button[data-tab="${t}"]`); if (b) b.click(); };
  const menu = (f, a) => { try { window.ClerseMenu && ClerseMenu[f](a); } catch (e) {} };
  const deck = f => { try { window.DECK && DECK[f](); } catch (e) {} };
  const FRAME = { preview: ["sw-pv", "previews.html", "Design previews"], tour: ["sw-tour", "tour.html", "Tour: deferred items"] };
  addEventListener("message", e => { if (e.source === document.getElementById("sw-tour")?.contentWindow && e.data?.sw === "hub") go("hub"); });   /* the tour's "Open Clerse" */
  const go = m => {
    bar.dataset.m = m; document.documentElement.dataset.sw = m; bar.querySelectorAll("button[data-m]").forEach(b => b.setAttribute("aria-pressed", b.dataset.m === m));
    if (m === "deck") { menu("close"); deck("show"); return; }
    deck("hide");
    if (/^#slide-/.test(location.hash)) history.replaceState(null, "", location.pathname + location.search);
    if (m === "hub") { tab("play"); menu("open", "home"); }
    else if (FRAME[m]) {   /* previews and the tour live in their own pages: own data, never the v0 screen; the frame is kept, so its state survives a trip to Clerse */
      menu("close");
      const [id, src, title] = FRAME[m];
      if (!document.getElementById(id)) { const f = document.createElement("iframe"); f.id = id; f.src = src; f.title = title; document.body.appendChild(f); }
      setTimeout(() => { const f = document.getElementById(id); try { f.contentWindow.focus(); } catch (e) {} }, 50);
    }
    else { menu("close"); tab("anim"); }
  };
  bar.addEventListener("click", e => {
    const b = e.target.closest("button"); if (!b) return;
    if (b.dataset.m) return go(b.dataset.m);
    const hit = MIRROR.find(([, k]) => b.dataset[k]);
    if (hit) { const o = docFor(hit[1]).querySelector(`${hit[0]} [data-${hit[1]}="${b.dataset[hit[1]]}"]`); if (o) o.click(); setTimeout(syncMirror, 50); }
  });

  /* after the page's own load handler has picked its tab */
  addEventListener("load", () => { document.body.appendChild(bar); setTimeout(() => { go(/^#slide-\d+$/.test(location.hash) ? "deck" : "hub"); syncMirror(); }, 0); });
})();
