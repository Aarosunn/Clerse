/* Where every window stands and how the lines run. Pure: sizes in, places out; it never touches the page.

   An org chart: the root in the middle, one row of areas above it and one below. An area owns 1 or 2 columns of features that
   grow away from the root, up from the top row and down from the bottom row. The children of a feature stand beside it, in the
   next column of the row, and their children one column further.
   Every window has ONE place, whatever is open. Children may stand where a neighbour area has its features, so map.js never
   shows two windows that `meet`. All columns of a row stand on one grid and the lines run between them, so no line can cross
   a window. */
window.ClerseMapLayout = (() => {
  const W = 340;         /* a window's width */
  const ROOT_W = 460;    /* the root's width */
  const GUTTER = 48;     /* free lane between the two columns of an area; the lines run in it */
  const AREA_GAP = 64;   /* free space between two areas, for lines too */
  const LANE = 20;       /* a line in such a space runs this close to the column it belongs to: two of them fit side by side */
  const ROW = 20;        /* free space between stacked windows */
  const START = 44;      /* area to its first features */
  const TRUNK = 130;     /* root to areas; the lines to the areas share a stretch halfway */
  const PORT = 52;       /* lines meet a window's side this far below its top, on the body under the tab */
  const BIG_TAB = 44;    /* the tab of the root and the areas is higher (map.html) */
  const BIG_PORT = 72;
  const RADIUS = 14;     /* the app's connector radius */

  const widthOf = a => a.cols * (W + GUTTER) - GUTTER;

  /* tree = { root, areas: [{ id, row, cols }], kids: id -> [ids] }, height = id -> px.
     Returns { win: { id: {x, y, w, h} }, lines: [{ from, to, pts }] }, for all windows. */
  const place = (tree, height) => {
    const win = {}, lines = [], kids = id => tree.kids[id] || [];
    const root = win[tree.root] = { x: -ROOT_W / 2, y: 0, w: ROOT_W, h: height(tree.root) };
    const stackOf = ids => ids.reduce((s, id) => s + height(id) + ROW, 0);

    /* Two columns: the first features left, the rest right, cut where the higher column is lowest. The order stays readable. */
    const columnsOf = area => {
      const items = kids(area.id);
      if (area.cols === 1) return [items];
      const worst = k => Math.max(stackOf(items.slice(0, k)), stackOf(items.slice(k)));
      let cut = 0;
      items.forEach((_, k) => { if (worst(k) < worst(cut)) cut = k; });
      return [items.slice(0, cut), items.slice(cut)];
    };

    ["top", "bottom"].forEach(row => {
      const up = row === "top", out = up ? -1 : 1;
      const areas = tree.areas.filter(a => a.row === row);
      const near = up ? root.y - TRUNK : root.y + root.h + TRUNK;   /* the areas' edge that faces the root */
      const bus = near - out * TRUNK / 2;
      const first = near + out * (Math.max(...areas.map(a => height(a.id))) + START);

      /* the grid: the x of every column of this row; it goes on past both ends, for the children there */
      const grid = [];
      let left = -(areas.reduce((s, a) => s + widthOf(a) + AREA_GAP, -AREA_GAP)) / 2;
      areas.forEach(a => {
        for (let c = 0; c < a.cols; c++) grid.push(left + c * (W + GUTTER));
        left += widthOf(a) + AREA_GAP;
      });
      const end = grid.length - 1;
      const xAt = i => (i < 0 ? grid[0] + i * (W + AREA_GAP) : i > end ? grid[end] + (i - end) * (W + AREA_GAP) : grid[i]);

      /* windows on top of each other in column i, from `edge` away from the root */
      const stack = (ids, i, edge) => ids.forEach(id => {
        const h = height(id);
        win[id] = { x: xAt(i), y: up ? edge - h : edge, w: W, h };
        edge += out * (h + ROW);
      });
      /* The children of a window in column i, in the next column on side `dir` (-1 left, 1 right): centred on it, but never
         nearer to the root than the first features, because the areas stand there. */
      const beside = (id, i, dir) => {
        const p = win[id], own = kids(id), far = out * (p.y + p.h / 2) - (stackOf(own) - ROW) / 2;
        stack(own, i + dir, out * Math.max(out * first, far));
        const edge = dir < 0 ? p.x : p.x + W, lane = edge + dir * LANE;
        own.forEach(kid => {
          const k = win[kid], y = k.y + PORT;
          lines.push({ from: id, to: kid, pts: [[edge, p.y + PORT], [lane, p.y + PORT], [lane, y], [dir < 0 ? k.x + W : k.x, y]] });
          beside(kid, i + dir, dir);
        });
      };

      let i = 0;   /* the area's first column in the grid */
      areas.forEach(area => {
        const id = area.id, h = height(id), mid = grid[i] + widthOf(area) / 2;
        const a = win[id] = { x: mid - W / 2, y: up ? near - h : near, w: W, h };
        /* A line that meets a window from above ends at the body: the tab does not reach over the whole width. */
        lines.push({ from: tree.root, to: id, pts: [[0, up ? root.y + BIG_TAB : root.y + root.h], [0, bus], [mid, bus], [mid, up ? near : near + BIG_TAB]] });

        columnsOf(area).forEach((ids, c) => {
          /* Children stand on side `dir`, the area's line comes down on the other side. Two columns: the line runs between them,
             so children go left of the left one and right of the right one. One column: children go away from the page's middle. */
          const two = area.cols === 2, dir = (two ? c === 0 : mid < -1) ? -1 : 1;
          const side = dir < 0 ? grid[i + c] + W : grid[i + c], lane = two ? mid : side - dir * LANE;
          const start = two ? [[mid, up ? a.y + BIG_TAB : a.y + h]] : [[side, a.y + BIG_PORT], [lane, a.y + BIG_PORT]];
          stack(ids, i + c, first);
          ids.forEach(fid => {
            const y = win[fid].y + PORT;
            lines.push({ from: id, to: fid, pts: [...start, [lane, y], [side, y]] });
            beside(fid, i + c, dir);
          });
        });
        i += area.cols;
      });
    });
    return { win, lines };
  };

  /* Do two windows overlap, or stand so close that they look like it? */
  const meet = (a, b) => {
    const gap = ROW / 2;
    return a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap;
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

  return { W, ROOT_W, place, meet, bounds, path };
})();
