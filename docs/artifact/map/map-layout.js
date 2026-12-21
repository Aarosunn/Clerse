/* Where every window stands and how the lines run. Pure: sizes in, places out; it never touches the page.

   Clerse in the middle, the areas in one tight column on each side. An area's features stand right beside it, in 1 or 2
   columns that grow outward; a feature's children stand in one more column, beside their feature.
   Every window has ONE place, whatever is open. The map stays small because places are shared: areas on one side use the same
   space, and so do the children of features in one area. So map.js keeps at most one area open per side and one feature per
   area; under that rule no two visible windows overlap. */
window.ClerseMapLayout = (() => {
  const ROOT_W = 340, AREA_W = 320, W = 370;   /* widths: the root, an area, a feature */
  const KID_W = 340;     /* a feature's children, demo windows too */
  const TRUNK = 56;      /* root to areas */
  const GUTTER = 44;     /* free lane between two columns; the lines run in it */
  const ROW = 16;        /* free space between stacked windows */
  const LANE = 16;       /* the line to the second column runs this far above the block */
  const BIG_PORT = 72;   /* lines meet a window's side this far below its top, on the body under the tab */
  const PORT = 56;
  const RADIUS = 14;     /* the app's connector radius */

  const stackOf = (ids, height) => ids.reduce((s, id) => s + height(id) + ROW, -ROW);

  /* Two columns: features with children go to the outer one, next to where their children stand. The last ones without
     children fill it up until both are about as high. */
  const columnsOf = (ids, cols, kids, height) => {
    if (cols === 1) return [ids];
    const outer = new Set(ids.filter(id => kids(id).length));
    for (const id of [...ids].reverse()) {
      const inner = ids.filter(k => !outer.has(k));
      if (stackOf([...outer, id], height) >= stackOf(inner, height)) break;
      outer.add(id);
    }
    return [ids.filter(id => !outer.has(id)), ids.filter(id => outer.has(id))];
  };

  /* tree = { root, areas: [{ id, side, cols }], kids: id -> [ids] }, height = id -> px.
     Returns { win: { id: {x, y, w, h} }, lines: [{ from, to, pts }] }, for all windows. */
  const place = (tree, height) => {
    const win = {}, lines = [], kids = id => tree.kids[id] || [];
    const put = (id, x, y, w) => (win[id] = { x, y, w, h: height(id) });
    const mid = height(tree.root) / 2;
    put(tree.root, -ROOT_W / 2, 0, ROOT_W);

    const areas = tree.areas.map(a => ({ ...a, columns: columnsOf(kids(a.id), a.cols || 1, kids, height) }));
    const sideOf = side => areas.filter(a => a.side === side);
    /* everything stays between these two: as high as the highest column needs */
    const H = Math.max(...["left", "right"].map(s => stackOf(sideOf(s).map(a => a.id), height)), ...areas.flatMap(a => a.columns.map(c => stackOf(c, height) + (a.columns.length > 1 ? 2 * LANE : 0))));
    const top = mid - H / 2, bottom = mid + H / 2;
    /* start of a stack of height h that is centred on y, moved only as far as needed to stay inside */
    const startAt = (y, h) => Math.max(top, Math.min(bottom - h, y - h / 2));

    ["left", "right"].forEach(side => {
      const out = side === "right" ? 1 : -1;
      const xOf = (inner, w) => (out > 0 ? inner : inner - w);   /* x of a window whose edge towards the root is at `inner` */
      const list = sideOf(side), areaIn = out * (ROOT_W / 2 + TRUNK), areaOut = areaIn + out * AREA_W;
      const trunk = areaIn - out * TRUNK / 2;
      let y = mid - stackOf(list.map(a => a.id), height) / 2;

      list.forEach(area => {
        const a = put(area.id, xOf(areaIn, AREA_W), y, AREA_W), port = a.y + BIG_PORT;
        y += a.h + ROW;
        lines.push({ from: tree.root, to: area.id, pts: [[out * ROOT_W / 2, mid], [trunk, mid], [trunk, port], [areaIn, port]] });

        const high = Math.max(...area.columns.map(c => stackOf(c, height))), over = area.columns.length > 1 ? LANE : 0;
        const y0 = startAt(a.y + a.h / 2, high + 2 * over) + over;
        const colIn = c => areaOut + out * (GUTTER + c * (W + GUTTER)), laneOf = inner => inner - out * GUTTER / 2;
        const kidIn = colIn(area.columns.length), kidLane = laneOf(kidIn);

        area.columns.forEach((ids, c) => {
          const inner = colIn(c), lane = laneOf(inner), first = laneOf(colIn(0));
          let fy = y0;
          ids.forEach(fid => {
            const f = put(fid, xOf(inner, W), fy, W), fp = f.y + PORT;
            fy += f.h + ROW;
            const over0 = c ? [[first, y0 - LANE], [lane, y0 - LANE]] : [];   /* over the first column to the second */
            lines.push({ from: area.id, to: fid, pts: [[areaOut, port], [first, port], ...over0, [lane, fp], [inner, fp]] });

            const own = kids(fid);
            let ky = startAt(f.y + f.h / 2, stackOf(own, height));
            own.forEach(kid => {
              const k = put(kid, xOf(kidIn, KID_W), ky, KID_W), kp = k.y + PORT;
              ky += k.h + ROW;
              lines.push({ from: fid, to: kid, pts: [[inner + out * W, fp], [kidLane, fp], [kidLane, kp], [kidIn, kp]] });
            });
          });
        });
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

  return { ROOT_W, AREA_W, W, KID_W, place, bounds, path };
})();
