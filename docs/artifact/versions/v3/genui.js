/* Drawings in the chat (v3): a reply can hold a drawing that forms while it streams. window.GENUI.
   The engine is the real one, dev/genui (Rust), as WebAssembly in genui-engine.js: text in, a list of rectangles, words and paths out, frame by frame. Here: that list as SVG,
   the recorded replies played at their real speed, and what btw can change. One drawing is one Figure; its element stands in the chat or in a View card, never in both. */
window.GENUI = (() => {
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches, NS = "http://www.w3.org/2000/svg";
  const hex = c => c < 0 ? "none" : "#" + c.toString(16).padStart(6, "0"), family = mono => mono ? "'Geist Mono', monospace" : "Geist, system-ui, sans-serif";

  /* ---- the engine ---- */
  let E = null; const enc = new TextEncoder(), dec = new TextDecoder(), ruler = document.createElement("canvas").getContext("2d"), rise = new Map();
  const view = (at, len) => new Uint8Array(E.memory.buffer, at, len);
  const give = text => { const b = enc.encode(text); view(E.input_of(b.length), b.length).set(b); };
  const width = (at, len, size, weight, mono) => { ruler.font = `${weight} ${size}px ${family(mono)}`; return ruler.measureText(dec.decode(view(at, len))).width; };
  const baseline = (size, weight, mono) => { const k = [size, weight, mono].join(); if (!rise.has(k)) { ruler.font = `${weight} ${size}px ${family(mono)}`; const m = ruler.measureText("x"); rise.set(k, (m.fontBoundingBoxAscent - m.fontBoundingBoxDescent) / 2); } return rise.get(k); };
  let loading = null;
  const ready = () => loading ||= (async () => {   /* the fonts first: the engine lays out by their widths */
    await Promise.all(["400 14px Geist", "500 14px Geist", "600 14px Geist", "400 14px 'Geist Mono'"].map(f => document.fonts.load(f).catch(() => {})));
    const bytes = Uint8Array.from(atob(window.GENUI_WASM), c => c.charCodeAt(0)); window.GENUI_WASM = null;
    E = (await WebAssembly.instantiate(bytes, { page: { width } })).instance.exports; })();

  /* ---- one drawing ---- */
  let seq = 0;
  class Figure {
    constructor(def, at) {   /* at: { chat, pane, toEnd, btw } */
      this.def = def; this.at = at; this.no = ++seq; this.name = def.name; this.state = def.start(); this.src = ""; this.ended = false; this.parts = new Map(); this.h = 0; this.w = 0; this.raf = 0;
      this.slot = document.createElement("div"); this.slot.className = "gx-slot";
      this.el = document.createElement("div"); this.el.className = "gx wait"; this.el._fig = this;
      this.svg = document.createElementNS(NS, "svg"); this.svg.setAttribute("role", "img"); this.svg.setAttribute("aria-label", def.name); this.defs = document.createElementNS(NS, "defs"); this.svg.append(this.defs);
      const b = document.createElement("button"); b.type = "button"; b.className = "gx-btw"; b.textContent = "btw"; b.title = "Ask for a change: this drawing changes, no new message in the chat"; b.addEventListener("click", ev => { ev.stopPropagation(); at.btw(this); });
      this.el.append(this.svg, b); this.slot.append(this.el);
      this.sizes = new ResizeObserver(() => this.fit()); this.sizes.observe(this.el);
    }
    fit() { const w = this.el.clientWidth; if (!w || Math.abs(w - this.w) < 0.5) return; this.w = w; if (this.id === undefined) return; E.figure_width(this.id, w); this.tall(); this.run(); }
    text(src, ended, edited) {
      if (!this.w) this.w = this.el.clientWidth || 560;
      if (this.id === undefined) this.id = E.figure_new(this.w, reduced);
      if (src === this.src && ended === this.ended && !edited) return;
      this.src = src; this.ended = ended; give("```ui\n" + src + (ended ? "\n```" : "")); E.figure_text(this.id, ended, !!edited); if (ended) { this.el.classList.remove("wait"); this.el.title = this.slot.contains(this.el) ? "Drag it out to keep it as a card" : ""; }
      this.tall(); this.run();
    }
    tall() { this.to = Math.ceil(E.figure_height(this.id)); if (reduced || !this.h) { this.h = this.to; this.el.style.height = this.h + "px"; } }
    run() { if (this.raf) return; let last = performance.now(); const step = now => {
      const dt = Math.min(0.1, Math.max(0, now - last) / 1000); last = now; const moves = E.figure_step(this.id, dt), d = this.to - this.h, grows = Math.abs(d) > 0.5;
      this.h = grows ? this.h + d * (1 - Math.exp(-dt * 11)) : this.to; this.el.style.height = this.h.toFixed(1) + "px"; this.draw(); if (grows && !this.ended) this.at.toEnd(); else if (grows && this.slot.contains(this.el)) this.at.toEnd();
      this.raf = moves || grows ? requestAnimationFrame(step) : 0; if (!this.raf && this.rest) { this.rest(); this.rest = null; } }; this.raf = requestAnimationFrame(step); }
    still() { return this.raf ? new Promise(r => { this.rest = r; }) : Promise.resolve(); }
    draw() {
      const n = E.figure_frame(this.id), { clips, parts } = JSON.parse(dec.decode(view(E.output(), n))), seen = new Set();
      while (this.defs.childElementCount < clips.length) { const c = document.createElementNS(NS, "clipPath"); c.id = `gx${this.no}-${this.defs.childElementCount}`; c.append(document.createElementNS(NS, "rect")); this.defs.append(c); }
      clips.forEach((c, i) => set(this.defs.children[i].firstChild, { x: c[0], y: c[1], width: c[2], height: c[3] }));
      let next = this.defs.nextSibling;
      for (const p of parts) {
        const [kind, id, alpha, clip] = p, key = kind + id; seen.add(key); let o = this.parts.get(key);
        if (!o) { o = document.createElementNS(NS, { r: "rect", t: "text", p: "path" }[kind]); this.parts.set(key, o); }
        if (o === next) next = o.nextSibling; else this.svg.insertBefore(o, next);
        const a = { opacity: alpha, "clip-path": clip < 0 ? null : `url(#gx${this.no}-${clip})` };
        if (kind === "r") { const [x, y, w, h, r, fill, line, lw] = p.slice(4), in_ = lw / 2; Object.assign(a, { x: x + in_, y: y + in_, width: Math.max(0, w - lw), height: Math.max(0, h - lw), rx: Math.max(0, r - in_), fill: hex(fill), stroke: line < 0 ? null : hex(line), "stroke-width": lw || null }); }
        else if (kind === "p") { const [color, lw, d] = p.slice(4); Object.assign(a, lw ? { d, fill: "none", stroke: hex(color), "stroke-width": lw } : { d, fill: hex(color) }); }
        else { const [x, y, h, size, weight, mono, color, center, text] = p.slice(4); Object.assign(a, { x, y: y + h / 2 + baseline(size, weight, mono), fill: hex(color), "text-anchor": center ? "middle" : null, "font-size": size, "font-weight": weight, "font-family": family(mono) }); if (o.textContent !== text) o.textContent = text; }
        set(o, a);
      }
      for (const [key, o] of this.parts) if (!seen.has(key)) { o.remove(); this.parts.delete(key); }
    }
    put(state) { this.state = state; this.text(this.def.draw(state), true, true); }
    into(host) { this.el.title = ""; this.slot.hidden = true; host.append(this.el); this.later(); }
    home() { this.el.title = "Drag it out to keep it as a card"; this.slot.hidden = false; this.slot.append(this.el); this.later(); }
    later() { requestAnimationFrame(() => this.fit()); }   /* a new card gets its size after its content; the observer sees no change when both happen in one frame */
    alive() { return this.el.isConnected && this.ended; }
  }
  const set = (o, a) => { const was = o._a || (o._a = {}); for (const k in a) if (was[k] !== a[k]) { was[k] = a[k]; if (a[k] === null) o.removeAttribute(k); else o.setAttribute(k, a[k]); } };

  /* ---- a recorded reply, played at its real speed. W: the chat's own helpers { say, put, wait, toEnd, fig, now } ---- */
  const play = async (def, W) => {
    const can = await ready().then(() => true, () => false), reply = window.GENUI_REPLIES[def.key], all = reply.deltas.map(d => d[1]).join(""), figs = [], paras = [];
    const show = (text, ended) => {   /* text, drawing, text: odd parts are drawings */
      const cut = text.split(/^```(?:ui\n|(?=\n|$))/m); if (!ended) cut[cut.length - 1] = cut.at(-1).replace(/\n?`{1,3}(ui?)?$/, "");
      cut.forEach((part, i) => {
        if (i % 2 && !can) { if (!figs[i]) { const p = figs[i] = document.createElement("p"); p.className = "gx-no"; p.textContent = "This drawing can't be shown here: the page may not run its drawing engine."; W.put(p); } return; }
        if (i % 2) { if (!figs[i]) { figs[i] = W.fig(def); W.put(figs[i].slot); } figs[i].text(part.replace(/\n$/, ""), ended || i < cut.length - 1); return; }
        const words = part.trim() ? part.trim().split(/\s+/) : [], whole = ended || i < cut.length - 1 || /\s$/.test(part) ? words.length : words.length - 1, o = paras[i] || (paras[i] = { p: null, n: 0 });
        for (; o.n < whole; o.n++) { o.p ||= W.say(); const w = document.createElement("span"); w.className = "w"; w.textContent = words[o.n] + " "; o.p.append(w); } });
      W.toEnd(); };
    if (reduced || W.fast) { show(all, true); return; }
    if (!can) { let got = ""; const t0 = performance.now() - W.late; for (const [at, piece] of reply.deltas) { const ms = at - (performance.now() - t0); if (ms > 0) await W.wait(ms); show(got += piece, false); } show(all, true); return; }   /* no engine (a page policy without WebAssembly, an old browser): the words come as they were recorded */
    const pace = E.pace_new(), bytes = enc.encode(all), t0 = performance.now() - W.late; let used = 0, last = -1;
    try {
      for (;;) {
        await W.wait(15); const t = performance.now() - t0;
        while (used < reply.deltas.length && reply.deltas[used][0] <= t) { give(reply.deltas[used][1]); E.pace_push(pace, reply.deltas[used++][0]); if (used === reply.deltas.length) E.pace_end(pace); }
        const n = E.pace_until(pace, t), done = !!E.pace_done(pace); if (n !== last || done) { last = n; if (n) show(dec.decode(bytes.subarray(0, n)), done); } if (done) break;
      }
      for (const f of figs) if (f) await Promise.race([f.still(), W.wait(8000)]);
    } catch (e) { figs.forEach(f => f && !f.ended && f.text(f.src, true)); throw e; } finally { E.pace_free(pace); }
  };

  /* ---- the three drawings: how they start, how a state is written in the engine's language, and what btw can change ---- */
  const q = s => JSON.stringify(String(s)), node = (v, l = null, r = null) => ({ v, l, r }), kOhm = r => r >= 1000 ? `${+(r / 1000).toFixed(2)} kΩ` : `${r} Ω`;
  const tree = (n, hot) => { if (!n) return "null"; const v = q(n.v + (n.v === hot ? "*" : "")); return n.l || n.r ? `[${v}, ${tree(n.l, hot)}, ${tree(n.r, hot)}]` : v; };
  const has = (n, v) => !!n && (n.v === v || has(v < n.v ? n.l : n.r, v)), least = n => n.l ? least(n.l) : n.v;
  const walk = (n, v) => { const steps = []; while (n && n.v !== v) { const left = v < n.v, next = left ? n.l : n.r; steps.push([`At ${n.v}`, `${v} ${left ? "<" : ">"} ${n.v}, ${next ? `go ${left ? "left" : "right"}` : `${left ? "left" : "right"} child is empty`}`, n.v, left]); n = next; } return steps; };
  const grow = (n, v) => !n ? node(v) : v < n.v ? node(n.v, grow(n.l, v), n.r) : node(n.v, n.l, grow(n.r, v));
  const drop = (n, v) => { if (v < n.v) return node(n.v, drop(n.l, v), n.r); if (v > n.v) return node(n.v, n.l, drop(n.r, v)); if (!n.l) return n.r; if (!n.r) return n.l; const m = least(n.r); return node(m, n.l, drop(n.r, m)); };
  const find = (n, v) => !n || n.v === v ? n : find(v < n.v ? n.l : n.r, v), deep = n => n ? 1 + Math.max(deep(n.l), deep(n.r)) : 0;
  const bits = [0, 1, 2, 3, 4, 5, 6, 7].map(i => [i >> 2 & 1, i >> 1 & 1, i & 1]);
  const num = s => +s.replace(",", "."), corner = s => { const f = 1 / (2 * Math.PI * s.r * s.c * 1e-9); return f >= 1000 ? `${+(f / 1000).toPrecision(3)} kHz` : `${+f.toPrecision(3)} Hz`; };
  const DEFS = [
    { key: "bst", name: "Binary search tree", label: "Insert into a tree", match: /\b(bst|binary search tree|demo tree)\b/i, start: () => ({ root: node(8, node(3, node(1), node(6, node(5))), node(10, null, node(14))), hot: 5 }),
      draw: s => `root = Col([steps, tree])\nsteps = Steps(${q(s.head)}, [${s.steps.map(([a, b]) => `Step(${q(a)}, "done", ${q(b)})`).join(", ")}])\ntree = Tree(${q(s.title)}, ${tree(s.root, s.hot)})`,
      asks: s => { const v = [7, 12, 4, 9, 2].find(v => !has(s.root, v)); return [...(v ? [`Insert ${v} too`] : []), ...(has(s.root, 14) ? ["Remove 14"] : has(s.root, 3) ? ["Remove 3"] : [])]; },
      edit: (t, s) => { let m = /\b(?:insert|add|put)\D*(\d{1,3})\b/i.exec(t); if (m) { const v = +m[1]; if (has(s.root, v)) return { say: `${v} is already in the tree, so nothing changes.` }; const w = walk(s.root, v), up = w.at(-1), root = grow(s.root, v); if (deep(root) > 6) return { say: `${v} would make the tree seven levels deep: too tall for one card.` };
          if (!up) return { say: `Done: ${v} is the root now.`, state: { root, hot: v, head: `Insert ${v}`, title: `BST after inserting ${v}`, steps: [["Place", `${v} becomes the root`]] } };
          const side = up[3] ? "left" : "right"; return { say: `Done: ${v} becomes the ${side} child of ${up[2]}, after ${w.length} comparison${w.length > 1 ? "s" : ""}.`, state: { root, hot: v, head: `Insert ${v}`, title: `BST after inserting ${v}`, steps: [...w, ["Place", `${v} becomes ${side} child of ${up[2]}`]] } }; }
        m = /\b(?:remove|delete|drop|take out)\D*(\d{1,3})\b/i.exec(t); if (!m) return null; const v = +m[1], n = find(s.root, v); if (!n) return { say: `${v} is not in the tree, so nothing changes.` }; if (!n.l && !n.r && n === s.root) return { say: `${v} is the last one: I left it, an empty tree has nothing to draw.` };
        const two = n.l && n.r, m2 = two && least(n.r), how = two ? `it has two children, so ${m2}, the next larger key, takes its place` : n.l || n.r ? `its only child ${(n.l || n.r).v} moves up` : "it is a leaf, so it is simply gone";
        return { say: `Done: ${v} is out: ${how}.`, state: { root: drop(s.root, v), hot: two ? m2 : null, head: `Remove ${v}`, title: `BST after removing ${v}`, steps: [...walk(s.root, v), ["Remove", how]] } }; } },
    { key: "adder", name: "Full adder", label: "A full adder", match: /\b(full|half|demo)[ -]?adder\b/i, start: () => ({ half: false, rows: 4 }),
      draw: s => { const name = s.half ? "Half adder" : "Full adder", all = s.half ? [[0, 0], [0, 1], [1, 0], [1, 1]] : s.rows === 8 ? bits : [bits[0], bits[3], bits[6], bits[7]];
        const row = b => { const n = b.reduce((a, x) => a + x, 0); return `[${[...b, n & 1, n >> 1].map(q).join(", ")}]`; };
        return `root = Col([fa, tt])\nfa = Logic(${q(name)}, [${(s.half ? ["S = XOR(A, B)", "Cout = AND(A, B)"] : ["X = XOR(A, B)", "S = XOR(X, Cin)", "C1 = AND(A, B)", "C2 = AND(X, Cin)", "Cout = OR(C1, C2)"]).map(q).join(", ")}])\ntt = Table("Truth table", [${(s.half ? ["A", "B", "S", "Cout"] : ["A", "B", "Cin", "S", "Cout"]).map(q).join(", ")}], [${all.map(row).join(", ")}])`; },
      asks: s => s.half ? ["Make it a full adder again"] : [...(s.rows < 8 ? ["Show all eight rows"] : []), "Make it a half adder"],
      edit: (t, s) => /\bhalf\b/i.test(t) ? s.half ? { say: "It is a half adder already." } : { say: "Done: without a carry-in one XOR and one AND are enough.", state: { half: true, rows: s.rows } }
        : /\bfull adder\b/i.test(t) ? s.half ? { say: "Done: the carry-in is back, with the second XOR and AND and the OR.", state: { half: false, rows: s.rows } } : { say: "It is a full adder already." }
        : /\brows?\b|\btable\b/i.test(t) ? s.half || s.rows === 8 ? { say: "The table already has every row." } : { say: "Done: the table has all eight inputs now.", state: { half: false, rows: 8 } } : null },
    { key: "filter", name: "RC low-pass filter", label: "An RC low-pass filter", match: /\blow[ -]?pass\b|\bRC\b.*\bfilter\b|\bdemo (rc|filter)\b/i, start: () => ({ r: 1000, c: 159, high: false }),
      draw: s => { const R = `R("R", ${q(kOhm(s.r))})`, K = `C("C", ${q(s.c + " nF")})`; return `root = Col([circ, plot])\ncirc = Card(${q(s.high ? "RC high-pass filter" : "RC low-pass filter")}, [net])\nnet = Circuit("Vin to Vout", [Down([V("Vin", "1 V")]), ${s.high ? K : R}, Tap("Vout"), Down([${s.high ? R : K}])])\nplot = Plot("Gain |Vout/Vin| vs f/fc", [${q(s.high ? "x/sqrt(1+x^2)" : "1/sqrt(1+x^2)")}], [0, 5], "f / f_c", "gain")`; },
      asks: s => [s.high ? "Make it a low-pass again" : "Make it a high-pass", s.r === 10000 ? "Use 1 kΩ" : "Use 10 kΩ"],
      edit: (t, s) => { let m = /(\d+(?:[.,]\d+)?)\s*(k|M)?\s*(?:Ω|ohms?\b)/i.exec(t); if (m) { const r = num(m[1]) * (m[2] ? m[2] === "M" ? 1e6 : 1e3 : 1); if (!(r > 0)) return null; const n = { ...s, r }; return { say: `Done: R is ${kOhm(r)}, so the cutoff moves to ${corner(n)}. The curve keeps its shape: it is drawn against f/fc.`, state: n }; }
        m = /(\d+(?:[.,]\d+)?)\s*(n|p|u|µ|μ)F\b/i.exec(t); if (m) { const k = m[2].toLowerCase(), c = +(num(m[1]) * (k === "n" ? 1 : k === "p" ? 1e-3 : 1e3)).toPrecision(4); if (!(c > 0)) return null; const n = { ...s, c }; return { say: `Done: C is ${c} nF, so the cutoff moves to ${corner(n)}.`, state: n }; }
        const high = /\bhigh[ -]?pass\b/i.test(t) || /\bswap\b/i.test(t) && !s.high, low = /\blow[ -]?pass\b/i.test(t) || /\bswap\b/i.test(t) && s.high; if (!high && !low) return null; if (high === s.high) return { say: `It is a ${high ? "high" : "low"}-pass already.` };
        return { say: high ? `Done: R and C trade places, so low frequencies are blocked now. The cutoff stays at ${corner(s)}.` : `Done: R and C are back in their places, so high frequencies are blocked again. The cutoff stays at ${corner(s)}.`, state: { ...s, high } }; } },
  ];
  const nameOf = f => f.def.key === "adder" && f.state.half ? "Half adder" : f.def.key === "filter" && f.state.high ? "RC high-pass filter" : f.def.name;
  return { ready, Figure, play, DEFS, reduced, match: t => DEFS.find(d => d.match.test(t)) || null, nameOf };
})();
