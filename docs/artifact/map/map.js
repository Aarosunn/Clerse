/* Draws the feature map and handles the mouse. The data is in map-data.js, the placing in map-layout.js, the demo scenes in
   map-demos.js, the mockups of planned items in map-mocks.js (may be missing), their pictures in pictures/.
   State: `open` (what is unfolded), `cam` (x, y, zoom), `filter` (the chosen version) and `used` (the demo that is large).
   Every window has one fixed place. A change of `open` goes through refresh(): it decides what is visible; then a glide
   fades windows and lines in or out. Opening and closing never moves the camera. Only you and Fit do,
   and a version's match that is off screen. Some windows share a place, so opening one can close another (see unfold). */
(() => {
  const DATA = window.CLERSE_MAP, L = window.ClerseMapLayout;
  const $ = id => document.getElementById(id);
  const view = $("view"), camEl = $("cam"), svg = $("lines");

  const MIN = 0.12, MAX = 2;     /* how far you can zoom yourself */
  const GLIDE = 320;             /* ms, as on the ux page */
  const DOT = 24;                /* the dot grid, as on the ux page */
  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  const esc = s => s.replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));

  /* ---------- the tree ---------- */
  const root = DATA.root, node = {}, kids = {}, parent = {};
  const kindOf = f => (f.in ? (f.in === "artifact" ? "art" : "built") : "plan");
  node[root.id] = { ...root, kind: "root" };
  DATA.areas.forEach(a => { node[a.id] = { ...a, kind: "area" }; parent[a.id] = root.id; });
  DATA.features.forEach(f => { node[f.id] = { ...f, kind: kindOf(f) }; parent[f.id] = f.parent; (kids[f.parent] ||= []).push(f.id); });
  /* An item with a scene is its demo: the window shows a picture instead of a text, and a click plays the scene on the live page.
     A mockup is a scene that adds something planned to that page. */
  const DEMOS = window.ClerseMapDemos, MOCKS = window.ClerseMapMocks;
  const scenes = DEMOS ? { ...MOCKS?.scenes, ...DEMOS.scenes } : {};
  Object.values(kids).forEach(list => list.sort((a, b) => !!scenes[b] - !!scenes[a]));   /* the demos stand nearest to their area */
  const tree = { root: root.id, areas: DATA.areas, kids };
  const inApp = f => f.in === "both" || f.in === "app";
  const versionOf = f => (f.ver || "v0.1.0");
  const hitsOf = v => DATA.features.filter(f => versionOf(f) === v).map(f => f.id);
  const under = id => (kids[id] || []).flatMap(k => [k, ...under(k)]);

  /* ---------- the windows, made once ---------- */
  const PLACE = { both: "In the artifact and the app", app: "In the app", artifact: "In the artifact" };
  const verText = v => (/^v/.test(v) ? `<span class="ver">${v}</span>` : v);
  const status = n => (n.in ? PLACE[n.in] + (n.ver ? ` · ${inApp(n) ? "" : "app: "}${verText(n.ver)}` : "") : n.ver === "idea" ? "Idea, not decided" : `Planned · ${verText(n.ver)}`);
  const count = list => { const made = list.filter(n => n.in).length; return `<span>${made} made, ${list.length - made} planned</span>`; };
  const CHEVRON = '<svg viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 1l4 4-4 4"/></svg>';
  const more = n => {
    const list = kids[n.id] || [], c = list.length;
    return c ? `<button type="button" class="more">${c} ${list.every(k => !node[k].in) ? (c > 1 ? "plans" : "plan") : "more"}${CHEVRON}</button>` : "";
  };
  const foot = n => {
    if (n.kind === "root") return count(DATA.features);
    if (n.kind === "area") return `${count(under(n.id).map(k => node[k]))}<button type="button" class="more" aria-label="Unfold ${esc(n.name)}">${CHEVRON}</button>`;
    return `<i class="dot"></i><span>${status(n)}</span>${more(n)}`;
  };
  const BORDER = 2, TAB = 26, page = DEMOS?.size || { w: 1280, h: 800 };   /* a normal window's border and tab, and the live page's size */
  const mockWord = n => (inApp(n) ? "Mockup" : "Planned, mockup");   /* a mockup may outlive the plan: the real thing looks different */
  const mock = n => `<span class="mock">${mockWord(n)}</span>`;
  const PLAY = '<i class="play"><svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M8 5.5v13l11-6.5z"/></svg></i>';
  const picture = id => `pictures/${id}.webp`;   /* taken by pictures/capture.cjs */
  const tabHtml = (name, extra = "") => `<div class="tab"><svg aria-hidden="true"><path/></svg><b>${esc(name)}</b>${extra}</div>`;
  const winHtml = n => {
    const s = scenes[n.id], show = s
      ? `<button type="button" class="shot" aria-label="Play: ${esc(s.title || n.name)}"><img src="${picture(n.id)}" alt="" width="${page.w}" height="${page.h}" draggable="false">${PLAY}</button>`
      : `<p>${esc(n.text)}</p>`;
    return tabHtml(n.name, s?.planned ? mock(n) : "") + `<div class="body">${show}<div class="foot">${foot(n)}</div></div>`;
  };
  const el = {}, line = {};
  Object.values(node).forEach(n => {
    const e = document.createElement("section");
    e.className = `win ${n.kind}${kids[n.id] || n.kind === "root" ? " kids" : ""}${scenes[n.id] ? " demo" : ""}`;
    e.dataset.id = n.id;
    e.style.width = (n.kind === "root" ? L.ROOT_W : scenes[n.id] ? L.DEMO_W : L.W) + "px";
    e.innerHTML = winHtml(n);
    camEl.appendChild(e);
    el[n.id] = e;
    if (n.kind !== "root") line[n.id] = svg.appendChild(document.createElementNS("http://www.w3.org/2000/svg", "path"));
  });

  /* The tab's outline, drawn for its real width (ux page: the same curve), larger for the higher tabs. */
  const drawTab = tab => {
    const k = tab.offsetHeight / TAB, w = tab.offsetWidth / k, h = TAB + 1, p = tab.querySelector("path");
    p.setAttribute("transform", `scale(${k})`);
    p.setAttribute("d", `M0 ${h}V6Q0 0 6 0H${w - 64}C${w - 49} 0 ${w - 44} 5.5 ${w - 39} 13S${w - 27} 26 ${w - 10} 26`);
  };
  /* Heights depend on how the text wraps, so they are measured, all windows at once; then every window and line gets its place. */
  let spot = {}, rivals = {};
  const measure = () => {
    const size = {};
    Object.values(el).forEach(e => e.classList.remove("gone"));
    Object.entries(el).forEach(([id, e]) => {
      size[id] = { w: e.offsetWidth, h: e.offsetHeight };
      drawTab(e.querySelector(".tab"));
    });
    const placed = L.place(tree, id => size[id]);
    spot = placed.win; rivals = placed.rivals;
    Object.entries(el).forEach(([id, e]) => { e.style.transform = `translate(${spot[id].x}px, ${spot[id].y}px)`; });
    Object.entries(placed.line).forEach(([id, pts]) => line[id].setAttribute("d", L.path(pts)));
  };

  /* ---------- state ---------- */
  let open = new Set(), filter = null, before = null, hits = [], at = 0;
  let cam = { x: 0, y: 0, z: 1 };
  let visible = new Set();       /* what should be on the page now */
  const alpha = {};              /* id -> 0..1, how far a window has faded in */

  /* ---------- drawing ---------- */
  const drawCam = () => {
    camEl.style.transform = `translate(${cam.x}px, ${cam.y}px) scale(${cam.z})`;
    let g = DOT * cam.z; while (g < 11) g *= 2;   /* zoomed far out, every second dot is enough */
    view.style.backgroundSize = `${g}px ${g}px`;
    view.style.backgroundPosition = `${cam.x + g / 2}px ${cam.y + g / 2}px`;
    $("pct").textContent = Math.round(cam.z * 100) + "%";
  };
  const drawFade = id => {
    const a = alpha[id] || 0;
    [el[id], line[id]].forEach(e => { if (e) e.style.opacity = a < 1 ? a : ""; });
    el[id].classList.toggle("gone", !a);
    if (line[id]) line[id].style.display = a ? "" : "none";
  };
  const draw = () => { Object.keys(el).forEach(drawFade); drawCam(); };
  /* Lines share their first stretch, so solid ones go over dashed ones and lit ones on top. */
  const orderLines = () => {
    const isLit = id => !!filter && (hits.includes(id) || under(id).some(k => hits.includes(k)));
    const rank = id => (isLit(id) ? 2 : 0) + (node[id].kind === "plan" ? 0 : 1);
    Object.keys(line).sort((a, b) => rank(a) - rank(b)).forEach(id => {
      line[id].setAttribute("class", (node[id].kind === "plan" ? "plan" : "") + (isLit(id) ? " lit" : ""));
      svg.appendChild(line[id]);
    });
  };

  /* ---------- the glide ---------- */
  let raf = 0;
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  const ease = t => 1 - (1 - t) ** 3;
  const mix = (a, b, k) => a + (b - a) * k;
  /* The camera goes to `to`; windows and lines only fade, in or out, where they are. It also leaves a demo you are in. */
  const glide = (to = cam) => {
    leave();
    cancelAnimationFrame(raf);
    const a0 = { ...alpha }, c0 = cam, t0 = performance.now();
    const step = t => {
      const k = still.matches ? 1 : clamp((t - t0) / GLIDE, 0, 1), e = ease(k);
      Object.keys(el).forEach(id => { alpha[id] = mix(a0[id] || 0, visible.has(id) ? 1 : 0, visible.has(id) ? k : Math.min(1, k / 0.4)); });
      cam = { x: mix(c0.x, to.x, e), y: mix(c0.y, to.y, e), z: mix(c0.z, to.z, e) };
      draw();
      if (k < 1) raf = requestAnimationFrame(step);
    };
    step(t0);   /* asks for the next frame itself; only one loop may run, or the cancel above misses the other */
  };
  /* At once, without a glide. It finishes a running one, so that cannot fight the hand. */
  const jump = to => {
    cancelAnimationFrame(raf);
    Object.keys(el).forEach(id => { alpha[id] = visible.has(id) ? 1 : 0; });
    cam = to; draw();
  };
  const byHand = to => { leave(); jump(to); };

  /* ---------- the camera ---------- */
  /* the part of the page the bars leave free */
  const free = () => {
    const t = document.querySelector(".bar.top").offsetHeight + 18, b = 44 + 16, s = 24;
    return { x: s, y: t, w: view.clientWidth - 2 * s, h: view.clientHeight - t - b };
  };
  const centred = (r, z) => { const f = free(); return { z, x: f.x + f.w / 2 - (r.x + r.w / 2) * z, y: f.y + f.h / 2 - (r.y + r.h / 2) * z }; };
  const fitZoom = r => { const f = free(); return Math.min(1, f.w / r.w, f.h / r.h); };
  /* The opening view: the root and the areas, whatever is open. */
  const overview = () => { const r = L.bounds([root, ...DATA.areas].map(n => spot[n.id])); return centred(r, fitZoom(r)); };
  /* The view as it is, shifted only as far as needed to bring `r` on screen. */
  const camShow = r => {
    const f = free(), x = r.x * cam.z + cam.x, y = r.y * cam.z + cam.y;
    return { z: cam.z, x: cam.x + Math.max(0, f.x - x) - Math.max(0, x + r.w * cam.z - f.x - f.w), y: cam.y + Math.max(0, f.y - y) - Math.max(0, y + r.h * cam.z - f.y - f.h) };
  };
  const zoomAt = (z, px, py) => {
    z = clamp(z, MIN, MAX);
    const k = z / cam.z;
    return { z, x: px - (px - cam.x) * k, y: py - (py - cam.y) * k };
  };
  const zoomBy = k => { const f = free(); glide(zoomAt(cam.z * k, f.x + f.w / 2, f.y + f.h / 2)); };

  /* ---------- the demos ---------- */
  /* The large window: one for all demos. It lies over the free part of the page, while the map behind it stays put. It holds the
     only live page, made when the first demo opens and kept, so the next ones start at once. Until the scene plays, its picture
     lies on top. */
  const large = document.createElement("div");
  large.id = "large";
  large.innerHTML = tabHtml("", '<span class="mock"></span>' + '<button type="button" class="replay">Replay</button><button type="button" class="close">Close</button>')
    + `<div class="body" style="width:${page.w + 2 * BORDER}px;height:${page.h + 2 * BORDER}px"><img alt=""><span class="wait">Loading</span></div>`;
  view.appendChild(large);
  let inner = null, ready = false;   /* the live page, and can scenes play on it */
  let used = null;                   /* the item whose demo is large */
  let run = 0;                       /* number of the newest play */
  const warn = err => console.warn("Feature map demo:", err);
  const makeFrame = () => {
    inner = document.createElement("iframe");
    inner.title = "Live demo";
    inner.addEventListener("load", async () => {
      try { await DEMOS.prepare(inner.contentWindow); } catch (err) { warn(err); large.querySelector(".wait").textContent = "The demo did not load"; return; }
      ready = true;
      play();
    }, { once: true });
    inner.src = DEMOS.page;
    large.querySelector(".body").prepend(inner);
  };
  /* Ends the scene that runs and takes a mockup's additions off the page again. */
  const halt = async () => {
    if (!ready) return;
    try { await MOCKS?.clean(inner.contentWindow); } catch (err) { warn(err); }
    try { await DEMOS.stop(inner.contentWindow); } catch (err) { warn(err); }
  };
  const play = async () => {
    if (!ready || !used) return;
    const mine = ++run, live = () => run === mine;
    await halt();
    if (!live()) return;
    const scene = scenes[used].play(inner.contentWindow, live);   /* it has set the page back to its start when this returns */
    large.classList.add("live");
    try { await scene; } catch (err) { warn(err); }
  };
  const putLarge = (x, y, k) => { large.style.transform = `translate(${x}px, ${y}px) scale(${k})`; };
  const placeLarge = () => {
    const f = free(), w = page.w + 2 * BORDER, h = page.h + 2 * BORDER + TAB, k = Math.min(f.w / w, f.h / h);
    putLarge(f.x + (f.w - w * k) / 2, f.y + (f.h - h * k) / 2, k);
  };
  const enter = id => {
    jump(cam);
    used = id;
    large.querySelector("b").textContent = node[id].name;
    large.querySelector(".mock").hidden = !scenes[id].planned;
    large.querySelector(".mock").textContent = mockWord(node[id]);
    large.querySelector("img").src = picture(id);
    drawTab(large.querySelector(".tab"));
    /* it grows out of the picture that was clicked */
    const r = el[id].querySelector("img").getBoundingClientRect(), k = r.width / page.w;
    large.classList.remove("moving");
    putLarge(r.left - BORDER * k, r.top - (TAB + BORDER) * k, k);
    void large.offsetWidth;
    large.classList.add("on", "moving");
    el[id].classList.add("away"); camEl.classList.add("dim");   /* it has become the large window; the rest of the map steps back */
    placeLarge();
    if (inner) play(); else makeFrame();
  };
  const leave = () => {
    if (!used) return;
    el[used].classList.remove("away"); camEl.classList.remove("dim");
    used = null; run++; halt();
    large.classList.remove("on", "live");
    inner.blur();   /* the keys belong to the map's page again */
  };

  /* ---------- unfolding ---------- */
  /* What is visible and how it is marked; the caller glides afterwards. */
  const refresh = () => {
    visible = new Set([root.id]);
    const add = id => {
      visible.add(id);
      if (open.has(id)) (kids[id] || []).forEach(add);
    };
    DATA.areas.forEach(a => add(a.id));
    Object.entries(el).forEach(([id, e]) => {
      e.classList.toggle("open", open.has(id));
      e.classList.toggle("hit", hits.includes(id));
      e.classList.toggle("now", !!filter && hits[at] === id);
      e.classList.toggle("way", !!filter && !hits.includes(id) && under(id).concat(id === root.id ? hits : []).some(k => hits.includes(k)));
    });
    document.body.classList.toggle("filtering", !!filter);
    orderLines();
  };
  /* What is open and in the way of the children of `id` (map-layout.js). */
  const inTheWay = id => [...open].filter(o => rivals[id].has(o));
  /* Whatever is unfolded below it closes too, so opening something only ever shows its own children. */
  const fold = id => [id, ...under(id)].forEach(k => open.delete(k));
  const unfold = id => { inTheWay(id).forEach(fold); open.add(id); };
  const toggle = id => {
    if (id === root.id) open.clear(); else if (open.has(id)) fold(id); else unfold(id);
    refresh();
    glide();   /* only fades: the camera stays where it is */
  };

  /* ---------- the version filter ---------- */
  /* Unfold the way to match number `at`, then to as many of the next ones as fit beside it. */
  const openHits = () => {
    open = new Set();
    hits.forEach((_, i) => {
      const way = []; for (let p = parent[hits[(at + i) % hits.length]]; p !== root.id; p = parent[p]) way.push(p);
      if (!way.some(p => inTheWay(p).length)) way.forEach(p => open.add(p));
    });
  };
  const showHit = () => { openHits(); refresh(); showFilter(); glide(camShow(spot[hits[at]])); };
  const setFilter = v => {
    if (v && !filter) before = open;   /* comes back on clear */
    filter = v; at = 0; hits = v ? hitsOf(v) : [];
    if (v) return showHit();
    open = before; before = null;
    refresh(); showFilter(); glide();
  };
  const step = d => { at = (at + d + hits.length) % hits.length; showHit(); };
  const showFilter = () => {
    document.querySelectorAll("#chips button").forEach(b => b.setAttribute("aria-pressed", b.dataset.v === filter));
    $("step").hidden = !filter;
    if (filter) $("count").textContent = `${at + 1} of ${hits.length}`;
  };
  $("chips").innerHTML = DATA.versions.map(v => `<button type="button" data-v="${v}" aria-pressed="false">${v === "v0.1.0" ? "v0.1.0 built" : v}<i>${hitsOf(v).length}</i></button>`).join("");
  $("chips").addEventListener("click", e => { const b = e.target.closest("button"); if (b) setFilter(b.dataset.v === filter ? null : b.dataset.v); });
  $("prev").onclick = () => step(-1);
  $("next").onclick = () => step(1);
  $("clear").onclick = () => setFilter(null);

  /* ---------- mouse and touch ---------- */
  const SLOP = 4;                 /* px a press may wander and still be a click */
  const held = new Map();         /* pointers that are down: id -> [x, y] */
  let moved = false;
  const centre = () => { const p = [...held.values()]; return [p.reduce((s, q) => s + q[0], 0) / p.length, p.reduce((s, q) => s + q[1], 0) / p.length]; };
  const spread = () => { const p = [...held.values()]; return p.length > 1 ? Math.hypot(p[0][0] - p[1][0], p[0][1] - p[1][1]) : 0; };
  let from = null;
  view.addEventListener("pointerdown", e => {
    if (e.button > 1) return;
    if (!held.size) { moved = false; from = [e.clientX, e.clientY]; }
    held.set(e.pointerId, [e.clientX, e.clientY]);
  });
  view.addEventListener("pointermove", e => {
    if (!held.has(e.pointerId)) return;
    const [x0, y0] = centre(), s0 = spread();
    if (!moved && held.size < 2 && Math.hypot(e.clientX - from[0], e.clientY - from[1]) < SLOP) return;
    if (!moved) { moved = true; view.classList.add("panning"); }
    if (!view.hasPointerCapture(e.pointerId)) view.setPointerCapture(e.pointerId);   /* only once it is a drag: a captured press would lose its click */
    held.set(e.pointerId, [e.clientX, e.clientY]);
    const [x1, y1] = centre(), s1 = spread();
    const to = s0 && s1 ? zoomAt(cam.z * s1 / s0, x0, y0) : { ...cam };
    byHand({ z: to.z, x: to.x + x1 - x0, y: to.y + y1 - y0 });
  });
  const release = e => { held.delete(e.pointerId); if (!held.size) view.classList.remove("panning"); };
  view.addEventListener("pointerup", release);
  view.addEventListener("pointercancel", release);
  view.addEventListener("click", e => {
    const on = s => e.target.closest(s), w = on(".win.kids, .win.demo"), drag = moved;
    moved = false;
    if (drag) return;
    if (used) { if (on(".replay")) play(); else if (on(".close") || !on("#large")) leave(); }   /* a click beside the large demo closes it */
    else if (w) (w.matches(".demo") && !on(".more") ? enter : toggle)(w.dataset.id);
  });
  view.addEventListener("wheel", e => {
    e.preventDefault();
    const px = e.deltaMode === 1 ? 16 : 1;   /* a wheel that counts in lines */
    /* a touchpad pinch arrives as ctrl + wheel, too; the cap keeps one wheel notch to a small step */
    if (e.ctrlKey || e.metaKey) return byHand(zoomAt(cam.z * Math.exp(-clamp(e.deltaY * px, -50, 50) * 0.005), e.clientX, e.clientY));
    const sideways = e.shiftKey && !e.deltaX;
    byHand({ z: cam.z, x: cam.x - (sideways ? e.deltaY : e.deltaX) * px, y: cam.y - (sideways ? 0 : e.deltaY) * px });
  }, { passive: false });
  document.addEventListener("wheel", e => { if (e.ctrlKey) e.preventDefault(); }, { passive: false });   /* over the bars: do not zoom the browser page */

  $("out").onclick = () => zoomBy(1 / 1.2);
  $("in").onclick = () => zoomBy(1.2);
  $("pct").onclick = () => zoomBy(1 / cam.z);
  $("fit").onclick = () => glide(overview());

  /* ---------- start ---------- */
  /* The shell may hide this page. Nothing can be measured or fitted then, so it waits until the page has a size again. */
  let measured = false, width = 0;
  const settle = () => {
    const w = view.clientWidth; if (!w) return;
    const fresh = !measured || w !== width; width = w;
    if (!measured) { measure(); refresh(); measured = true; }
    jump(!used && fresh && !open.size && !filter ? overview() : cam);
    if (used) placeLarge();
  };
  settle();
  document.fonts?.ready.then(() => { measured = false; settle(); });   /* the web fonts change how text wraps: measure once more */
  new ResizeObserver(settle).observe(view);
})();
