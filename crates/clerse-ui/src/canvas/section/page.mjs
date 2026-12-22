// Writes page.json: what the UX page's own tiling functions do for a list of random steps.
//   node crates/clerse-ui/src/canvas/section/page.mjs     (from the repo root; free, about 1 s)
// The functions are taken from docs/artifact/versions/ux/index.html as they stand; only the event
// handlers around them (a press, a move, a release) are written out here. `tests.rs` replays the
// same steps through `canvas::section` and compares every rect.
import { readFileSync, writeFileSync } from "node:fs";

const page = readFileSync("docs/artifact/versions/ux/index.html", "utf8").split("\n");
// One top-level `const` of the section code: its line and the more indented ones after it.
const take = name => {
  const from = page.findIndex(l => l.startsWith(`  const ${name} = `));
  if (from < 0) throw new Error(`the page has no ${name}`);
  let to = from + 1;
  while (/^    /.test(page[to])) to++;
  return page.slice(from, to).join("\n");
};
const NAMES = ["clampN", "TG", "minOf", "TL", "tLeaves", "tFind", "tMinW", "tMinH", "tLay", "tSwap", "tRemove", "tInsert", "tCopy",
  "tForget", "tRecall", "tOwn", "tCut", "tShare", "tChat", "tMove", "tPlace", "layTiles", "TM", "tAddTop", "tFirst", "tJoin", "tLeave",
  "tFit", "inner", "addCard", "cardRects", "tMin", "tMark", "tPush", "tUndrag", "tPath", "gutMove", "setCol"];
const P = new Function("C", "vwins", `${NAMES.map(take).join("\n")}\nreturn { ${NAMES.join(", ")}, TPAD, THEAD, T_CTAB, VM };`);

const rng = seed => () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0, (seed >>> 8) / 2 ** 24);

function run(seed, box, views, count) {
  const C = {}, f = P(C, []), R = rng(seed), int = n => Math.floor(R() * n), px = n => int(2 * n + 1) - n;
  const branch = [1, 2, 3].map(n => ({ id: `b${n}` })), win = [1, 2].map(n => ({ id: `w${n}`, vp: true, tree: null, mem: new Map(), cards: [] }));
  const id = k => k === "chat" ? k : k.id, open = new Set(views ? [win[0]] : []);
  if (views) win[0].cards = [{ id: 11 }];
  const cw = views ? Math.round((box.w + 14 + 620) * 0.52) : box.w;
  const S = C.sect = { x: 0, y: 0, head: f.THEAD, w: cw + 2 * f.TPAD, h: Math.max(box.h, views ? 300 : 0) + f.THEAD + f.TPAD, fx: 1, col: { ...f.TL("chat"), o: cw }, tree: null, mem: new Map() };
  S.def = { cw, pw: box.w + 620 - cw, h: S.h };
  let L;
  const draw = () => {                                  // tileNow, without the DOM
    S.had = !!S.tree; const keys = [...branch, ...win].filter(k => open.has(k)); let refit = false;
    for (const t of ["col", "tree"]) f.tLeaves(S[t]).forEach(l => { if (l.k !== "chat" && !keys.includes(l.k) && f.tLeave(S, l.k, S.mem)) refit = true; });
    keys.forEach(k => { if (f.tJoin(S, k, S.mem)) refit = true; });
    if (refit) f.tFit(S);
    L = f.layTiles(S); S.cwpx = L.cw; S.w = L.w + 2 * f.TPAD; S.h = L.h + S.head + f.TPAD;
    L.cards = new Map();
    win.filter(k => open.has(k)).forEach(k => { const c = f.cardRects(k, k.cards, f.inner(L.R.get(k))); L.gs.push(...c.gs); c.out.forEach((r, v) => L.cards.set(v, r)); });
  };
  const drag = (moves, on) => {                         // gdrag
    const all = () => [S.col, S.tree].flatMap(t => f.tLeaves(t)), ws = () => S.w + ":" + all().map(l => l.w), w0 = ws(), fx0 = S.fx, trees = [S.col, S.tree, ...win.map(k => k.tree)];
    trees.forEach(f.tMark);
    moves.forEach(d => { S.fx = fx0; trees.forEach(f.tUndrag); on(...d); draw(); });
    if (ws() !== w0) { all().forEach(l => { l.o = l.w; }); f.tFit(S); }
    draw();
  };
  const moves = () => [[px(700), px(500)], [px(600), px(400)]];
  const ops = {
    toggle() { const all = [...branch, ...win], k = all[int(all.length)]; if (k.vp && !k.cards.length) k.cards = [{ id: +k.id.slice(1) * 10 + 1 }]; open.has(k) ? open.delete(k) : open.add(k); return { tile: id(k) }; },
    card() { const k = win.filter(k => open.has(k) && k.cards.length < 5)[0]; if (!k) return null; const v = { id: +k.id.slice(1) * 10 + k.cards.length + 1 }; k.cards.push(v); return { card: v.id }; },
    edge() { const by = moves(), w0 = S.w, h0 = S.h, tw0 = S.tree && S.tree.w;
      drag(by, (dx, dy) => { const m = f.tMin(); S.w = Math.max(m.w, Math.round(w0 + dx)); const iw = S.w - 2 * f.TPAD;
        if (S.tree) f.setCol(S, iw, iw - 14 - Math.max(f.tMinW(S.tree, f.TM), tw0 + S.w - w0), false); else f.tPush(S.col, iw, false, true, f.TM);
        S.h = Math.max(m.h, Math.round(h0 + dy)); [S.col, S.tree].forEach(t => f.tPush(t, S.h - S.head - f.TPAD, false, false, f.TM)); });
      return { by }; },
    gutter() { const gs = L.gs, i = int(gs.length + (S.tree ? 1 : 0)) - (S.tree ? 1 : 0); if (!gs.length && i >= 0) return null; const by = moves(), iw = S.w - 2 * f.TPAD, cw0 = S.cwpx, max = () => iw - 14 - f.tMinW(S.tree, f.TM), mc = f.tMinW(S.col, f.TM);
      if (i < 0) drag(by, dx => f.setCol(S, iw, f.clampN(Math.round(cw0 + dx), mc, Math.max(mc, max())), true));
      else { const sp = gs[i], root = [S.col, S.tree, ...win.map(k => k.tree)].find(t => f.tPath(t, sp.n)), path = f.tPath(root, sp.n);
        const out = d => { if (!S.tree || root !== (d > 0 ? S.col : S.tree)) return 0; const cw = f.clampN(cw0 + d, mc, max()); f.setCol(S, iw, cw, true); return cw - cw0; };
        drag(by, (dx, dy) => f.gutMove(path, sp.n.dir === "h" ? dx : dy, sp.M, out)); }
      return { gutter: i + (S.tree ? 1 : 0), by }; },
    place() { const all = [...L.R.keys()], k = all[int(all.length)], on = all[int(all.length)]; if (k === "chat" || k === on) return null; const side = on === "chat" ? "br"[int(2)] : "lrtb"[int(4)];
      Object.assign(S, f.tPlace(S, k, on, side)); return { tile: id(k), on: id(on), side }; },
    moveCard() { const k = win.filter(k => open.has(k) && k.cards.length > 1)[0]; if (!k) return null; const a = k.cards[int(k.cards.length)], b = k.cards[int(k.cards.length)]; if (a === b) return null; const side = "lrtb"[int(4)];
      k.tree = f.tMove(k.tree, a, b, side); return { card: a.id, on: b.id, side }; },
  };
  draw();
  const rect = r => [r.x, r.y, r.w, r.h], snap = () => ({ size: [S.w, S.h], tiles: Object.fromEntries([...L.R].map(([k, r]) => [id(k), rect(r)])), cards: Object.fromEntries([...L.cards].map(([v, r]) => [v.id, rect(r)])) });
  const steps = [{ op: "start", ...snap() }], names = ["toggle", "toggle", "toggle", "card", "edge", "gutter", "gutter", "place", "place", "moveCard"];
  while (steps.length <= count) { const op = names[int(names.length)], what = ops[op](); if (!what) continue; draw(); steps.push({ op, ...what, ...snap() }); }
  return { box: [box.w, box.h], views, steps };
}

const runs = [];
for (let seed = 1; seed <= 30; seed++) runs.push(run(seed * 7919, seed % 3 ? { w: 620, h: 700 } : { w: 440, h: 300 }, seed % 2 === 0, 20));
writeFileSync(new URL("page.json", import.meta.url), "[\n" + runs.map(r => `{"box":${JSON.stringify(r.box)},"views":${r.views},"steps":[\n${r.steps.map(s => JSON.stringify(s)).join(",\n")}]}`).join(",\n") + "\n]\n");
console.log(runs.length, "runs,", runs.reduce((n, r) => n + r.steps.length, 0), "layouts");
