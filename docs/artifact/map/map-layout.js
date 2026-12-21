/* Where every window stands and how the lines run. Pure: sizes in, places out; it never touches the page.

   An org chart: the root in the middle, one row of areas above it and one below. An area owns 1 or 2 columns that grow away
   from the root, up from the top row and down from the bottom row. A feature's children stand directly after it, indented.
   Every window has ONE place, computed as if everything were unfolded. Folding only hides windows, so nothing ever moves,
   and windows cannot overlap, whatever is open. */
window.ClerseMapLayout = (() => {
  const W = 340;         /* a window's width */
  const ROOT_W = 460;    /* the root's width */
  const INDENT = 30;     /* a feature's children start this much further right and are that much narrower */
  const GUTTER = 48;     /* free lane between the two columns of an area; the lines run in it */
  const AREA_GAP = 64;   /* free space between two areas; the line of a one-column area runs in it */
  const ROW = 20;        /* free space between stacked windows */
  const START = 44;      /* area to its first features */
  const TRUNK = 130;     /* root to areas; the lines to the areas share a stretch halfway */
  const PORT = 52;       /* lines meet a window's side this far below its top, on the body under the tab */
  const BIG_TAB = 44;    /* the tab of the root and the areas is higher (map.html) */
  const BIG_PORT = 72;
  const RADIUS = 14;     /* the app's connector radius */

  const widthOf = a => a.cols * (W + GUTTER) - GUTTER;

  /* Two columns: the first features left, the rest right, cut where the higher column is lowest. The order stays readable. */
  const columnsOf = (items, cols, tall) => {
    if (cols === 1) return [items];
    const sum = ids => ids.reduce((s, id) => s + tall(id), 0);
    const worst = k => Math.max(sum(items.slice(0, k)), sum(items.slice(k)));
    let cut = 0;
    items.forEach((_, k) => { if (worst(k) < worst(cut)) cut = k; });
    return [items.slice(0, cut), items.slice(cut)];
  };

  /* tree = { root, areas: [{ id, row, cols }], kids: id -> [ids] }, height = id -> px.
     Returns { win: { id: {x, y, w, h} }, lines: [{ from, to, pts }] }, for all windows. */
  const place = (tree, height) => {
    const win = {}, lines = [], kids = id => tree.kids[id] || [];
    const root = win[tree.root] = { x: -ROOT_W / 2, y: 0, w: ROOT_W, h: height(tree.root) };
    const tall = id => [id, ...kids(id)].reduce((s, k) => s + height(k) + ROW, 0);

    ["top", "bottom"].forEach(row => {
      const up = row === "top", out = up ? -1 : 1;
      const areas = tree.areas.filter(a => a.row === row);
      const near = up ? root.y - TRUNK : root.y + root.h + TRUNK;   /* the areas' edge that faces the root */
      const bus = near - out * TRUNK / 2;
      const first = near + out * (Math.max(...areas.map(a => height(a.id))) + START);
      let left = -(areas.reduce((s, a) => s + widthOf(a) + AREA_GAP, -AREA_GAP)) / 2;

      areas.forEach(area => {
        const id = area.id, h = height(id), mid = left + widthOf(area) / 2;
        const a = win[id] = { x: mid - W / 2, y: up ? near - h : near, w: W, h };
        /* A line that meets a window from above ends at the body: the tab does not reach over the whole width. */
        lines.push({ from: tree.root, to: id, pts: [[0, up ? root.y + BIG_TAB : root.y + root.h], [0, bus], [mid, bus], [mid, up ? near : near + BIG_TAB]] });

        columnsOf(kids(id), area.cols, tall).forEach((ids, c) => {
          const x = left + c * (W + GUTTER);
          let edge = first;   /* the next window starts here and grows away from the root */
          const stack = (k, inset) => {
            const kh = height(k), y = up ? edge - kh : edge;
            edge += out * (kh + ROW);
            return win[k] = { x: x + inset, y, w: W - inset, h: kh };
          };
          /* One column: down the free lane left of it. Two: one lane between them, and the left column is met on its right side. */
          const start = area.cols === 1 ? [[a.x, a.y + BIG_PORT], [x - AREA_GAP / 2, a.y + BIG_PORT]] : [[mid, up ? a.y + BIG_TAB : a.y + h]];
          const lane = start[start.length - 1][0], side = lane < x ? x : x + W;
          ids.forEach(fid => {
            const f = stack(fid, 0);
            lines.push({ from: id, to: fid, pts: [...start, [lane, f.y + PORT], [side, f.y + PORT]] });
            kids(fid).forEach(kid => {
              const p = stack(kid, INDENT), px = x + INDENT / 2;
              lines.push({ from: fid, to: kid, pts: [[px, up ? f.y : f.y + f.h], [px, p.y + PORT], [p.x, p.y + PORT]] });
            });
          });
        });
        left += widthOf(area) + AREA_GAP;
      });
    });
    return { win, lines };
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

  return { W, ROOT_W, INDENT, place, bounds, path };
})();
