/* Takes the still pictures of the feature map: plays every scene of map-demos.js and map-mocks.js on the real page and keeps
   its end state (or the moment named in MOMENT) as pictures/<feature id>.webp. The map does not load this file.

   Run it again when a scene or the page it plays on changes, from any folder:
     PLAYWRIGHT=<folder of playwright-core> CHROMIUM=<the browser's binary> node capture.cjs [feature id ...]
   It needs the artifact served over http (default http://localhost:8766/map/map.html, or set MAP) and ImageMagick (`magick`). */
const { execFileSync } = require("child_process"), fs = require("fs"), os = require("os"), path = require("path");
const { chromium } = require(process.env.PLAYWRIGHT || "playwright-core");
const MAP = process.env.MAP || "http://localhost:8766/map/map.html";
const WIDTH = 1112;          /* twice the picture's width on the map */
const MAX = 60 * 1024;       /* bytes */
const AT_ONCE = 4;           /* scenes that play side by side */

/* scenes whose end says less than their middle: what to wait for in the page, then how long (ms) */
const MOMENT = {
  "cv-tile": [".bmark.on", 2200],                   /* the window in the hand, the box round its new place */
  "cv-fold": [".cwin.maxed", 900],                  /* full screen */
  "cv-focus": [".focus-stage .cwin.fo", 700],       /* the others dimmed */
  "hub-mark": [".cm-tr.marked ~ .cm-tr.marked ~ .cm-tr.marked", 300],                 /* three marked, not yet moved */
  "co-send": [".cqueued", 500],                     /* the next message waits in line */
  "co-model": ['#pop-model [data-acct="1"].on', 700],                                /* the second account and its models */
  "ch-live": [".cwin.busy", 2700],                  /* half an answer */
  "ch-plan": [".cprog.open .cp-list li.done:nth-child(2)", 700],                     /* two steps done, one running */
  "ch-ask": [".tq", 1000],                          /* the question, not yet answered */
  "br-fold": [".cwin .batt.on", 900],                /* the folded branch, shown on its message */
  "perm-card": [".tperm", 1200],                    /* the question, not yet answered */
  "perm-modes": ['.pmode[data-m="bypass"]', 500],   /* a mode that is not the usual one */
  "set-usage": ['.cs-seg .on[data-act="cby"][data-i="2"]', 700],                     /* cost by model: the list of canvases names projects */
};

const shoot = async (browser, id) => {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } }), page = await context.newPage();   /* its own storage */
  await page.goto(MAP);
  await page.evaluate(async () => {
    document.body.innerHTML = '<iframe style="position:fixed;inset:0;width:1280px;height:800px;border:0"></iframe>';
    const f = document.querySelector("iframe");
    await new Promise(done => { f.onload = done; f.src = ClerseMapDemos.page; });
    await ClerseMapDemos.prepare(f.contentWindow);
  });
  const play = page.evaluate(id => (ClerseMapDemos.scenes[id] || ClerseMapMocks.scenes[id]).play(document.querySelector("iframe").contentWindow), id);
  if (MOMENT[id]) {
    play.catch(() => {});   /* the page closes while the scene still runs */
    await page.frameLocator("iframe").locator(MOMENT[id][0]).first().waitFor();
    await page.waitForTimeout(MOMENT[id][1]);
  } else { await play; await page.waitForTimeout(700); }
  await page.frames()[1].addStyleTag({ content: ".lkdot { display: none !important; }" });   /* no demo pointer */
  const png = path.join(fs.mkdtempSync(path.join(os.tmpdir(), "map-")), id + ".png"), webp = path.join(__dirname, id + ".webp");
  await page.screenshot({ path: png });
  await context.close();
  let quality = 90;
  do { execFileSync("magick", [png, "-resize", WIDTH + "x", "-strip", "-quality", String(quality), webp]); quality -= 8; } while (fs.statSync(webp).size > MAX && quality > 30);
  fs.rmSync(path.dirname(png), { recursive: true });
  console.log(id, Math.round(fs.statSync(webp).size / 1024) + " KB");
};

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
  const page = await browser.newPage(); await page.goto(MAP);
  const all = await page.evaluate(() => Object.keys({ ...ClerseMapMocks.scenes, ...ClerseMapDemos.scenes }));
  const todo = process.argv.length > 2 ? process.argv.slice(2) : all;
  await Promise.all(Array.from({ length: AT_ONCE }, async () => { while (todo.length) await shoot(browser, todo.shift()); }));
  await browser.close();
})().catch(err => { console.error(err); process.exit(1); });
