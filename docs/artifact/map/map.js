/* Draws the feature map and handles the mouse. The data is in map-data.js, the placing in map-layout.js.
   State: `open` (what is unfolded), `cam` (x, y, zoom) and `filter` (the chosen version). A change of `open` goes through
   relayout(): new places, then one glide moves the windows, the lines and the camera together. */
(() => {
  const DATA = window.CLERSE_MAP, L = window.ClerseMapLayout;
  const $ = id => document.getElementById(id);
  const view = $("view"), camEl = $("cam"), svg = $("lines");

  const READ = 0.75;             /* the camera never picks a smaller zoom when it goes to something: text would get too small */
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
  const tree = { root: root.id, areas: DATA.areas, kids };
  const inApp = f => f.in === "both" || f.in === "app";
  const versionOf = f => (inApp(f) ? "v0.1.0" : f.ver);
  const hitsOf = v => DATA.features.filter(f => versionOf(f) === v).map(f => f.id);
  const areaOf = id => (node[id].kind === "area" ? id : areaOf(parent[id]));
  const under = id => (kids[id] || []).flatMap(k => [k, ...under(k)]);

  /* ---------- the windows, made once ---------- */
  const PLACE = { both: "In the artifact and the app", app: "In the app", artifact: "In the artifact" };
  const verText = v => (/^v/.test(v) ? `<span class="ver">${v}</span>` : v);
  const status = n => (n.in ? PLACE[n.in] + (n.ver ? ` · app: ${verText(n.ver)}` : "") : n.ver === "idea" ? "Idea, not decided" : `Planned · ${verText(n.ver)}`);
  const areaCount = id => {
    const all = under(id).map(k => node[k]), made = all.filter(n => n.in).length;
    return `${made} made, ${all.length - made} planned`;
  };
  const CHEVRON = '<svg viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 1l4 4-4 4"/></svg>';
  const more = n => {
    if (n.kind === "area") return "";
    const c = (kids[n.id] || []).length;
    return c ? `<button type="button" class="more">${c} ${kids[n.id].every(k => !node[k].in) ? (c > 1 ? "plans" : "plan") : "more"}${CHEVRON}</button>` : "";
  };
  const foot = n => {
    if (n.kind === "root") { const all = DATA.features; return `<span>${all.filter(f => f.in).length} made, ${all.filter(f => !f.in).length} planned</span>`; }
    if (n.kind === "area") return `<span>${areaCount(n.id)}</span><button type="button" class="more" aria-label="Unfold ${esc(n.name)}">${CHEVRON}</button>`;
    return `<i class="dot"></i><span>${status(n)}</span>${more(n)}`;
  };
  const el = {}, size = {};
  Object.values(node).forEach(n => {
    const e = document.createElement("section");
    e.className = `win ${n.kind}${kids[n.id] ? " kids" : ""}${n.kind === "root" ? " kids" : ""}`;
    e.dataset.id = n.id;
    e.style.width = (parent[n.id] && node[parent[n.id]].kind !== "root" && node[parent[n.id]].kind !== "area" ? L.W - L.INDENT : L.W) + "px";
    e.innerHTML = `<div class="tab"><svg aria-hidden="true"><path/></svg><b>${esc(n.name)}</b></div>`
      + `<div class="body">${n.demo === null ? '<div class="demo" aria-hidden="true"></div>' : ""}<p>${esc(n.text)}</p><div class="foot">${foot(n)}</div></div>`;
    camEl.appendChild(e);
    el[n.id] = e;
  });

  /* Heights depend on how the text wraps, so they are measured; the tab's outline is redrawn for its real width (ux page: the same curve). */
  const measure = () => {
    Object.values(el).forEach(e => e.classList.remove("gone"));
    Object.entries(el).forEach(([id, e]) => {
      size[id] = e.offsetHeight;
      const w = e.querySelector(".tab").offsetWidth, h = 27;
      e.querySelector("path").setAttribute("d", `M0 ${h}V6Q0 0 6 0H${w - 64}C${w - 49} 0 ${w - 44} 5.5 ${w - 39} 13S${w - 27} 26 ${w - 10} 26`);
    });
  };

  /* ---------- state ---------- */
  let open = new Set(), filter = null, before = null, hits = [], at = 0;
  let cam = { x: 0, y: 0, z: 1 }, goal = null, now = {}, cols = 3;

  /* ---------- drawing ---------- */
  const drawCam = () => {
    camEl.style.transform = `translate(${cam.x}px, ${cam.y}px) scale(${cam.z})`;
    let g = DOT * cam.z; while (g < 11) g *= 2;   /* zoomed far out, every second dot is enough */
    view.style.backgroundSize = `${g}px ${g}px`;
    view.style.backgroundPosition = `${cam.x + g / 2}px ${cam.y + g / 2}px`;
    $("pct").textContent = Math.round(cam.z * 100) + "%";
  };
  const drawWin = id => {
    const p = now[id], e = el[id];
    e.classList.toggle("gone", !p);
    if (p) { e.style.transform = `translate(${p.x}px, ${p.y}px)`; e.style.opacity = p.o < 1 ? p.o : ""; }
  };
  const linePath = {};
  /* Which lines exist and in what order: lines share their first stretch, so solid ones go over dashed ones and lit ones on top. */
  const setLines = () => {
    const isLit = id => !!filter && (hits.includes(id) || under(id).some(k => hits.includes(k)));
    Object.keys(linePath).forEach(id => { if (!goal.win[id]) { linePath[id].remove(); delete linePath[id]; } });
    const rank = l => (isLit(l.to) ? 2 : 0) + (node[l.to].kind === "plan" ? 0 : 1);
    [...goal.lines].sort((a, b) => rank(a) - rank(b)).forEach(l => {
      const p = linePath[l.to] ||= document.createElementNS("http://www.w3.org/2000/svg", "path");
      p.setAttribute("class", (node[l.to].kind === "plan" ? "plan" : "") + (isLit(l.to) ? " lit" : ""));
      svg.appendChild(p);
    });
  };
  /* During a glide the points near a line's start move with the window it leaves, the last two with the window it enters. */
  const drawLines = () => goal.lines.forEach(l => {
    const to = goal.win[l.to], from = goal.win[l.from], a = now[l.from], b = now[l.to], n = l.pts.length, p = linePath[l.to];
    p.setAttribute("d", L.path(l.pts.map(([x, y], i) => (i < n - 2 ? [x + a.x - from.x, y + a.y - from.y] : [x + b.x - to.x, y + b.y - to.y]))));
    p.style.strokeOpacity = b.o < 1 ? b.o : "";
  });
  const draw = () => { Object.keys(el).forEach(drawWin); drawLines(); drawCam(); };

  /* ---------- the glide ---------- */
  let raf = 0;
  const still = matchMedia("(prefers-reduced-motion: reduce)");
  const ease = t => 1 - (1 - t) ** 3;
  const mix = (a, b, k) => a + (b - a) * k;
  /* Windows go to goal.win and the camera to `to`; what is new fades in at its place, what is folded away fades out where it is. */
  const glide = (to = cam) => {
    cancelAnimationFrame(raf);
    const w0 = now, c0 = cam, t0 = performance.now(), ids = new Set([...Object.keys(w0), ...Object.keys(goal.win)]);
    const step = t => {
      const k = still.matches ? 1 : clamp((t - t0) / GLIDE, 0, 1), e = ease(k);
      now = {};
      ids.forEach(id => {
        const a = w0[id], b = goal.win[id];
        if (a && b) now[id] = { x: mix(a.x, b.x, e), y: mix(a.y, b.y, e), o: mix(a.o, 1, e) };
        else if (b) now[id] = { x: b.x, y: b.y, o: clamp(k * 2 - 1, 0, 1) };           /* second half: the others have made room */
        else if (k < 0.4) now[id] = { x: a.x, y: a.y, o: a.o * (1 - k / 0.4) };
      });
      cam = { x: mix(c0.x, to.x, e), y: mix(c0.y, to.y, e), z: mix(c0.z, to.z, e) };
      draw();
      if (k < 1) raf = requestAnimationFrame(step);
    };
    step(t0);   /* asks for the next frame itself; only one loop may run, or the cancel above misses the other */
  };

  /* ---------- the camera ---------- */
  /* the part of the page the bars leave free */
  const free = () => {
    const t = document.querySelector(".bar.top").offsetHeight + 18, b = 44 + 16, s = 24;
    return { x: s, y: t, w: view.clientWidth - 2 * s, h: view.clientHeight - t - b };
  };
  const centred = (r, z) => { const f = free(); return { z, x: f.x + f.w / 2 - (r.x + r.w / 2) * z, y: f.y + f.h / 2 - (r.y + r.h / 2) * z }; };
  const fitZoom = r => { const f = free(); return Math.min(1, f.w / r.w, f.h / r.h); };
  const everything = () => L.bounds(Object.values(goal.win));
  /* Go to `r`. If it does not fit at a readable zoom, its start stays in sight: the top, and the side of `first` (its own window). */
  const camTo = (r, first = r) => {
    const f = free(), z = Math.max(READ, fitZoom(r)), to = centred(r, z);
    if (r.h * z > f.h + 1) to.y = f.y - r.y * z;
    if (r.w * z > f.w + 1) to.x = first.x + first.w / 2 > r.x + r.w / 2 ? f.x + f.w - (r.x + r.w) * z : f.x - r.x * z;
    return to;
  };
  /* Keep the zoom when it is readable and move only as far as needed: for small steps close to where you already look. */
  const camNudge = r => {
    const f = free();
    if (cam.z < READ || r.w * cam.z > f.w || r.h * cam.z > f.h) return camTo(r);
    const x0 = r.x * cam.z + cam.x, y0 = r.y * cam.z + cam.y;
    return { z: cam.z, x: cam.x + Math.max(0, f.x - x0) - Math.max(0, x0 + r.w * cam.z - f.x - f.w), y: cam.y + Math.max(0, f.y - y0) - Math.max(0, y0 + r.h * cam.z - f.y - f.h) };
  };
  const overview = () => { const r = everything(); return centred(r, fitZoom(r)); };
  const zoomAt = (z, px, py) => {
    z = clamp(z, MIN, MAX);
    const k = z / cam.z;
    return { z, x: px - (px - cam.x) * k, y: py - (py - cam.y) * k };
  };
  /* A pan or zoom by hand: finish a running glide at once, so it cannot fight the hand. */
  const byHand = to => {
    cancelAnimationFrame(raf);
    now = Object.fromEntries(Object.entries(goal.win).map(([id, p]) => [id, { x: p.x, y: p.y, o: 1 }]));
    cam = to; draw();
  };
  const zoomBy = k => { const f = free(); glide(zoomAt(cam.z * k, f.x + f.w / 2, f.y + f.h / 2)); };

  /* ---------- unfolding ---------- */
  const fitCols = () => { let c = 3; while (c > 1 && L.blockWidth(c) * READ > free().w) c--; return c; };   /* as many columns as stay readable */
  const relayout = () => {
    goal = L.place(tree, open, cols, id => size[id]);
    Object.entries(el).forEach(([id, e]) => {
      e.classList.toggle("open", open.has(id));
      e.classList.toggle("hit", hits.includes(id));
      e.classList.toggle("now", !!filter && hits[at] === id);
      e.classList.toggle("way", !!filter && !hits.includes(id) && under(id).concat(id === root.id ? hits : []).some(k => hits.includes(k)));
    });
    document.body.classList.toggle("filtering", !!filter);
    setLines();
  };
  const toggle = id => {
    if (id === root.id) { open.clear(); relayout(); return glide(overview()); }
    const opening = !open.has(id), isArea = node[id].kind === "area";
    if (opening) open.add(id); else open.delete(id);
    relayout();
    if (isArea) return glide(opening ? camTo(goal.block[id], goal.win[id]) : open.size ? camNudge(goal.win[id]) : overview());
    glide(camNudge(opening ? L.bounds([id, ...kids[id]].map(k => goal.win[k])) : goal.win[id]));
  };

  /* ---------- the version filter ---------- */
  /* Show the lit items of one area together if they fit at a readable zoom, otherwise go to item number `at`. */
  const camHit = () => {
    const all = L.bounds(hits.map(id => goal.win[id]));
    if (fitZoom(all) >= READ) return centred(all, fitZoom(all));
    const same = L.bounds(hits.filter(id => areaOf(id) === areaOf(hits[at])).map(id => goal.win[id]));
    return fitZoom(same) >= READ ? centred(same, fitZoom(same)) : centred(goal.win[hits[at]], clamp(cam.z, READ, 1));
  };
  const setFilter = v => {
    if (v && !filter) before = { open: new Set(open), cam: { ...cam } };
    filter = v; at = 0; hits = v ? hitsOf(v) : [];
    if (v) {
      /* only the branches with a match, so they stand close together; what was open before comes back on clear */
      open = new Set();
      hits.forEach(id => { for (let p = parent[id]; p !== root.id; p = parent[p]) open.add(p); });
    } else open = before.open;
    relayout();
    showFilter();
    glide(v ? camHit() : before.cam);
    if (!v) before = null;
  };
  const step = d => { at = (at + d + hits.length) % hits.length; relayout(); showFilter(); glide(camHit()); };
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
    const w = e.target.closest(".win.kids");
    if (w && !moved) toggle(w.dataset.id);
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
  const start = () => { measure(); cols = fitCols(); relayout(); byHand(overview()); };
  start();
  /* The web fonts change how text wraps; measure again when they are in. The size may also have changed while the frame was hidden. */
  document.fonts?.ready.then(() => { measure(); relayout(); byHand(open.size || filter ? cam : overview()); });
  let width = view.clientWidth;
  new ResizeObserver(() => {
    const w = view.clientWidth; if (!w) return;   /* the shell hides the frame: keep everything as it is */
    const c = fitCols(), wide = w !== width; width = w;
    if (c !== cols) { cols = c; relayout(); }
    byHand(!open.size && !filter && wide ? overview() : cam);
  }).observe(view);
})();
