/* Where every window stands and how the lines run. Pure: sizes in, places out; it never touches the page.

   An org chart: the root in the middle, one row of areas above it and one below, at even distances. An area's items grow away
   from the root, up from the top row and down from the bottom row, in 1 or 2 columns beside the area's line. The children of
   an item stand beside it, in one more column, and their children one column further.
   Every window has ONE place, whatever is open. The columns are wider than the areas, so neighbours share space: `rivals` says
   what cannot be open together, because windows would overlap or a line would cross a window. map.js keeps to it. */
window.ClerseMapLayout = (() => {
  const W = 340;         /* an area's or a text window's width */
  const DEMO_W = 560;    /* a window with a picture */
  const ROOT_W = 460;
  const AREA_GAP = 110;  /* free space between two areas */
  const COL = 90;        /* free space between two columns; the lines run in its middle */
  const LANE = COL / 2;
  const ROW = 44;        /* free space between stacked windows */
  const START = 80;      /* area to its first items; the line to the columns runs in its middle */
  const TRUNK = 130;     /* root to areas; the lines to the areas share a stretch halfway */
  const PORT = 52;       /* lines meet a window's side this far below its top, on the body under the tab */
  const BIG_TAB = 44;    /* the tab of the root and the areas is higher (map.html) */
  const RADIUS = 14;     /* the app's connector radius */

  /* tree = { root, areas: [{ id, row, cols }], kids: id -> [ids] }, size = id -> { w, h }.
     Returns { win: id -> {x, y, w, h}, line: id -> the points of the line that leads to it, rivals: id -> Set of ids }. */
  const place = (tree, size) => {
    const win = {}, line = {}, kids = id => tree.kids[id] || [];
    const root = win[tree.root] = { x: -ROOT_W / 2, y: 0, ...size(tree.root) };
    const highOf = ids => ids.reduce((s, id) => s + size(id).h + ROW, -ROW);
    const wideOf = ids => Math.max(0, ...ids.map(id => size(id).w));

    /* Two columns: items with children go to the inner one, because the children stand on the page's inner side, where they are
       on screen. The others go wherever it is shorter. */
    const columnsOf = area => {
      const items = kids(area.id);
      if (area.cols === 1) return [items, []];
      const inner = new Set(items.filter(id => kids(id).length)), of = isIn => items.filter(id => inner.has(id) === isIn);
      const outer = [];
      items.filter(id => !inner.has(id)).forEach(id => { if (highOf([...inner]) < highOf(outer)) inner.add(id); else outer.push(id); });
      return [of(true), of(false)];
    };

    const rows = ["top", "bottom"].map(row => tree.areas.filter(a => a.row === row));
    const rowWidth = areas => areas.length * (W + AREA_GAP) - AREA_GAP;
    const limit = Math.max(...rows.map(rowWidth)) / 2;   /* the columns stay between -limit and limit: that is on screen in the opening view */

    rows.forEach((areas, r) => {
      const up = r === 0, out = up ? -1 : 1;
      const near = up ? root.y - TRUNK : root.y + root.h + TRUNK;   /* the areas' edge that faces the root */
      const bus = near - out * TRUNK / 2;
      const first = near + out * (Math.max(...areas.map(a => size(a.id).h)) + START), strip = first - out * START / 2;

      /* windows on top of each other, from `y` away from the root; they start at x and are as wide as they are to side `dir` */
      const stack = (ids, x, dir, y) => ids.forEach(id => {
        const s = size(id);
        win[id] = { x: dir > 0 ? x : x - s.w, y: up ? y - s.h : y, ...s };
        y += out * (s.h + ROW);
      });
      /* The children of a window whose column ends at `edge`, on side `dir` (-1 left, 1 right): centred on it, but never nearer
         to the root than the first items, because the areas stand there. */
      const beside = (id, edge, dir) => {
        const p = win[id], own = kids(id), far = out * (p.y + p.h / 2) - highOf(own) / 2;
        const lane = edge + dir * LANE, x = edge + dir * COL;
        stack(own, x, dir, out * Math.max(out * first, far));
        own.forEach(kid => {
          const y = win[kid].y + PORT;
          line[kid] = [[dir < 0 ? p.x : p.x + p.w, p.y + PORT], [lane, p.y + PORT], [lane, y], [x, y]];
          beside(kid, x + dir * wideOf(own), dir);
        });
      };

      areas.forEach((area, i) => {
        const id = area.id, s = size(id), mid = -rowWidth(areas) / 2 + i * (W + AREA_GAP) + W / 2;
        const a = win[id] = { x: mid - W / 2, y: up ? near - s.h : near, ...s };
        /* A line that meets a window from above ends at the body: the tab does not reach over the whole width. */
        line[id] = [[0, up ? root.y + BIG_TAB : root.y + root.h], [0, bus], [mid, bus], [mid, up ? near : near + BIG_TAB]];

        /* The area's line comes down at `lane`. On its side `dir` stands the main column and then the children; a second column
           stands on its other side. One column: children go away from the page's middle. Two: towards it. */
        const [main, second] = columnsOf(area), dir = (area.cols === 1) === (mid < -1) ? -1 : 1;
        const mainW = wideOf(main), kidW = wideOf(main.flatMap(kids));
        const ahead = LANE + mainW + (kidW && COL + kidW), behind = LANE + wideOf(second);   /* room needed on both sides */
        const wish = area.cols === 1 ? mid - dir * (LANE + mainW / 2) : mid;   /* the columns centred under the area */
        const lane = Math.max((dir > 0 ? behind : ahead) - limit, Math.min(limit - (dir > 0 ? ahead : behind), wish));
        [[main, dir], [second, -dir]].forEach(([ids, side]) => {
          const x = lane + side * LANE;
          stack(ids, x, side, first);
          ids.forEach(item => {
            const y = win[item].y + PORT;
            line[item] = [[mid, up ? a.y + BIG_TAB : a.y + s.h], [mid, strip], [lane, strip], [lane, y], [x, y]];
            beside(item, x + side * wideOf(ids), side);
          });
        });
      });
    });
    return { win, line, rivals: rivalsOf(win, line, kids) };
  };

  const near = (a, b, gap) => a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap;
  const pieces = pts => pts.slice(1).map((q, i) => bounds([{ x: q[0], y: q[1], w: 0, h: 0 }, { x: pts[i][0], y: pts[i][1], w: 0, h: 0 }]));
  /* For everything that opens: what else shows a window too near to one of its windows, or in the way of a line? */
  const rivalsOf = (win, line, kids) => {
    const parts = Object.fromEntries(Object.keys(line).map(id => [id, pieces(line[id])]));
    const clash = (a, b) => near(win[a], win[b], ROW / 2) || parts[a].some(p => near(p, win[b], LANE / 3)) || parts[b].some(p => near(p, win[a], LANE / 3));
    const under = id => kids(id).flatMap(k => [k, ...under(k)]);
    const ids = Object.keys(line).filter(id => kids(id).length), rivals = Object.fromEntries(ids.map(id => [id, new Set()]));
    ids.forEach((a, i) => ids.slice(i + 1).forEach(b => {
      if (under(a).includes(b) || under(b).includes(a)) return;   /* they need each other */
      if (kids(a).some(k => kids(b).some(j => clash(k, j)))) { rivals[a].add(b); rivals[b].add(a); }
    }));
    return rivals;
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

  return { W, DEMO_W, ROOT_W, place, bounds, path };
})();
