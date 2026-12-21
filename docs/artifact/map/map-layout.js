/* Where every window stands and how the lines run. Pure: sizes in, places out; it never touches the page.

   The root stands in the middle, the areas in one column on each side. An open area owns a block that grows outward:
   its features fill up to `cols` columns, and a feature's plans stand indented under it in the same column.
   Everything is stacked by height, so windows cannot overlap, whatever is open: opening something only pushes
   what is below it in the same column further down. */
window.ClerseMapLayout = (() => {
  const W = 340;         /* a window's width */
  const INDENT = 30;     /* plans under a feature start this much further out and are that much narrower */
  const GUTTER = 48;     /* free lane between columns; the lines run in it */
  const ROW = 20;        /* free space between stacked windows */
  const LANE = 18;       /* the line to the outer columns runs this far above the block */
  const BLOCK = 44;      /* free space under an open block: room for the next block's lane */
  const TRUNK = 72;      /* root to areas */
  const PORT = 52;       /* lines meet a window this far below its top, on the body under the tab */
  const RADIUS = 14;     /* the app's connector radius */

  const blockWidth = cols => W + cols * (GUTTER + W);

  /* Each feature goes to the shortest column, by folded heights only: unfolding plans never moves a feature to another column. */
  const columnsOf = (items, cols, height) => {
    const at = Array.from({ length: cols }, () => []), h = Array(cols).fill(0);
    items.forEach(id => {
      const c = h.indexOf(Math.min(...h));
      at[c].push(id); h[c] += height(id) + ROW;
    });
    return at;
  };

  /* tree = { root, areas: [{ id, side }], kids: id -> [ids] }, open = Set of ids, height = id -> px.
     Returns { win: { id: {x, y, w, h} }, lines: [{ from, to, pts }], block: { areaId: bounds } }. */
  const place = (tree, open, cols, height) => {
    const win = {}, lines = [], block = {};
    const put = (id, x, y, w) => (win[id] = { x, y, w, h: height(id) });
    const root = put(tree.root, -W / 2, 0, W);
    const mid = root.h / 2;

    ["left", "right"].forEach(side => {
      const out = side === "right" ? 1 : -1;
      /* x of a window whose inner edge (the one facing the root) is at `inner` */
      const xOf = (inner, w) => (out > 0 ? inner : inner - w);
      const areas = tree.areas.filter(a => a.side === side).map(a => a.id);
      const areaInner = out * (W / 2 + TRUNK), areaOuter = areaInner + out * W;
      /* the folded column is centred on the root; an open area then only pushes down */
      const folded = areas.reduce((s, id) => s + height(id) + ROW, -ROW);
      let y = mid - folded / 2;

      areas.forEach(id => {
        const a = put(id, xOf(areaInner, W), y, W), trunk = out * (W / 2 + TRUNK / 2);
        lines.push({ from: tree.root, to: id, pts: [[out * W / 2, mid], [trunk, mid], [trunk, a.y + PORT], [areaInner, a.y + PORT]] });
        let bottom = a.y + a.h, outer = areaOuter;

        if (open.has(id)) {
          columnsOf(tree.kids[id] || [], cols, height).forEach((ids, c) => {
            const inner = areaOuter + out * (GUTTER + c * (W + GUTTER)), lane = inner - out * GUTTER / 2;
            let fy = a.y;
            ids.forEach(fid => {
              const f = put(fid, xOf(inner, W), fy, W), port = f.y + PORT, first = areaOuter + out * GUTTER / 2;
              const pts = [[areaOuter, a.y + PORT], [first, a.y + PORT]];
              if (c) pts.push([first, a.y - LANE], [lane, a.y - LANE]);
              lines.push({ from: id, to: fid, pts: [...pts, [lane, port], [inner, port]] });
              fy += f.h + ROW;
              if (open.has(fid)) (tree.kids[fid] || []).forEach(pid => {
                const pInner = inner + out * INDENT, p = put(pid, xOf(pInner, W - INDENT), fy, W - INDENT), px = inner + out * INDENT / 2;
                lines.push({ from: fid, to: pid, pts: [[px, f.y + f.h], [px, p.y + PORT], [pInner, p.y + PORT]] });
                fy += p.h + ROW;
              });
              bottom = Math.max(bottom, fy - ROW);
            });
            if (ids.length) outer = inner + out * W;
          });
        }
        block[id] = { x: Math.min(areaInner, outer), y: a.y - (open.has(id) ? LANE : 0), w: Math.abs(outer - areaInner), h: bottom - a.y + (open.has(id) ? LANE : 0) };
        y = bottom + (open.has(id) ? BLOCK : ROW);
      });
    });
    return { win, lines, block };
  };

  const bounds = rects => {
    const x = Math.min(...rects.map(r => r.x)), y = Math.min(...rects.map(r => r.y));
    return { x, y, w: Math.max(...rects.map(r => r.x + r.w)) - x, h: Math.max(...rects.map(r => r.y + r.h)) - y };
  };

  /* An SVG path through the points, corners rounded like the app's connectors; doubled points are dropped. */
  const path = pts => {
    const p = pts.filter((q, i) => !i || Math.hypot(q[0] - pts[i - 1][0], q[1] - pts[i - 1][1]) > 0.5);
    let d = `M${p[0]}`;
    for (let i = 1; i < p.length - 1; i++) {
      const [a, b, c] = [p[i - 1], p[i], p[i + 1]], la = Math.hypot(b[0] - a[0], b[1] - a[1]), lb = Math.hypot(c[0] - b[0], c[1] - b[1]);
      const r = Math.min(RADIUS, la / 2, lb / 2);
      d += `L${b[0] + (a[0] - b[0]) / la * r} ${b[1] + (a[1] - b[1]) / la * r}Q${b[0]} ${b[1]} ${b[0] + (c[0] - b[0]) / lb * r} ${b[1] + (c[1] - b[1]) / lb * r}`;
    }
    return d + `L${p[p.length - 1]}`;
  };

  return { W, INDENT, blockWidth, place, bounds, path };
})();
