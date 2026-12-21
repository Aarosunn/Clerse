/* Draws the feature map and handles the mouse. The data is in map-data.js, the placing in map-layout.js, the demo scenes in
   map-demos.js, the mockups of planned items in map-mocks.js (may be missing).
   State: `open` (what is unfolded), `cam` (x, y, zoom), `filter` (the chosen version) and the demo in use.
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
  /* A feature with a scene gets a demo window as its first child. It is no feature: it counts nowhere and no version lights it.
     A mockup is a scene that adds something planned to the same live page. */
  const DEMOS = window.ClerseMapDemos, MOCKS = window.ClerseMapMocks, demoId = id => id + ":demo";
  const scenes = DEMOS ? { ...MOCKS?.scenes, ...DEMOS.scenes } : {};
  Object.keys(scenes).filter(id => node[id]).forEach(id => {
    const d = demoId(id);
    node[d] = { id: d, kind: "demo", scene: id, mock: !!scenes[id].planned, name: scenes[id].title || node[id].name };
    parent[d] = id; (kids[id] ||= []).unshift(d);
  });
  const isDemo = id => node[id].kind === "demo", plain = id => (kids[id] || []).filter(k => !isDemo(k));
  const tree = { root: root.id, areas: DATA.areas, kids };
  const inApp = f => f.in === "both" || f.in === "app";
  const versionOf = f => (inApp(f) ? "v0.1.0" : f.ver);
  const hitsOf = v => DATA.features.filter(f => versionOf(f) === v).map(f => f.id);
  const under = id => (kids[id] || []).flatMap(k => [k, ...under(k)]);

  /* ---------- the windows, made once ---------- */
  const PLACE = { both: "In the artifact and the app", app: "In the app", artifact: "In the artifact" };
  const verText = v => (/^v/.test(v) ? `<span class="ver">${v}</span>` : v);
  const status = n => (n.in ? PLACE[n.in] + (n.ver ? ` · app: ${verText(n.ver)}` : "") : n.ver === "idea" ? "Idea, not decided" : `Planned · ${verText(n.ver)}`);
  const areaCount = id => {
    const all = under(id).filter(k => !isDemo(k)).map(k => node[k]), made = all.filter(n => n.in).length;
    return `${made} made, ${all.length - made} planned`;
  };
  const CHEVRON = '<svg viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 1l4 4-4 4"/></svg>';
  const more = n => {
    if (n.kind === "area") return "";
    const list = plain(n.id), c = list.length, says = [];
    const demo = node[demoId(n.id)];
    if (demo) says.push(demo.mock ? "Mockup" : "Demo");
    if (c) says.push(`${c} ${list.every(k => !node[k].in) ? (c > 1 ? "plans" : "plan") : "more"}`);
    return says.length ? `<button type="button" class="more">${says.join(" · ")}${CHEVRON}</button>` : "";
  };
  const foot = n => {
    if (n.kind === "root") { const all = DATA.features; return `<span>${all.filter(f => f.in).length} made, ${all.filter(f => !f.in).length} planned</span>`; }
    if (n.kind === "area") return `<span>${areaCount(n.id)}</span><button type="button" class="more" aria-label="Unfold ${esc(n.name)}">${CHEVRON}</button>`;
    return `<i class="dot"></i><span>${status(n)}</span>${more(n)}`;
  };
  /* A demo window is built at the real page's size, plus a normal border and tab, and scaled down to a window's width.
     That tab is only readable when the window is large, so the small window has a second one (.name), as high as a feature's. */
  const BORDER = 2, TAB = 26, NAME = 32, page = DEMOS?.size || { w: 1280, h: 800 };
  const SCALE = L.W / (page.w + 2 * BORDER), HEAD = NAME - TAB * SCALE;   /* HEAD: how far .name stands out above the page */
  const label = n => (n.mock ? '<span class="mock">Planned, mockup</span>' : "");
  const demoHtml = n => `<div class="tab name"><svg aria-hidden="true"><path/></svg><b>${esc(n.name)}</b>${label(n)}</div>`
    + `<div class="page" style="width:${page.w + 2 * BORDER}px;transform:scale(${SCALE})">`
    + `<div class="tab"><svg aria-hidden="true"><path/></svg><b>${esc(n.name)}</b>${label(n)}<button type="button" class="replay">Replay</button><button type="button" class="close">Close</button></div>`
    + `<div class="body" style="height:${page.h + 2 * BORDER}px"><button type="button" class="here">Show it here</button></div></div>`;
  const winHtml = n => `<div class="tab"><svg aria-hidden="true"><path/></svg><b>${esc(n.name)}</b></div>`
    + `<div class="body"><p>${esc(n.text)}</p><div class="foot">${foot(n)}</div></div>`;
  const el = {}, line = {};
  Object.values(node).forEach(n => {
    const e = document.createElement("section");
    e.className = `win ${n.kind}${kids[n.id] || n.kind === "root" ? " kids" : ""}`;
    e.dataset.id = n.id;
    e.style.width = (n.kind === "root" ? L.ROOT_W : L.W) + "px";
    if (isDemo(n.id)) { e.style.height = HEAD + (page.h + 2 * BORDER + TAB) * SCALE + "px"; e.style.paddingTop = HEAD + "px"; }
    e.innerHTML = isDemo(n.id) ? demoHtml(n) : winHtml(n);
    camEl.appendChild(e);
    el[n.id] = e;
    if (n.kind !== "root") line[n.id] = svg.appendChild(document.createElementNS("http://www.w3.org/2000/svg", "path"));
  });

  /* Heights depend on how the text wraps, so they are measured, all windows at once; then every window and line gets its place.
     The tab's outline is drawn for its real width (ux page: the same curve), larger for the higher tabs. */
  let spot = {};
  const measure = () => {
    const size = {};
    Object.values(el).forEach(e => e.classList.remove("gone"));
    Object.entries(el).forEach(([id, e]) => {
      size[id] = e.offsetHeight;
      e.querySelectorAll(".tab").forEach(tab => {
        const k = tab.offsetHeight / TAB, w = tab.offsetWidth / k, h = TAB + 1, p = tab.querySelector("path");
        p.setAttribute("transform", `scale(${k})`);
        p.setAttribute("d", `M0 ${h}V6Q0 0 6 0H${w - 64}C${w - 49} 0 ${w - 44} 5.5 ${w - 39} 13S${w - 27} 26 ${w - 10} 26`);
      });
    });
    const placed = L.place(tree, id => size[id]);
    spot = placed.win;
    Object.entries(el).forEach(([id, e]) => { e.style.transform = `translate(${spot[id].x}px, ${spot[id].y}px)`; });
    placed.lines.forEach(l => line[l.to].setAttribute("d", L.path(l.pts)));
  };

  /* ---------- state ---------- */
  let open = new Set(), filter = null, before = null, hits = [], at = 0;
  let auto = new Set();          /* features the filter unfolded: their demo window stays away */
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
    [el[id], line[id], isDemo(id) && id === used ? frame : null].forEach(e => { if (e) e.style.opacity = a < 1 ? a : ""; });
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
  /* One live page for all demo windows, made when the first one opens. It is never re-parented (that would reload it): it stays
     one element in #cam and is moved over the demo window in use. */
  let frame = null, inner = null, ready = false;
  let used = null, entered = false;   /* the demo window in use, and is it large */
  let run = 0;                        /* number of the newest play */
  const warn = err => console.warn("Feature map demo:", err);
  const makeFrame = () => {
    frame = document.createElement("div");
    frame.id = "frame";
    frame.style.width = page.w + "px"; frame.style.height = page.h + "px";
    frame.innerHTML = '<iframe tabindex="-1" title="Live demo"></iframe><div class="wait">Loading</div><div class="shield"></div>';
    inner = frame.querySelector("iframe");
    inner.addEventListener("load", async () => {
      try { await DEMOS.prepare(inner.contentWindow); } catch (err) { warn(err); frame.querySelector(".wait").textContent = "The demo did not load"; return; }
      ready = true; frame.classList.add("ready");
      play();
    }, { once: true });
    inner.src = DEMOS.page;
    camEl.appendChild(frame);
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
    if (live()) try { await scenes[node[used].scene].play(inner.contentWindow, live); } catch (err) { warn(err); }
  };
  /* Small: at its place on the map. Large (entered): over the free part of the page, while the map behind it stays put.
     Both live in #cam, so the large size is worked out back through the camera. */
  const placeFrame = () => {
    if (!used) return;
    let { x, y, w, h } = spot[used], k = 1;
    y += HEAD; h -= HEAD;   /* the page without the small window's tab */
    if (entered) {
      const f = free(), z = Math.min(f.w / w, f.h / h);
      k = z / cam.z;
      x = (f.x + (f.w - w * z) / 2 - cam.x) / cam.z; y = (f.y + (f.h - h * z) / 2 - cam.y) / cam.z;
    }
    el[used].style.transform = `translate(${x}px, ${y - HEAD * k}px) scale(${k})`;
    frame.style.transform = `translate(${x + BORDER * SCALE * k}px, ${y + (TAB + BORDER) * SCALE * k}px) scale(${SCALE * k})`;
  };
  const use = id => {
    if (!frame) makeFrame();
    used = id; placeFrame();
    frame.classList.remove("off");
    drawFade(id);
    play();
  };
  const unuse = () => { leave(); used = null; run++; halt(); frame.classList.add("off"); };
  const markEntered = on => { entered = on; frame.classList.toggle("entered", on); el[used].classList.toggle("entered", on); placeFrame(); };
  const enter = () => { jump(cam); markEntered(true); };
  const leave = () => { if (entered) { markEntered(false); inner.blur(); } };   /* blur: the keys belong to the map's page again */
  const clickDemo = (id, target) => {
    if (id !== used) use(id);
    else if (target.closest(".close")) leave();
    else if (target.closest(".replay")) play();
    else if (!entered) enter();
  };

  /* ---------- unfolding ---------- */
  /* The windows that opening `id` shows. */
  const shown = id => (kids[id] || []).filter(k => !isDemo(k) || !auto.has(id));
  /* What is visible and how it is marked; the caller glides afterwards. */
  const refresh = () => {
    visible = new Set([root.id]);
    const add = id => {
      visible.add(id);
      if (open.has(id)) shown(id).forEach(add);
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
    if (used && !visible.has(used)) unuse();
  };
  /* What is open and shows a window where opening `id` would show one. */
  const rivals = id => [...open].filter(o => o !== id && shown(o).some(a => shown(id).some(b => L.meet(spot[a], spot[b]))));
  /* Whatever is unfolded below it closes too, so opening something only ever shows its own children. */
  const fold = id => [id, ...under(id)].forEach(k => open.delete(k));
  const unfold = id => { rivals(id).forEach(fold); open.add(id); };
  const toggle = id => {
    if (id === root.id) { open.clear(); refresh(); return glide(); }
    const opening = !open.has(id);
    auto.delete(id);   /* first: its demo window needs room, too */
    if (opening) unfold(id); else fold(id);
    refresh();
    glide();   /* only fades: the camera stays where it is */
    if (opening && kids[id]?.length && isDemo(kids[id][0])) use(kids[id][0]);
  };

  /* ---------- the version filter ---------- */
  /* Unfold the way to match number `at`, then to as many of the next ones as fit beside it (see rivals). */
  const openHits = () => {
    open = new Set(); auto = new Set(Object.keys(kids));   /* no demo windows while it looks for room */
    hits.forEach((_, i) => {
      const way = []; for (let p = parent[hits[(at + i) % hits.length]]; p !== root.id; p = parent[p]) way.push(p);
      if (!way.some(p => rivals(p).length)) way.forEach(p => open.add(p));
    });
    auto = new Set(open);
  };
  const showHit = () => { openHits(); refresh(); showFilter(); glide(camShow(spot[hits[at]])); };
  const setFilter = v => {
    if (v && !filter) before = open;   /* comes back on clear */
    filter = v; at = 0; hits = v ? hitsOf(v) : [];
    if (v) return showHit();
    open = before; before = null; auto = new Set();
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
    const w = e.target.closest(".win.kids, .win.demo");
    if (!moved && e.target.closest("#frame")) clickDemo(used, e.target);   /* the shield */
    else if (!moved && entered && !w?.classList.contains("entered")) leave();   /* a click beside the large demo closes it */
    else if (!moved && w) (isDemo(w.dataset.id) ? clickDemo(w.dataset.id, e.target) : toggle(w.dataset.id));
    moved = false;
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
    if (!measured) { measure(); refresh(); placeFrame(); measured = true; }
    jump(!entered && fresh && !open.size && !filter ? overview() : cam);
    if (entered) placeFrame();
  };
  settle();
  document.fonts?.ready.then(() => { measured = false; settle(); });   /* the web fonts change how text wraps: measure once more */
  new ResizeObserver(settle).observe(view);
})();
