/* Clerse presentation: a slide layer over the preview. Loaded before demo.js so its key handler runs first and owns the keys.
   Keys: right arrow / space / PageDown / click = advance, left arrow / PageUp = back, d = deck off and on.
   Slide list on the left (s = hide and show, ?side=0 starts hidden): click a slide or a demo step to jump. Up / down = previous / next slide, Home / End = first / last.
   #slide-N opens slide N. ?deck=0 or #deck-off starts with the deck off (the plain preview).
   Slide 5 is the live demo: the layer turns transparent and each advance plays one DEMO step (demo.js).
   Every benchmark number comes from window.BENCH (bench-data.js); a missing one renders as "pending".
   window.DECK = { go(n), advance(), back(), toggle(), current, step, on } */
(() => {
  const B = window.BENCH || {};
  const ok = v => typeof v === "number" && isFinite(v);
  const pend = '<span class="dk-pend">pending</span>';
  const usd = v => !ok(v) ? pend : "$" + (v >= 0.1 ? v.toFixed(2) : v >= 0.01 ? v.toFixed(3) : v.toFixed(4));
  const secs = v => ok(v) ? v.toFixed(2) + " s" : pend;
  const kt = v => ok(v) ? (v >= 9950 ? Math.round(v / 1000) : (v / 1000).toFixed(1)) + "k" : "pending";
  const med = a => { const s = (a || []).filter(ok).sort((x, y) => x - y); return s.length ? s[s.length >> 1] : null; };
  const pick = (o, ...names) => { for (const n of names) if (o && o[n] != null) return o[n]; return null; };
  const foot = (...lines) => `<div class="dk-foot">${lines.filter(Boolean).join("<br>")}</div>`;
  /* a benchmark slide has two steps: 0 = the test (question, how it works, what is measured), 1 = the result and what it means */
  const test = (name, ask, how, measure) => `<div class="bt"><div class="dk-h">${name}</div><div class="bt-q">${ask}</div>
    <div class="bt-c"><div><h4>How the test works</h4>${how}</div><div><h4>What is measured</h4>${measure}</div></div></div>`;
  const so = t => `<div class="br-so"><b>So</b><div>${t}</div></div>`;
  const li = (...a) => `<ul>${a.map(x => `<li>${x}</li>`).join("")}</ul>`;
  const SETUPS = [["clean", "clean setup"], ["owner", "my setup"]];

  /* ---- 1: title. Step 0 = name and author only; step 1 = logo spins in (one spin, then one eye spin), title moves up, description and tags fade in ---- */
  const MARK_BODY = "M109.6 237.2C113.9 237.2 119.5 237.3 122.4 239.8C125.4 242.2 126.4 247.8 127.2 252.0C128.0 256.2 127.1 260.8 127.4 265.1C127.7 269.5 128.1 273.9 128.9 278.1C129.6 282.4 132.0 286.7 131.7 290.7C131.5 294.7 130.2 299.7 127.5 302.2C124.7 304.7 119.4 304.5 115.3 305.5C111.1 306.4 106.5 306.5 102.4 307.9C98.3 309.2 94.2 311.2 90.7 313.6C87.1 316.0 83.7 319.1 81.1 322.5C78.5 325.9 76.2 329.8 74.8 333.7C73.4 337.7 72.5 342.0 72.5 346.1C72.6 350.3 73.4 354.7 75.2 358.4C76.9 362.1 79.8 365.8 83.1 368.5C86.4 371.1 90.7 373.1 94.8 374.2C99.0 375.3 103.7 375.4 108.0 375.0C112.3 374.7 116.7 373.4 120.7 371.9C124.8 370.4 128.7 368.3 132.3 365.8C135.8 363.4 138.7 359.9 142.0 357.2C145.4 354.6 148.5 350.6 152.1 350.0C155.8 349.4 160.4 351.4 163.9 353.5C167.3 355.7 169.8 359.8 172.9 362.8C176.0 365.9 179.2 368.7 182.5 371.6C185.7 374.5 189.4 377.0 192.3 380.2C195.2 383.4 199.1 387.1 199.7 390.8C200.3 394.6 197.9 399.2 195.8 402.7C193.7 406.3 189.3 408.6 186.9 412.1C184.4 415.7 182.5 419.8 181.2 424.0C179.9 428.1 179.1 432.5 179.1 436.8C179.1 441.1 179.5 445.8 181.1 449.8C182.6 453.8 185.1 458.0 188.4 460.7C191.6 463.5 196.2 465.5 200.4 466.1C204.5 466.7 209.3 465.7 213.2 464.2C217.2 462.8 220.8 460.1 224.0 457.4C227.2 454.6 230.0 451.3 232.3 447.8C234.7 444.3 236.7 440.4 238.1 436.3C239.4 432.3 238.8 427.4 240.4 423.6C242.1 419.9 244.5 415.5 247.8 413.8C251.2 412.1 256.2 413.2 260.4 413.5C264.6 413.8 268.9 415.1 273.2 415.7C277.5 416.4 281.9 416.9 286.2 417.3C290.5 417.6 294.9 417.9 299.3 417.9C303.6 417.9 308.0 417.7 312.3 417.1C316.7 416.6 321.0 415.7 325.2 414.7C329.4 413.8 333.6 412.5 337.8 411.3C341.9 410.1 346.0 408.7 350.1 407.4C354.3 406.1 358.4 404.2 362.7 403.6C366.9 403.0 371.4 403.6 375.8 403.6C380.2 403.6 384.6 403.8 388.9 403.4C393.2 403.0 398.0 402.9 401.6 401.0C405.2 399.1 408.8 395.6 410.7 391.9C412.6 388.3 413.5 383.3 412.9 379.2C412.3 375.1 409.9 370.4 407.0 367.4C404.1 364.4 399.4 363.0 395.4 361.2C391.4 359.4 387.2 358.1 383.1 356.7C379.0 355.3 374.8 353.8 370.7 352.6C366.6 351.3 362.6 349.4 358.4 349.0C354.3 348.7 350.0 349.5 345.9 350.3C341.7 351.2 337.7 353.2 333.5 354.3C329.3 355.5 325.1 356.4 320.8 357.2C316.5 357.9 312.2 358.6 307.9 358.9C303.6 359.2 299.2 359.3 294.8 359.0C290.5 358.7 286.2 358.2 281.9 357.3C277.7 356.4 273.5 355.1 269.4 353.8C265.3 352.4 261.3 350.8 257.3 349.2C253.4 347.5 249.4 345.7 245.6 343.7C241.8 341.7 237.9 339.6 234.3 337.1C230.7 334.6 227.2 332.0 224.0 329.0C220.9 326.0 217.9 322.7 215.2 319.2C212.6 315.8 210.2 312.1 208.0 308.3C205.8 304.6 203.8 300.7 202.0 296.7C200.1 292.8 198.4 288.8 197.0 284.7C195.6 280.6 194.4 276.4 193.5 272.1C192.7 267.8 192.2 263.5 192.0 259.2C191.8 254.8 192.0 250.5 192.3 246.2C192.7 241.9 193.3 237.6 194.0 233.3C194.7 229.1 195.6 224.9 196.7 220.7C197.7 216.5 198.9 212.3 200.4 208.2C201.9 204.1 203.7 200.1 205.8 196.3C207.9 192.5 210.4 188.8 213.1 185.4C215.8 181.9 218.9 178.8 222.0 175.8C225.2 172.7 228.5 169.9 231.9 167.3C235.4 164.6 238.9 162.1 242.6 159.8C246.3 157.5 250.1 155.3 254.1 153.6C258.1 151.8 262.2 150.4 266.4 149.2C270.6 148.1 274.9 147.4 279.2 146.8C283.5 146.3 287.8 146.1 292.2 146.0C296.5 145.8 300.8 145.9 305.1 146.2C309.4 146.4 313.7 146.7 318.0 147.4C322.3 148.0 326.6 148.9 330.7 150.2C334.9 151.5 339.0 153.2 342.9 155.2C346.8 157.1 350.5 159.5 354.1 161.9C357.6 164.4 360.9 167.3 364.3 170.1C367.6 172.9 370.5 176.4 374.1 178.7C377.6 181.0 381.7 182.9 385.8 184.0C389.9 185.1 394.3 185.6 398.6 185.3C402.8 185.1 407.3 184.3 411.3 182.7C415.3 181.1 419.3 178.7 422.5 175.7C425.7 172.8 428.5 168.9 430.4 165.0C432.2 161.1 433.2 156.4 433.5 152.1C433.7 147.8 432.5 143.5 431.9 139.2C431.2 134.9 428.6 130.0 429.6 126.3C430.7 122.6 435.1 119.6 438.2 116.7C441.4 113.9 445.7 112.0 448.7 109.0C451.8 106.0 454.5 102.4 456.6 98.7C458.7 95.0 460.4 90.9 461.4 86.7C462.4 82.6 463.0 78.2 462.8 74.0C462.6 69.7 461.9 65.2 460.2 61.4C458.4 57.5 455.7 53.5 452.4 50.8C449.0 48.1 444.4 46.2 440.2 45.4C435.9 44.7 431.1 45.2 426.9 46.3C422.7 47.4 418.6 49.5 415.0 51.8C411.4 54.1 408.1 57.1 405.1 60.2C402.2 63.3 399.5 66.8 397.3 70.5C395.1 74.2 394.7 79.1 392.2 82.4C389.7 85.7 386.1 89.5 382.3 90.4C378.5 91.3 373.8 89.0 369.6 87.8C365.5 86.6 361.5 84.7 357.4 83.2C353.3 81.8 349.3 80.3 345.1 79.1C341.0 77.8 336.8 76.5 332.5 75.5C328.3 74.5 324.0 73.7 319.6 73.2C315.3 72.7 310.9 72.5 306.6 72.4C302.2 72.4 297.8 72.8 293.5 73.2C289.1 73.5 284.8 74.0 280.5 74.6C276.2 75.2 271.9 75.8 267.7 76.6C263.4 77.4 259.1 78.2 254.9 79.3C250.7 80.5 246.6 81.8 242.5 83.3C238.5 84.9 234.5 86.6 230.6 88.5C226.6 90.3 222.9 93.4 218.8 94.5C214.7 95.6 209.3 96.7 205.9 95.0C202.5 93.4 200.6 88.4 198.4 84.7C196.1 81.0 195.1 76.5 192.6 72.9C190.1 69.4 186.9 66.0 183.4 63.4C179.9 60.8 175.8 58.7 171.7 57.4C167.6 56.0 163.0 55.2 158.8 55.4C154.6 55.5 150.0 56.4 146.3 58.4C142.6 60.3 138.9 63.4 136.6 66.8C134.3 70.3 132.9 74.9 132.4 79.1C131.9 83.2 132.6 87.8 133.6 91.9C134.7 96.0 136.6 100.0 138.7 103.6C140.9 107.3 143.5 110.8 146.5 113.8C149.4 116.9 153.7 119.0 156.5 122.0C159.3 125.1 162.9 128.5 163.4 132.1C163.9 135.7 161.4 139.8 159.6 143.6C157.8 147.3 154.8 150.8 152.6 154.5C150.5 158.2 148.5 162.1 146.5 166.0C144.5 169.9 143.6 174.8 140.8 177.8C138.0 180.7 133.6 183.6 129.8 183.8C126.1 184.0 122.1 180.5 118.2 178.7C114.4 177.0 110.6 174.5 106.5 173.1C102.5 171.8 98.2 171.0 93.9 170.6C89.7 170.2 85.3 170.2 81.1 170.7C76.9 171.2 72.5 172.0 68.6 173.6C64.6 175.2 60.5 177.3 57.3 180.2C54.2 183.1 51.3 187.1 49.7 191.1C48.2 195.1 47.8 200.0 48.2 204.2C48.7 208.5 50.5 212.8 52.6 216.6C54.7 220.3 57.6 223.8 60.7 226.7C63.9 229.7 67.6 232.3 71.4 234.3C75.2 236.3 79.5 237.8 83.7 238.7C87.9 239.6 92.4 239.9 96.7 239.6C101.0 239.4 105.3 237.1 109.6 237.2Z";
  const MARK_EYE = "M336.0 215.5C331.7 214.9 327.1 215.9 322.7 216.0C318.2 216.0 313.8 215.6 309.3 215.6C304.8 215.7 299.9 214.9 295.9 216.5C292.0 218.1 287.7 221.6 285.6 225.3C283.5 229.0 283.7 234.2 283.4 238.6C283.1 243.1 283.8 247.6 283.9 252.1C284.0 256.6 283.4 261.2 283.9 265.5C284.5 269.9 284.8 275.0 287.1 278.4C289.4 281.9 293.7 284.9 297.7 286.3C301.7 287.7 306.5 286.7 311.0 286.8C315.4 286.8 319.9 286.6 324.4 286.6C328.8 286.7 333.4 288.0 337.7 287.3C342.1 286.6 347.1 285.4 350.3 282.7C353.5 279.9 355.8 275.0 356.9 270.8C357.9 266.5 356.8 261.7 356.7 257.2C356.6 252.7 356.5 248.2 356.4 243.7C356.2 239.3 357.2 234.4 355.9 230.3C354.6 226.3 351.9 221.7 348.6 219.3C345.3 216.8 340.4 216.0 336.0 215.5Z";
  const titleHtml = () => `<div class="dk-t1">
    <div class="dk-t1-logo"><svg class="dk-t1-svg" viewBox="38 38 436 436" aria-hidden="true">
      <path class="lg-b" fill="#B4473A" d="${MARK_BODY}"/>
      <g class="dk-t1-eyed"><g class="dk-t1-eye"><path class="lg-e" fill="#F1E3C8" d="${MARK_EYE}"/></g></g>
    </svg></div>
    <div class="dk-t1-pick">${window.logoPicker ? logoPicker() : ""}</div>
    <div class="dk-t1-title">Clerse</div>
    <div class="dk-t1-desc">Infinite canvas UI control surface for coding agents</div>
    <div class="dk-t1-tags"><span>Powerfully organized</span><span>Extensible</span></div>
    <div class="dk-t1-author">Aaron Sun · EECS 498/598 Open Source Innovation and Impact</div>
    <div class="dk-t1-tags dk-t1-prov"><span>Works across providers</span></div></div>`;
  const titleInit = sec => (step, anim) => {
    sec.classList.remove("dk-t1-play");
    if (step === 1 && anim) { void sec.offsetWidth; sec.classList.add("dk-t1-play"); }
  };

  /* ---- 2: the problem. A long terminal chat. Steps 1 to 4 hunt four pieces in it (scroll up, down, up, then far up, give up and ask again),
     highlight only. Step 5: the four pieces pop up together. Step 6: the terminal scrolls and they fly into the map as cards.
     Step 7: the terminal goes, the map stays ---- */
  const pbOk = (n, names) => [["a", "● Bash(cargo test --workspace)"], ["", `  ⎿  running ${n} tests`], ...names.map(t => ["", "     test " + t + " ... ok"])];
  const PB_T = ["permissions::deny_on_drop", "permissions::allow_once", "permissions::allow_always", "permissions::queue_order", "settings::defaults",
    "settings::load_missing", "ipc::roundtrip", "ipc::bad_frame", "ipc::events_subscribe", "ipc::lagged_disconnect", "store::branch_insert",
    "store::preorder", "store::resume_cache", "store::restart_recovery", "claude::parse_delta", "claude::unknown_type", "claude::env_scrub", "claude::fork_args"];
  const PB_RQ = "How did permission requests wait before?";
  const PB_LINES = [
    ["u", "> How do permission requests wait today?", "dq"],
    ["a", "● Read(crates/clerse-daemon/src/permissions.rs)"], ["", "  ⎿  Read 212 lines"],
    ["a", "● Search(pattern: \"oneshot\", path: \"crates\")"], ["", "  ⎿  Found 3 files"],
    ["a", "● They wait on a oneshot channel in permissions.rs.\n  Nothing ever times out.", "da"],
    ["u", "> Where is the channel created?"],
    ["a", "● Read(crates/clerse-daemon/src/ipc.rs)"], ["", "  ⎿  Read 341 lines"],
    ["a", "● In handle_request(): one sender per request,\n  kept in a map keyed by request id."],
    ["u", "> Show me the struct."],
    ["a", "● Read(crates/clerse-daemon/src/permissions.rs)"], ["", "  ⎿  Read 45 lines"],
    ...["20  pub struct Pending {", "21      id: RequestId,", "22      tool: String,", "23      input: Value,", "24      tx: oneshot::Sender<Answer>,",
      "25      asked_at: Instant,", "26  }", "27", "28  impl Pending {", "29      pub fn answer(self, a: Answer) {", "30          let _ = self.tx.send(a);", "31      }", "32  }"].map(t => ["x", "     " + t]),
    ["a", "● asked_at is stored but never read."],
    ["u", "> What happens to a waiting request on restart?"],
    ["a", "● Read(crates/clerse-daemon/src/store.rs)"], ["", "  ⎿  Read 518 lines"],
    ["a", "● Search(pattern: \"Pending\", path: \"crates\")"], ["", "  ⎿  Found 6 matches"],
    ...["ipc.rs:88          pending.insert(id, p);", "ipc.rs:131         pending.remove(&id)", "permissions.rs:20  pub struct Pending {",
      "permissions.rs:57  fn ask(&self) -> Pending", "store.rs:402       // pending is not stored", "main.rs:61         let pending = Map::new();"].map(t => ["x", "     " + t]),
    ["a", "● The map lives in memory only. On restart every\n  waiting request is dropped and its turn hangs."],
    ["u", "> Does the UI show anything while it waits?"],
    ["a", "● Read(crates/clerse-ui/src/permission_card.rs)"], ["", "  ⎿  Read 164 lines"],
    ["a", "● A card with Allow and Deny. No timer, and no\n  hint that the turn is blocked."],
    ["u", "> Run the tests so we know where we start."],
    ...pbOk(212, PB_T), ["", "     test result: ok. 212 passed; 0 failed"],
    ["u", "> Make them time out and deny.", "aq"],
    ["a", "● Read(crates/clerse-daemon/src/settings.rs)"], ["", "  ⎿  Read 88 lines"],
    ["a", "● Update(crates/clerse-daemon/src/settings.rs)"], ["", "  ⎿  Added 14 lines"], ["d", "     41 +    pub permission_timeout_s: u64,"],
    ["a", "● Update(crates/clerse-daemon/src/permissions.rs)"], ["", "  ⎿  Added 38 lines, removed 4"], ["d", "     96 +    spawn(sweep(pending.clone(), timeout));"],
    ["a", "● Added a sweep task. Every second it denies\n  requests older than the timeout.", "aa"],
    ...pbOk(214, PB_T.slice(0, 16)), ["", "     test permissions::timeout_denies ... ok"], ["dr", "     test permissions::timeout_clamps ... FAILED"],
    ["", "     ---- permissions::timeout_clamps stdout ----"], ["dr", "     assertion `left == right` failed"], ["", "       left: 0"], ["", "      right: 5"],
    ["dr", "     test result: FAILED. 213 passed; 1 failed"],
    ["a", "● A timeout of 0 slips through. Clamping it."],
    ["a", "● Update(crates/clerse-daemon/src/settings.rs)"], ["", "  ⎿  Added 3 lines"], ["d", "     44 +        .clamp(5, 600)"],
    ["a", "● Bash(cargo test --workspace)"], ["", "  ⎿  test result: ok. 214 passed; 0 failed"],
    ["u", "> Run clippy."],
    ["a", "● Bash(cargo clippy --workspace --all-targets)"],
    ...["Checking clerse-protocol v0.1.0", "Checking clerse-daemon v0.1.0", "Checking clerse-theme v0.1.0", "Checking clerse-ui v0.1.0"].map(t => ["", "     " + t]),
    ["dr", "     warning: this `if` has identical blocks"], ["", "       --> crates/clerse-daemon/src/permissions.rs:131"],
    ["a", "● Merging the two blocks."],
    ["a", "● Update(crates/clerse-daemon/src/permissions.rs)"], ["", "  ⎿  Added 2 lines, removed 6"],
    ["a", "● Bash(cargo clippy --workspace --all-targets)"], ["", "  ⎿  Finished dev profile in 3.4s"],
    ["u", "> btw what does clamp do to a bad value?", "cq"],
    ["a", "● It pulls the value back into the allowed range:\n  0 becomes 5, and 9000 becomes 600.", "ca"],
    ["u", "> Show me the sweep."],
    ["a", "● Read(crates/clerse-daemon/src/permissions.rs)"], ["", "  ⎿  Read 20 lines"],
    ...["140  async fn sweep(p: Pending, t: Duration) {", "141      loop {", "142          sleep(Duration::from_secs(1)).await;",
      "143          p.lock().retain(|r| r.fresh(t));", "144      }", "145  }"].map(t => ["x", "     " + t]),
    ["a", "● It wakes once a second, even with nothing waiting."],
    ["u", "> Is that a problem on a laptop?"],
    ["a", "● Small, but it keeps the CPU from idling. A timeout\n  per request would only wake when needed."],
    ["u", "> Try a plain timeout instead.", "bq"],
    ["a", "● Update(crates/clerse-daemon/src/permissions.rs)"], ["", "  ⎿  Added 12 lines, removed 31"],
    ["dr", "    140 -  async fn sweep(p: Pending, t: Duration) {"], ["d", "    140 +  timeout(t, rx).await.unwrap_or(Deny)"],
    ["a", "● Bash(cargo test --workspace)"], ["", "  ⎿  test result: ok. 214 passed; 0 failed"],
    ["a", "● Swapped the sweep for a timeout on each request.\n  No idle wakeups; 214 tests pass.", "ba"],
    ["u", "> Add a test for a late answer after the deny."],
    ["a", "● Update(crates/clerse-daemon/tests/permissions.rs)"], ["", "  ⎿  Added 26 lines"],
    ...pbOk(215, PB_T), ["", "     test permissions::late_answer ... ok"], ["", "     test result: ok. 215 passed; 0 failed"],
    ["u", "> Update PROTOCOL.md for the timeout."],
    ["a", "● Update(docs/spec/PROTOCOL.md)"], ["", "  ⎿  Added 9 lines"],
    ["u", "> Commit it."],
    ["a", "● Bash(git commit -am \"permissions time out and deny\")"],
    ["", "  ⎿  [main 4f2c9e1] permissions time out and deny"], ["", "     4 files changed, 61 insertions(+), 41 deletions(-)"],
    ["a", "● Committed 4f2c9e1."],
    ["u rx", "> " + PB_RQ + '<span class="dk-pb-twice">asked twice</span>', "rq"],
    ["a rx", "● Read(crates/clerse-daemon/src/permissions.rs)"], ["rx", "  ⎿  Read 220 lines"],
    ["a rx", "● On a oneshot channel in permissions.rs.\n  Nothing ever timed out.", "ra"]];
  const pbLine = ([c, t, id]) => `<div class="${c}"${id ? ` data-m="${id}"` : ""}${/\brx\b/.test(c) ? " hidden" : ""}>${t}</div>`;
  /* the map: data-c = arrival order (0 = A, 1 = B, 2 = C, 3 = D) */
  const pbCard = (c, x, y, kind, tab, q, a, extra) => `<div class="dk-pb-node ${kind}" data-c="${c}" style="left:${x}px;top:${y}px">
      <div class="dk-pb-ghost"></div>
      <div class="dk-pb-card"><div class="dk-pb-tab">${tab}</div><div class="dk-pb-cb"><div class="dk-pb-bub">${q}</div><div class="dk-pb-rep">${a}</div></div>${extra || ""}</div></div>`;
  const problemHtml = () => `<div class="dk-h">A terminal chat is one long scroll</div>
    <div class="dk-pb-term">
      <div class="dk-pb-bar"><i></i><i></i><i></i><span>~/Dev/clerse</span><span>claude</span></div>
      <div class="dk-pb-body">
        <div class="dk-pb-view"><div class="dk-pb-in">${PB_LINES.map(pbLine).join("")}</div></div>
        <div class="dk-pb-track"><div class="dk-pb-thumb"></div></div>
      </div>
      <div class="dk-pb-inp">&gt; <b></b><i></i></div>
    </div>
    <div class="dk-pb-pin">you are here</div>
    <div class="dk-pb-set">${["a", "b", "c", "r"].map(k => `<div class="dk-pb-chip">${["q", "a"].map(x => { const L = PB_LINES.find(l => l[2] === k + x);
      return `<div>${k + x === "rq" ? "> " + PB_RQ : L[1]}</div>`; }).join("")}</div>`).join("")}</div>
    <div class="dk-pb-canvas">
      <svg class="dk-pb-edges" aria-hidden="true"><path class="trunk" pathLength="1"/><path class="branch" pathLength="1"/><path class="branch" pathLength="1"/>
        <circle class="trunk" r="6"/><circle class="branch" r="6"/><circle class="branch" r="6"/></svg>
      ${pbCard(3, 36, 34, "key", "main", "How did requests wait?", "On a oneshot channel. Nothing ever timed out.", '<div class="dk-pb-need">needed answer</div><div class="dk-pb-tw">asked twice</div>')}
      ${pbCard(0, 36, 320, "", "main", "Time out and deny.", "Added a sweep task that denies late requests.")}
      ${pbCard(1, 432, 232, "br", "retry", "Try a plain timeout instead.", "Swapped the sweep for a timeout. Tests pass.")}
      ${pbCard(2, 432, 556, "br", "side question", "What does clamp do?", "Pulls a bad value back into range: 0 becomes 5.")}
    </div>
    <div class="dk-pb-fly"></div>
    <div class="dk-pb-last dk-line">Same chat,<br>now a map.</div>`;
  const problemInit = sec => {
    const $ = s => sec.querySelector(s), view = $(".dk-pb-view"), inner = $(".dk-pb-in"), thumb = $(".dk-pb-thumb"), track = $(".dk-pb-track"),
      typed = $(".dk-pb-inp b"), fly = $(".dk-pb-fly"), extra = [...sec.querySelectorAll(".dk-pb-in .rx")], chips = [...sec.querySelectorAll(".dk-pb-chip")];
    const nodes = [0, 1, 2, 3].map(i => $(`.dk-pb-node[data-c="${i}"]`)), paths = [...sec.querySelectorAll(".dk-pb-edges path")], dots = [...sec.querySelectorAll(".dk-pb-edges circle")];
    const pieces = ["a", "b", "c", "r"].map(k => ({ q: $(`[data-m="${k}q"]`), a: $(`[data-m="${k}a"]`) }));
    const EDGES = [[3, 0], [3, 1], [0, 2]];   /* parent, child: D to A is the trunk; retry B and side question C branch off */
    let run = 0, anims = [], off = 0;
    const later = (my, ms, f) => setTimeout(() => { if (my === run) f(); }, ms);
    const go = (el, kf, o) => { const a = el.animate(kf, o); anims.push(a); return a; };
    const maxOff = () => Math.max(0, inner.offsetHeight - view.clientHeight);
    /* offset (px the content is pushed down, 0 = bottom) that centres a piece's question and answer in the view */
    const offFor = P => Math.round(Math.min(maxOff(), Math.max(0, inner.offsetHeight - view.clientHeight / 2 - (P.q.offsetTop + P.a.offsetTop + P.a.offsetHeight) / 2)));
    const thumbAt = t => { const H = inner.offsetHeight, V = view.clientHeight, T = track.clientHeight, th = Math.max(40, Math.round(T * V / H));
      return { th, y: Math.round((T - th) * (1 - t / Math.max(1, H - V))) }; };
    const scroll = (t, ms) => {
      const g0 = thumbAt(off), g1 = thumbAt(t), from = off; off = t;
      thumb.style.height = g1.th + "px"; inner.style.transform = `translateY(${t}px)`; thumb.style.transform = `translateY(${g1.y}px)`;
      if (!ms) return;
      const o = { duration: ms, easing: "cubic-bezier(.45, 0, .2, 1)" };
      go(inner, [{ transform: `translateY(${from}px)` }, { transform: `translateY(${t}px)` }], o);
      go(thumb, [{ transform: `translateY(${g0.y}px)` }, { transform: `translateY(${g1.y}px)` }], o);
    };
    const dur = d => Math.round(Math.min(3000, 520 + 36 * Math.sqrt(Math.abs(d))));   /* longer distance, longer scroll, but not linearly */
    const mark = (P, cls) => [P.q, P.a].forEach(e => { e.classList.toggle("hl", cls === "hl"); e.classList.toggle("got", cls === "got"); });
    /* connectors: from the parent's reply to the child's tab. Offsets ignore transforms, so this is right in every step */
    const edges = () => EDGES.forEach(([p, c], i) => {
      const P = nodes[p], C = nodes[c], on = P.classList.contains("in") && C.classList.contains("in"), rep = P.querySelector(".dk-pb-rep");
      const tx = C.offsetLeft + C.querySelector(".dk-pb-tab").offsetWidth / 2, ty = C.offsetTop + 2;
      let d, sx, sy;
      if (i === 0) { sx = tx; sy = P.offsetTop + P.querySelector(".dk-pb-card").offsetHeight; d = `M${sx} ${sy}V${ty}`; }
      else { sx = P.offsetLeft + P.offsetWidth; sy = P.offsetTop + rep.offsetTop + rep.offsetHeight / 2; d = `M${sx} ${sy}C${tx} ${sy} ${tx} ${sy} ${tx} ${ty}`; }
      paths[i].setAttribute("d", d); dots[i].setAttribute("cx", sx); dots[i].setAttribute("cy", sy);
      paths[i].classList.toggle("on", on); dots[i].classList.toggle("on", on);
    });
    const rel = el => { const s = sec.getBoundingClientRect(), k = s.width / 1920, r = el.getBoundingClientRect();
      return { left: (r.left - s.left) / k, top: (r.top - s.top) / k, width: r.width / k, height: r.height / k }; };
    const px = r => ({ left: r.left + "px", top: r.top + "px", width: r.width + "px", height: r.height + "px" });
    /* one terminal line lifts, travels and turns into a part of a card: the box morphs, the mono text fades out, the card text fades in */
    const flyOne = (src, dst, kind, delay) => {
      const a = rel(src), b = rel(dst), el = document.createElement("div");
      el.className = "dk-pb-fl " + kind; el.innerHTML = '<span class="s"></span><span class="t"></span>';
      el.firstChild.textContent = src.firstChild.textContent; el.firstChild.style.width = a.width + "px";
      el.lastChild.textContent = dst.textContent; el.lastChild.style.width = b.width + "px";
      fly.appendChild(el);
      const o = { duration: 1150, delay, easing: "cubic-bezier(.55, 0, .2, 1)", fill: "both" };
      const end = kind === "bub" ? { backgroundColor: "#34312F", color: "#ECEBE7", borderRadius: "16px 16px 4px 16px" } : { backgroundColor: "rgba(33, 31, 30, 0)", color: "#ECEBE7", borderRadius: "8px" };
      go(el, [{ ...px(a), backgroundColor: "#ECEBE7", color: "#141313", borderRadius: "8px", boxShadow: "0 0 0 rgba(0,0,0,0)", offset: 0 },
        { ...px({ ...a, top: a.top - 12 }), backgroundColor: "#ECEBE7", color: "#141313", borderRadius: "10px", boxShadow: "0 26px 50px rgba(0,0,0,.55)", offset: .18 },
        { ...px(b), ...end, boxShadow: "0 10px 30px rgba(0,0,0,.3)", offset: 1 }], o);
      go(el.firstChild, [{ opacity: 1 }, { opacity: 1, offset: .3 }, { opacity: 0, offset: .6 }, { opacity: 0 }], o);
      go(el.lastChild, [{ opacity: 0 }, { opacity: 0, offset: .45 }, { opacity: 1, offset: .85 }, { opacity: 1 }], o);
      return el;
    };
    /* step 6: every popped-up piece flies from its chip into its card, one piece after another */
    const flyAll = my => chips.forEach((ch, i) => {
      const n = nodes[i], d = i * 260, f = [flyOne(ch.children[0], n.querySelector(".dk-pb-bub"), "bub", d), flyOne(ch.children[1], n.querySelector(".dk-pb-rep"), "rep", d + 110)];
      later(my, 1260 + d, () => {
        n.classList.add("in"); edges();
        go(n.querySelector(".dk-pb-cb"), [{ boxShadow: "0 0 0 0 rgba(141,181,146,.55)" }, { boxShadow: "0 0 0 16px rgba(141,181,146,0)" }], { duration: 650, easing: "ease-out" });
        f.forEach(e => go(e, [{ opacity: 1 }, { opacity: 0 }], { duration: 300, delay: 150, fill: "forwards" }));
      });
    });
    /* the end state of a step, with or without transitions */
    const apply = (step, instant) => {
      anims.forEach(a => a.cancel()); anims = []; fly.textContent = ""; typed.textContent = "";
      if (instant) sec.classList.add("dk-pb-now");
      extra.forEach(e => { e.hidden = step < 4; });
      pieces.forEach((P, i) => mark(P, step >= 5 || i < step - 1 ? "got" : i === step - 1 ? "hl" : ""));
      nodes.forEach(n => n.classList.toggle("in", step >= 6));
      edges();
      scroll(step >= 1 && step <= 3 ? offFor(pieces[step - 1]) : 0, 0);
      if (instant) { void sec.offsetWidth; sec.classList.remove("dk-pb-now"); }
    };
    return (step, anim) => {
      const my = ++run;
      if (!anim || step < 1) { apply(step, true); return; }
      apply(step - 1, false);
      if (step === 5 || step >= 7) { apply(step, false); return; }
      if (step === 6) {
        /* the terminal scrolls back up through the chat and down again while the pieces fly over into the map */
        const up = offFor(pieces[0]), ms = Math.min(1600, dur(up));
        scroll(up, ms); later(my, ms + 200, () => scroll(0, ms));
        flyAll(my);
        later(my, Math.max(1260 + 3 * 260 + 900, 2 * ms + 400), () => apply(step, false));
        return;
      }
      if (step > 1) mark(pieces[step - 2], "got");
      const P = pieces[step - 1];
      if (step <= 3) {
        const t = offFor(P), ms = dur(t - off), t0 = step === 1 ? 750 : 200;
        later(my, t0, () => scroll(t, ms));
        later(my, t0 + ms + 150, () => mark(P, "hl"));
        return;
      }
      /* step 4: try scrolling further up, give up, go back down and ask again */
      const up = Math.min(maxOff(), off + 900), down = dur(up), t1 = 200 + 1000 + 350 + down + 300;
      later(my, 200, () => scroll(up, 1000));
      later(my, 1550, () => scroll(0, down));
      for (let i = 1; i <= PB_RQ.length; i++) later(my, t1 + i * 45, () => { typed.textContent = PB_RQ.slice(0, i); });
      const t2 = t1 + PB_RQ.length * 45 + 400;
      extra.forEach((e, i) => later(my, t2 + [0, 500, 750, 1300][i], () => {
        if (i === 0) typed.textContent = "";
        e.hidden = false; scroll(0, 0); go(e, [{ opacity: 0 }, { opacity: 1 }], { duration: 250 });
      }));
      later(my, t2 + 1700, () => mark(P, "hl"));
    };
  };

  /* ---- 3: what Clerse is (3 steps on one canvas: UI card, then the daemon with its graph and permission bridge, then the official CLI; then the two promises) ---- */
  const W3_GRAPH = `<svg class="dk-w3-graph" viewBox="0 0 580 140" aria-hidden="true">
      <path class="t" d="M30 74H550"/><path class="b" d="M130 74C170 74 180 20 230 20H350"/><path class="b" d="M330 74C370 74 380 122 430 122"/>
      ${[30, 130, 230, 330, 450, 550].map(x => `<circle class="t" cx="${x}" cy="74" r="12"/>`).join("")}
      <circle class="b" cx="230" cy="20" r="12"/><circle class="b on" cx="350" cy="20" r="13"/><circle class="b" cx="430" cy="122" r="12"/></svg>`;
  const W3_BRIDGE = `<svg class="dk-w3-flow" viewBox="0 0 580 124" aria-hidden="true">
      <defs><marker id="dk-w3-ah" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto"><path d="M0 1L9 5L0 9z" fill="context-stroke"/></marker></defs>
      <rect class="chip" x="2" y="8" width="196" height="50" rx="10"/><text class="mono" x="100" y="40">Bash(cargo test)</text>
      <path class="ar" d="M200 33H236" marker-end="url(#dk-w3-ah)"/>
      <rect class="br" x="240" y="4" width="112" height="58" rx="12"/><text class="brt" x="296" y="40">bridge</text>
      <path class="ar" d="M354 33H384" marker-end="url(#dk-w3-ah)"/>
      <rect class="ok" x="388" y="8" width="92" height="50" rx="10"/><text class="okt" x="434" y="40">Allow</text>
      <rect class="no" x="486" y="8" width="92" height="50" rx="10"/><text class="not" x="532" y="40">Deny</text>
      <path class="back" d="M483 62V86Q483 102 467 102H116Q100 102 100 86V64" marker-end="url(#dk-w3-ah)"/>
      <text class="cap" x="292" y="96">answer goes back</text></svg>`;
  const whatHtml = () => `<div class="dk-h">A local UI layer on Claude Code, not a harness</div>
    <div class="dk-w3">
      <svg class="dk-w3-wires" viewBox="0 0 1700 620" aria-hidden="true">
        <path class="dk-w3-s1" pathLength="1" d="M382 250H558"/><path class="dk-w3-s2" pathLength="1" d="M1182 250H1298"/></svg>
      <div class="dk-w3-pill dk-w3-s1" style="left:470px;top:206px">local socket</div>
      <div class="dk-w3-pill dk-w3-s2" style="left:1240px;top:206px">drives</div>
      <div class="dk-w3-card dk-w3-ui" style="left:20px;top:116px">
        <div class="dk-w3-tab">client</div>
        <div class="dk-w3-cb"><div class="dk-w3-t">Clerse UI</div><div class="dk-w3-sub">GPUI client</div>
          <div class="dk-w3-mini"><i style="left:16px;top:18px"></i><i class="g" style="left:150px;top:62px"></i><i style="left:30px;top:96px"></i>
            <svg viewBox="0 0 300 150" aria-hidden="true"><path d="M70 46V96M120 32C150 32 150 76 150 76"/></svg></div></div></div>
      <div class="dk-w3-card dk-w3-dm dk-w3-s1" style="left:560px;top:18px">
        <div class="dk-w3-tab">daemon</div>
        <div class="dk-w3-cb"><div class="dk-w3-t">Clerse daemon <span class="dk-w3-sub">Rust</span></div>
          <div class="dk-w3-sec"><div class="dk-w3-lab">Conversation graph (DAG) in SQLite</div>${W3_GRAPH}
            <div class="dk-w3-tags"><span>branch</span><span>fork</span><span>resume</span></div></div>
          <div class="dk-w3-sec"><div class="dk-w3-lab">Permission bridge <span class="dk-w3-tag">nothing auto-allowed</span></div>${W3_BRIDGE}</div></div></div>
      <div class="dk-w3-cli dk-w3-s2" style="left:1300px;top:116px">
        <div class="dk-w3-ghost" style="--o:2"></div><div class="dk-w3-ghost" style="--o:1"></div>
        <div class="dk-w3-card dk-w3-cl"><div class="dk-w3-tab">works now</div>
          <div class="dk-w3-cb"><div class="dk-w3-t dk-mono">claude</div><div class="dk-w3-sub">official CLI, unmodified</div></div></div>
        <div class="dk-w3-next"><div class="dk-w3-lab">not just one provider <span class="dk-w3-tag n">next</span></div>
          <div class="dk-w3-logos">${["codex", "agy", "opencode", "pi", "deepseek"].map(k => `<svg viewBox="0 0 24 24" aria-hidden="true">${CLI_LOGOS[k]}</svg>`).join("")}</div></div></div>
    </div>
    <div class="dk-w3-band dk-w3-s3">
      <div><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="8" cy="15" r="4.5"/><path d="M11.2 11.8L20 3M16.5 6.5l2.5 2.5M14 9l2 2"/></svg><b>Bring your own subscription</b></div>
      <div><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 6h16M4 12h16M4 18h16"/><circle cx="9" cy="6" r="2.2"/><circle cx="16" cy="12" r="2.2"/><circle cx="7" cy="18" r="2.2"/></svg><b>No limit to the customization</b></div>
    </div>`;

  /* ---- 4: why now (demand + agy policy change, then the CLI logo row) ---- */
  const CLI_LOGOS = {
    claude: "<path fill='currentColor' d='m4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z'/>",
    codex: "<path fill='currentColor' fill-rule='evenodd' clip-rule='evenodd' d='M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z'/>",
    agy: "<path fill='currentColor' d='M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z'/>",
    opencode: "<path fill='currentColor' d='M22 24H2V0h20zM17 4.8H7v14.4h10z'/>",
    pi: "<svg viewBox='0 0 560 560'><path fill='currentColor' d='M560 560H420V280H560V560Z'/><path fill='currentColor' d='M420 0V280H280V140H0V0H420Z'/><path fill='currentColor' d='M140 560H0V140H140V280H280V420H140V560Z'/></svg>",
    deepseek: "<path fill='currentColor' d='M23.748 4.651c-.254-.124-.364.113-.512.233-.051.04-.094.09-.137.137-.372.397-.806.657-1.373.626-.829-.046-1.537.214-2.163.848-.133-.782-.575-1.248-1.247-1.548-.352-.155-.708-.311-.955-.65-.172-.24-.219-.509-.305-.774-.055-.16-.11-.323-.293-.35-.2-.031-.278.136-.356.276-.313.572-.434 1.202-.422 1.84.027 1.436.633 2.58 1.838 3.393.137.094.172.187.129.323-.082.28-.18.553-.266.833-.055.179-.137.218-.328.14a5.5 5.5 0 0 1-1.737-1.179c-.857-.828-1.631-1.743-2.597-2.46a12 12 0 0 0-.689-.47c-.985-.957.13-1.743.387-1.836.27-.098.094-.433-.778-.428-.872.003-1.67.295-2.687.685a3 3 0 0 1-.465.136 9.6 9.6 0 0 0-2.883-.101c-1.885.21-3.39 1.1-4.497 2.622C.082 8.776-.231 10.854.152 13.02c.403 2.284 1.568 4.175 3.36 5.653 1.857 1.533 3.997 2.284 6.438 2.14 1.482-.085 3.132-.284 4.994-1.86.47.234.962.328 1.78.398.629.058 1.235-.031 1.705-.129.735-.155.684-.836.418-.961-2.155-1.004-1.682-.595-2.112-.926 1.095-1.295 2.768-3.598 3.284-6.733.05-.346.115-.834.108-1.114-.004-.171.035-.238.23-.257a4.2 4.2 0 0 0 1.545-.475c1.397-.763 1.96-2.016 2.093-3.517.02-.23-.004-.467-.247-.588M11.58 18.168c-2.088-1.642-3.101-2.183-3.52-2.16-.39.024-.32.472-.234.763.09.288.207.487.371.74.114.167.192.416-.113.603-.673.416-1.842-.14-1.897-.168-1.361-.801-2.5-1.86-3.301-3.306-.775-1.393-1.225-2.888-1.299-4.482-.02-.385.094-.522.477-.592a4.7 4.7 0 0 1 1.53-.038c2.131.311 3.946 1.264 5.467 2.774.868.86 1.525 1.887 2.202 2.89.72 1.066 1.494 2.082 2.48 2.915.348.291.626.513.892.677-.802.09-2.14.109-3.055-.615zm1.001-6.44a.306.306 0 0 1 .415-.287.3.3 0 0 1 .113.074.3.3 0 0 1 .086.214c0 .17-.136.307-.308.307a.303.303 0 0 1-.306-.307m3.11 1.596c-.2.081-.4.151-.591.16a1.25 1.25 0 0 1-.798-.254c-.274-.23-.47-.358-.551-.758a1.7 1.7 0 0 1 .015-.588c.07-.327-.007-.537-.238-.727-.188-.156-.426-.199-.689-.199a.6.6 0 0 1-.254-.078.253.253 0 0 1-.114-.358 1 1 0 0 1 .192-.21c.356-.202.767-.136 1.146.016.352.144.618.408 1.001.782.392.451.462.576.685.915.176.264.336.536.446.848.066.194-.02.353-.25.45'/>"
  };
  /* real marks: agy = Antigravity (lobe-icons, as shipped in the T3 Code repo), opencode and deepseek = simple-icons, pi = earendil-works/pi app icon, T3 = T3 Code docs logo */
  const T3_MARK = "<svg viewBox='15.5309 37 94.3941 56.96' aria-hidden='true'><path fill='currentColor' d='M33.4509 93V47.56H15.5309V37H64.3309V47.56H46.4109V93H33.4509ZM86.7253 93.96C82.832 93.96 78.9653 93.4533 75.1253 92.44C71.2853 91.3733 68.032 89.88 65.3653 87.96L70.4053 78.04C72.5386 79.5867 75.0186 80.8133 77.8453 81.72C80.672 82.6267 83.5253 83.08 86.4053 83.08C89.6586 83.08 92.2186 82.44 94.0853 81.16C95.952 79.88 96.8853 78.12 96.8853 75.88C96.8853 73.7467 96.0586 72.0667 94.4053 70.84C92.752 69.6133 90.0853 69 86.4053 69H80.4853V60.44L96.0853 42.76L97.5253 47.4H68.1653V37H107.365V45.4L91.8453 63.08L85.2853 59.32H89.0453C95.9253 59.32 101.125 60.8667 104.645 63.96C108.165 67.0533 109.925 71.0267 109.925 75.88C109.925 79.0267 109.099 81.9867 107.445 84.76C105.792 87.48 103.259 89.6933 99.8453 91.4C96.432 93.1067 92.0586 93.96 86.7253 93.96Z'/></svg>";
  /* T3 Code stars: GitHub API, repos/pingdotgg/t3code, stargazers_count on 2026-12-04; repo created 2026-02-08 */
  const T3_STARS = 89219;
  const w4Logo = (k, label) => `<div class="dk-w4-lg"><svg viewBox="0 0 24 24" aria-hidden="true">${CLI_LOGOS[k]}</svg><span>${label}</span></div>`;
  /* 6 presses. Part 1 (1 to 4): T3 Code, its stars, the similar tools, what Clerse adds. Part 2 (5, 6): why the timing is right, then the payoff */
  const whyNowHtml = () => `<div class="dk-h">Why now</div>
    <div class="dk-w4-p1">
      <div class="dk-w4-t3"><div class="dk-w4-t3box">${T3_MARK}</div><div class="dk-w4-t3n">T3 Code</div></div>
      <div class="dk-w4-stat"><div class="dk-w4-num dk-mono">${T3_STARS.toLocaleString("en-US")}</div>
        <div class="dk-w4-numl">GitHub stars, Dec 2026</div><div class="dk-w4-nums">repo opened Feb 2026</div></div>
      <div class="dk-w4-names">
        <div class="dk-w4-grp"><div class="dk-w4-glab">Similar tools</div><div class="dk-w4-chips">${["Orca", "cmux", "Herdr", "Paneflow"].map(n => `<span>${n}</span>`).join("")}</div></div>
        <div class="dk-w4-grp"><div class="dk-w4-glab">Zed's ACP registry</div><div class="dk-w4-chips">${["Codex", "Copilot", "OpenCode", "Gemini CLI", "Claude Code"].map(n => `<span>${n}</span>`).join("")}</div></div>
      </div>
      <div class="dk-w4-adv"><b>Clerse:</b> one canvas, branchable chats, the official CLI underneath.</div>
    </div>
    <div class="dk-w4-p2">
      <div class="dk-w4-head">The best time to build this.</div>
      <div class="dk-w4-facts">
        <div><svg viewBox="0 0 24 24" aria-hidden="true">${CLI_LOGOS.agy}</svg><div><b>Google updated agy terms (Dec 1, 2026)</b><p>Third-party UIs, headless runs and subagents allowed on the unmodified harness.</p></div></div>
        <div><svg viewBox="0 0 24 24" aria-hidden="true">${CLI_LOGOS.claude}</svg><div><b>Claude</b><p>Driving your own claude CLI locally, with your own login, is allowed.</p></div></div>
      </div>
      <div class="dk-w4-pay">Harness development is left to the labs. Our own customizable control surface gets the most out of all harnesses.</div>
      <div class="dk-w4-row">
        <div class="dk-w4-rg now"><div class="dk-w4-glab">Works now</div><div class="dk-w4-lgs">${w4Logo("claude", "Claude Code")}</div></div>
        <div class="dk-w4-rg"><div class="dk-w4-glab">Next</div><div class="dk-w4-lgs">${w4Logo("codex", "Codex")}${w4Logo("agy", "Gemini (agy)")}${w4Logo("opencode", "opencode")}${w4Logo("pi", "pi")}${w4Logo("deepseek", "DeepSeek")}</div></div>
      </div>
      <div class="dk-w4-foot">Today Clerse drives Claude Code only.</div>
    </div>`;
  /* the star count counts up on the press that shows it; every other way in shows the final number */
  const whyNowInit = sec => {
    const el = sec.querySelector(".dk-w4-num"), fin = T3_STARS.toLocaleString("en-US");
    let run = 0;
    return (step, anim) => {
      const my = ++run;
      el.textContent = fin;
      if (step !== 2 || !anim) return;
      const t0 = performance.now() + 450, ms = 1500;
      const tick = now => { if (my !== run) return; const k = Math.min(1, Math.max(0, (now - t0) / ms)), e = 1 - Math.pow(1 - k, 3);
        el.textContent = Math.round(T3_STARS * e).toLocaleString("en-US"); if (k < 1) requestAnimationFrame(tick); };
      el.textContent = "0"; requestAnimationFrame(tick);
    };
  };

  /* ---- benchmark slides: one system. Step 0 = the question and the two ways, drawn. Step 1 = one chart or big number. Step 2 = the "so" line.
     Colours: sage = the Clerse way or read from cache, dim = the baseline, brick = paid again at full price. Every number comes from window.BENCH ---- */
  const bkWay = (tag, name, boxes, sage) => `<div class="bk-way${sage ? " sage" : ""}"><div class="bk-wl"><span>${tag}</span><b>${name}</b></div>
      <div class="bk-flow">${boxes.map(b => `<div class="bk-box${b[1] ? " " + b[1] : ""}">${b[0]}</div>`).join('<i class="bk-arr"></i>')}</div></div>`;
  const bkSlide = (name, ask, setup, result, soLine, footLine) => `<div class="dk-h">${name}</div><div class="bk-q">${ask}</div>
    <div class="bk-setup">${setup}</div><div class="bk-res">${result}</div>
    <div class="bk-so"><b>So</b><div>${soLine}</div></div><div class="bk-foot">${footLine}</div>`;
  /* a bar chart with direct labels: rows of [label, [[value, class, text], ...], right-hand note] */
  const bkBars = (rows, max, width) => `<div class="bk-bars">${rows.map(([lab, bars, note]) => `<div class="bk-row"><div class="bk-rl">${lab}</div><div class="bk-rb">${bars.map(([v, c, t]) =>
      `<div class="bk-bar"><i class="${c}" style="width:${ok(v) ? Math.max(4, v / max * width) : 0}px"></i><span class="dk-v ${c}">${t}</span></div>`).join("")}</div>${note ? `<div class="bk-rn">${note}</div>` : ""}</div>`).join("")}</div>`;
  const bkKey = (...k) => `<div class="bk-key">${k.map(([c, t]) => c ? `<span><i class="${c}"></i>${t}</span>` : `<span class="u">${t}</span>`).join("")}</div>`;

  /* ---- 6: benchmark A, seconds to the first word ---- */
  const A_COLS = [["haiku", "clean", "Haiku, clean setup"], ["haiku", "owner", "Haiku, my setup"], ["fable", "clean", "Fable, clean setup"], ["fable", "owner", "Fable, my setup"]];
  const benchAHtml = () => {
    const cell = ([m, s]) => (B.a && B.a[m] && B.a[m][s]) || {}, arm = (c, i) => ((cell(c).arms || [])[i] || {});
    const saved = A_COLS.map(c => cell(c).saved_s).filter(ok), max = Math.max(0.001, ...A_COLS.flatMap(c => [arm(c, 2).s, arm(c, 3).s]).filter(ok));
    const few = A_COLS.filter(c => ok(arm(c, 2).n) && arm(c, 2).n < 10).map(c => `${c[2]}: ${arm(c, 2).n} runs`).join("; ");
    return bkSlide("Benchmark A: how long until the first word?", "Does the answer start sooner if the Claude process stays running between messages?",
      bkWay("Way 1", "Cold", [["message"], ["start the CLI", "slow"], ["first word"]]) + bkWay("Way 2", "Kept alive", [["message"], ["CLI already running", "fast"], ["first word"]], true),
      `<div class="bk-big"><b class="sage">${saved.length ? `${Math.min(...saved).toFixed(1)} to ${Math.max(...saved).toFixed(1)} s` : pend}</b><span>sooner to the first word, kept alive</span></div>
       ${bkKey(["dim", "cold"], ["sage", "kept alive"])}
       ${bkBars(A_COLS.map(c => [c[2], [[arm(c, 2).s, "dim", secs(arm(c, 2).s)], [arm(c, 3).s, "sage", secs(arm(c, 3).s)]]]), max, 760)}`,
      `Keeping the process alive is free speed: <span class="sage">same tokens, less waiting</span>. The time saved is the CLI starting up.`,
      `Median seconds, next message, 10 runs per bar${few ? ` (${few})` : ""}. Cold includes starting the CLI.`);
  };

  /* ---- 7: how Claude Code's caching works, and why a UI layer should care ---- */
  const cacheHtml = () => {
    const P = B.prices || {}, f = P.fable || {}, cost = (k, p) => ok(p) ? usd(k * 1000 * p / 1e6) : pend, per = p => ok(p) ? "$" + (p < 1 ? p.toFixed(2) : p) : pend;
    const blocks = Array.from({ length: 12 }, (_, i) => `<div class="cm-b${i >= 2 ? " grow" : ""}${i >= 4 ? " old" : ""}" style="--i:${i - 2}"></div>`).join("");
    const times = ok(f.input) && ok(f.read) && f.read > 0 ? Math.round(f.input / f.read) + " times" : "far more than";
    return `<div class="dk-h">How Claude Code's caching works</div>
      <div class="ck">
        <div class="ck-lab"><span>the chat, sent again with every message</span><span>1 block = 10k tokens</span></div>
        <div class="cm-blocks">${blocks}</div>
        <div class="ck-timer"><span>cache kept 1 h after the last message</span><div class="cm-timer"><div></div></div></div>
        <div class="ck-tab"><div class="h"></div><div class="h sage">cached</div><div class="h brick">missed</div><div class="h">base</div>
          ${[["haiku", "Haiku"], ["sonnet", "Sonnet"], ["opus", "Opus"], ["fable", "Fable"]].map(([k, n]) => { const m = P[k] || {};
            return `<div class="m">${n}</div><div class="dk-v sage">${per(m.read)}</div><div class="dk-v brick">${per(m.write)}</div><div class="dk-v">${per(m.input)}</div>`; }).join("")}
          <small>$ per 1M input tokens · missed = written to the 1 h cache again</small></div>
      </div>
      <div class="ck-say">
        <div class="r0"><b>Every message sends the whole chat again.</b><p>Claude Code keeps it in a cache, so it is <span class="sage">read cheaply and starts fast</span>.</p><div class="dk-v sage">${cost(20, f.read)}</div><small>a short chat, read from cache</small></div>
        <div class="r1"><b>The chat grows. Still cheap.</b><p>120k tokens, all read from cache.</p><div class="dk-v sage">${cost(120, f.read)}</div><small>per message</small></div>
        <div class="r2"><b>Pause for an hour: the cache is gone.</b><p>The same 120k tokens are <span class="brick">paid again at full price</span>, ${times} the price of a cache read, and the answer starts slower.</p><div class="dk-v brick">${cost(120, f.input)}</div><small>per message</small></div>
        <div class="r3"><b>So how a UI starts, forks and trims chats decides what you pay and how long you wait.</b>
          <div class="ck-next"><span><i>start</i>B1</span><span><i>fork</i>B2</span><span><i>trim</i>B</span></div></div>
      </div>
      <div class="dk-foot">Meter priced for Fable 5.2, one message, input side only. Paid again = the normal input price.</div>`;
  };

  /* ---- 8: benchmark B1, a new chat two ways ---- */
  const benchB1Html = () => {
    const d = B.b1 || {}, fr = SETUPS.map(([k]) => (d[k] || {}).fraction).filter(ok).map(v => Math.round(v * 100)), k1 = v => ok(v) ? usd(v * 1000) : pend;
    const max = Math.max(1e-9, ...SETUPS.map(([k]) => (d[k] || {}).reexplained_usd).filter(ok));
    return bkSlide("Benchmark B1: a new chat, two ways", "Is it cheaper to copy a prepared chat than to explain the project again?",
      bkWay("Way 1", "Explain again", [["new chat"], ["paste the project notes", "slow"], ["question"]]) + bkWay("Way 2", "Fork a pinned chat", [["pinned chat read the notes once"], ["fork", "fast"], ["question"]], true),
      `<div class="bk-big"><b class="sage">${fr.length ? `${Math.min(...fr)} to ${Math.max(...fr)}%` : pend}</b><span>of the cost: a new chat forked from a pinned chat</span></div>
       ${bkKey(["dim", "explain again"], ["sage", "fork a pinned chat"], ["", "cost of 1,000 new chats"])}
       ${bkBars(SETUPS.map(([k, name]) => [`Haiku, ${name}`, [[(d[k] || {}).reexplained_usd, "dim", k1((d[k] || {}).reexplained_usd)], [(d[k] || {}).forked_usd, "sage", k1((d[k] || {}).forked_usd)]]]), max, 760)}`,
      `The fork reads the project notes from cache instead of paying for them again.`,
      `Haiku only, median of 10 runs. On Fable each fork wrote the notes again, so no saving is claimed for Fable.`);
  };

  /* ---- 9: benchmark B2, twenty forks ---- */
  const benchB2Html = () => {
    const d = B.b2 || {}, c = d.clean || {}, o = d.owner || {}, rd = c.read || [], wr = c.written || [], fc = d.fable_check;
    const max = Math.max(1, ...rd.map((r, i) => r + (wr[i] || 0)));
    const forks = Array.from({ length: 20 }, (_, i) => `<i style="--a:${(i - 9.5) * 4}deg"></i>`).join("");
    return bkSlide("Benchmark B2: twenty forks of one chat", "Branch a chat 20 times: do you pay for the shared history 20 times?",
      `<div class="bk-fan"><div class="bk-box root">one chat</div><div class="bk-fanw">${forks}</div><div class="bk-fanl">20 forks, one message each</div></div>`,
      `<div class="bk-big"><b class="sage">${kt(med(rd))}</b><span>read from cache per fork, and only <b class="brick">${kt(med(wr))}</b> paid again</span></div>
       ${bkKey(["sage", "read from cache"], ["brick", "paid again"])}
       <div class="bk-col">${rd.length ? rd.map((r, i) => `<div><i class="brick" style="height:${(wr[i] || 0) / max * 300}px"></i><i class="sage" style="height:${r / max * 300}px"></i></div>`).join("") : pend}</div>
       <div class="bk-unit">fork 1 to ${rd.length || 20}, tokens per fork</div>`,
      `Branching does not multiply the cost: while the cache is warm, the shared history is read, not paid again.`,
      `Haiku, clean setup, prototype scripts (not in the app). My setup: ${kt(med(o.read || []))} read, ${kt(med(o.written || []))} paid again per fork.${fc && ok(fc.written) ? ` One real Fable fork wrote ${kt(fc.written)} again.` : ""}`);
  };

  /* ---- 10: benchmark B, trim at a miss ---- */
  const benchB4Html = () => {
    const d = B.b4 || {}, ROWS = [["haiku", "s1", "Haiku 5.5, chat 1"], ["haiku", "s2", "Haiku 5.5, chat 2"], ["sonnet", "s1", "Sonnet 5.5, chat 1"], ["sonnet", "s2", "Sonnet 5.5, chat 2"]];
    const arm = (t, sc, k) => ((d[t] || {})[sc] || {})[k] || {}, max = Math.max(1, ...ROWS.flatMap(([t, sc]) => [arm(t, sc, "full").m, arm(t, sc, "trim").m]).filter(ok));
    const ratios = ROWS.map(([t, sc]) => arm(t, sc, "trim").ratio).filter(ok), sc_ = a => ok(a.score) ? Math.round(a.score) : "–";
    return bkSlide("Benchmark B: trim the chat before paying for it again", "After an hour away the chat is paid again. Trim it first: is the work as good?",
      bkWay("Way 1", "Full chat", [["140k to 170k tokens", "slow"], ["new task"]]) + bkWay("Way 2", "Trimmed chat", [["old tool output cut, every message kept", "fast"], ["new task"]], true),
      `<div class="bk-big"><b class="sage">${ratios.length ? `${Math.min(...ratios).toFixed(1)} to ${Math.max(...ratios).toFixed(1)}x` : pend}</b><span>fewer tokens to send again; the work score did not drop</span></div>
       ${bkKey(["dim", "full chat"], ["sage", "trimmed"], ["", "tokens sent at the miss"])}
       ${bkBars(ROWS.map(([t, sc, name]) => { const f = arm(t, sc, "full"), tr = arm(t, sc, "trim");
         return [name, [[f.m, "dim", kt(f.m)], [tr.m, "sage", kt(tr.m)]], `<small>work score</small>${sc_(f)} <em>to</em> <b class="sage">${sc_(tr)}</b>`]; }), max, 560)}`,
      `Trim before paying again: <span class="sage">about a third of the tokens</span>. No drop in the work score seen.`,
      `Sonnet scored 100 either way: the task was easy for it. Only Haiku chat 1 could show a loss, and the trim rule was tuned on that chat. About 20 runs each.`);
  };

  /* ---- 11: benchmark C, left as a placeholder for now (the full version is kept below, unused) ---- */
  const benchCHtml = () => `<div class="dk-h">Benchmark C: can another model do the looking?</div><div class="bk-q">Can another model look at the screen for Claude?</div>`;

  /* ---- unused: the full benchmark C slide, kept for later. Step 0: the two ways drawn, and the two tests. Step 1: the result ---- */
  const benchCHtmlFull = () => {
    const c = B.c || {}, t1 = c.t1 || {}, t2 = c.t2 || {}, md = c.minus_direct || {}, D = "opus_direct", ROWS = [[D, "Claude reads the screenshot"], ["bridge_neon_low", "Bridge, quick look"], ["bridge_neon_medium", "Bridge, careful look"]];
    const pc = v => ok(v) ? Math.round(v * 100) + "%" : pend, num = v => ok(v) ? Math.round(v).toLocaleString("en-US") : "pending", g = (o, k) => (o[k] || {});
    const vt = k => g(t1, k).view_tokens, rep = ["bridge_neon_low", "bridge_neon_medium"].map(vt).filter(ok);
    const bar = (v, cls) => `<div class="sc"><i class="${cls}" style="width:${ok(v) ? v * 150 : 0}px"></i><span class="dk-v">${pc(v)}</span></div>`;
    const row = ([k, name], i) => { const a = g(t1, k), r = g(t2, k), cls = i ? "sage" : "";
      return `<div class="nm">${name}</div>${bar(a.score, cls)}${bar(r.score, cls)}<div class="dk-v">${ok(r.usd) ? "$" + r.usd.toFixed(2) : pend}</div><div class="dk-v${i ? " brick" : ""}">${ok(r.s) ? Math.round(r.s) + " s" : pend}</div>`; };
    const ctl = k => `${pc(g(t1, k).score)} and ${pc(g(t2, k).score)}`, slow = ["bridge_neon_low", "bridge_neon_medium"].map(k => g(t2, k).s / g(t2, D).s).filter(ok);
    const rng = (t, k) => { const x = g(md[t] || {}, k); return ok(x.diff) ? `${x.diff >= 0 ? "+" : ""}${(x.diff * 100).toFixed(0)} (${(x.ci95[0] * 100).toFixed(0)} to ${x.ci95[1] > 0 ? "+" : ""}${(x.ci95[1] * 100).toFixed(0)})` : "pending"; };
    return `<div class="bt"><div class="dk-h">Benchmark C: can another model do the looking?</div>
      <div class="bt-q">Claude reads screenshots as images. If a second model looks instead and sends a short text report, is Claude's work still as good?</div>
      <div class="bc"><svg viewBox="0 0 820 290" font-family="Geist, system-ui, sans-serif" font-size="15" fill="currentColor">
        <defs><marker id="dk-ah" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path d="M0 0L10 5L0 10z" fill="context-stroke"/></marker></defs>
        <text x="10" y="22" font-weight="600" font-size="17">Direct: Claude looks</text>
        <rect x="10" y="40" width="150" height="56" rx="8" fill="none" stroke="currentColor"/><text x="85" y="73" text-anchor="middle">App screen</text>
        <rect x="620" y="40" width="190" height="56" rx="8" fill="none" stroke="currentColor"/><text x="715" y="64" text-anchor="middle">Claude</text><text x="715" y="83" text-anchor="middle" font-size="13" opacity=".7">looks and thinks</text>
        <line x1="160" y1="68" x2="616" y2="68" stroke="#B4473A" stroke-width="2" marker-end="url(#dk-ah)"/><text x="388" y="57" text-anchor="middle" fill="#B4473A">screenshot, about ${num(Math.round(c.picture_tokens / 100) * 100)} tokens</text>
        <line x1="10" y1="128" x2="810" y2="128" stroke="currentColor" opacity=".25"/>
        <text x="10" y="158" font-weight="600" font-size="17">Bridge: a second model looks, Claude thinks</text>
        <rect x="10" y="180" width="150" height="56" rx="8" fill="none" stroke="currentColor"/><text x="85" y="213" text-anchor="middle">App screen</text>
        <rect x="290" y="180" width="200" height="56" rx="8" fill="none" stroke="#8DB592" stroke-width="2"/><text x="390" y="204" text-anchor="middle">Gemini Neon</text><text x="390" y="223" text-anchor="middle" font-size="13" opacity=".7">sees the screenshot</text>
        <rect x="620" y="180" width="190" height="56" rx="8" fill="none" stroke="currentColor"/><text x="715" y="204" text-anchor="middle">Claude</text><text x="715" y="223" text-anchor="middle" font-size="13" opacity=".7">never sees the image</text>
        <line x1="160" y1="198" x2="286" y2="198" stroke="currentColor" marker-end="url(#dk-ah)"/><text x="223" y="189" text-anchor="middle" font-size="13">screenshot</text>
        <line x1="490" y1="198" x2="616" y2="198" stroke="#8DB592" stroke-width="2" marker-end="url(#dk-ah)"/><text x="553" y="189" text-anchor="middle" font-size="13" fill="#8DB592">text report</text>
        <line x1="620" y1="222" x2="494" y2="222" stroke="currentColor" stroke-dasharray="5 4" marker-end="url(#dk-ah)"/><text x="555" y="252" text-anchor="middle" font-size="13">what to look for</text>
        <text x="390" y="272" text-anchor="middle" font-size="13" opacity=".7">paid from another plan</text><text x="715" y="272" text-anchor="middle" font-size="13" opacity=".7">${rep.length ? `report: ${num(Math.min(...rep))} to ${num(Math.max(...rep))} tokens` : ""}</text>
      </svg><div class="bc-t"><h4>Two tests, Claude = Sonnet 5.5</h4>${li("<b>Spot the defects:</b> 31 questions about a screen with planted visual bugs. 4 screens, 3 times each.", "<b>Fix the look:</b> edit the code until the app matches 3 reference pictures. At most 6 looks, 8 runs.", "<b>Measured:</b> score, what Claude pays, seconds.", "<b>Controls:</b> no view at all, and a text-only snapshot, must fail.")}</div></div></div>
      <div class="br"><div class="dk-h">The bridge sees about as well as Claude, but it saves no money and takes ${slow.length ? `${Math.round(Math.min(...slow))} to ${Math.round(Math.max(...slow))} times` : "much"} longer</div>
      <div class="c4"><div class="hd"></div><div class="hd">Spot the defects<span>share of answers right</span></div><div class="hd">Fix the look<span>share of differences fixed</span></div><div class="hd r">Claude cost<span>per fix run</span></div><div class="hd r">Time<span>per fix run</span></div>
        ${ROWS.map(row).join("")}</div>
      ${so(`<span class="brick">Do not build a bridge to save Claude tokens</span>: the report is about as big as the picture. It is worth it where a model cannot take images, or as a <span class="sage">second pair of eyes</span>: each side caught defects the other missed.`)}
      ${foot(`Bridge minus direct, in points (95% range): spot the defects ${rng("t1", "bridge_neon_low")} quick, ${rng("t1", "bridge_neon_medium")} careful; fix the look ${rng("t2", "bridge_neon_low")} quick, ${rng("t2", "bridge_neon_medium")} careful. "No worse" was set before the run as within 10 points; all four pass, the quick fix-the-look only just. The careful bridge's lead is inside the noise.`,
        `Controls (spot, fix): no view ${ctl("blind")}; text snapshot ${ctl("aria")}; guessing ${pc(c.guesser)}. Quick, careful = Gemini Neon at low, medium effort. Picture about ${num(Math.round(c.picture_tokens / 100) * 100)} tokens, report ${rep.length ? `${num(Math.min(...rep))} to ${num(Math.max(...rep))}` : "pending"}. The bridge was weaker on defects of 1 to 3 pixels.`,
        "Limits: one made-up app, defects planted by the test's author; the look prompt was tuned on the same screens; 8 runs. Cost is list price on a subscription. The second model's own tokens and 30 to 80 seconds per look are extra, on another plan.")}</div>`;
  };

  /* ---- 11: future work. Step 0 = the contents; odd steps open one section full-slide, even steps come back to the contents with the next title lit.
     Sources: Harness2 paper (docs/Harness2.pdf, arXiv:2610.14224: abstract numbers, "each component is mounted as a file", lessons file);
     docs/plans/POST-V0.md "Quota scheduler" and "Multiplayer" (nothing built) ---- */
  const FW = [
    { t: "Recursive harness", lines: [
        "A harness is everything around the model: prompts, skills, tool rules, helper scripts. Each one is a file.",
        "Google's Harness² lets the agent edit those files, test each edit, and keep only the ones that help.",
        "It saves what it learned, so the next task starts smarter.",
        "Up to +11.5 points on WorkBuddy-Bench, +4.5 on JobBench, +11.8 on LAB.",
        "Clerse already runs branches side by side. It could host this loop for any harness."],
      foot: "arXiv:2610.14224 · Google Cloud AI Research · Oct 2026" },
    { t: "Quota scheduling", lines: [
        "Several models, big and small.",
        "The question: can a smaller model reliably take this new task?",
        "Test it inside the recursive harness.",
        "Run that on a schedule, just before your usage limit resets: spare quota gets used, and Clerse gets better.",
        "Saved workflows that run again and again."] },
    { t: "Multiplayer", lines: [
        "Everyone keeps their own Clerse and their own login. No server.",
        "Connect over Tailscale.",
        "Shared context: the same chats and branches for the whole team.",
        "Everyone always on the same page."] },
    { t: "Hackathon teams", lines: [
        "I've competed in hackathons.",
        "Many beginners copy and paste code from ChatGPT.",
        "Clerse aims to level the playing field.",
        "And it's a good way to get Clerse out there."] }];
  const futureHtml = () => `<div class="fw-toc"><div class="dk-h">Future work</div><div class="fu">
      ${FW.map((f, i) => `<div data-i="${i}"><div class="k">${i + 1}</div><div class="t">${f.t}</div></div>`).join("")}</div></div>
    ${FW.map((f, i) => `<div class="fw-sec" data-i="${i}"><div class="fw-k">${i + 1} / ${FW.length} · not built yet</div><div class="dk-h">${f.t}</div>
      <ul class="fw-l">${f.lines.map(l => `<li>${l}</li>`).join("")}</ul>${f.foot ? `<div class="fw-foot">${f.foot}</div>` : ""}</div>`).join("")}
    <img class="fw-paper" src="harness2-page1.png" alt="First page of the Harness² paper" draggable="false">`;
  /* the paper slaps down on the press that opens section 1, holds, fades; then the lines come in. Any other way in shows the lines at once */
  const futureInit = sec => (step, anim) => {
    sec.classList.remove("fw-play"); sec.dataset.lit = step % 2 ? "" : String(step / 2);
    if (step === 1 && anim) { void sec.offsetWidth; sec.classList.add("fw-play"); }
  };

  const SLIDES = [
    { html: titleHtml, steps: 1, init: titleInit },
    { html: problemHtml, steps: 7, init: problemInit },
    { html: whatHtml, steps: 3 },
    { html: whyNowHtml, steps: 6, init: whyNowInit },
    { demo: true },
    { html: benchAHtml, steps: 2 }, { html: cacheHtml, steps: 3 }, { html: benchB1Html, steps: 2 }, { html: benchB2Html, steps: 2 }, { html: benchB4Html, steps: 2 },   /* Bench C (benchCHtml) is off the deck; its code stays below, unused */
    { html: futureHtml, steps: 2 * FW.length - 1, init: futureInit },
    { html: () => `<div class="dk-center"><div class="dk-big">Questions</div><div class="dk-sub">Clerse: a local UI layer on Claude Code</div></div>` }];
  const N = SLIDES.length, stepsOf = n => SLIDES[n - 1].steps || 0;
  /* the slide list on the left: one name per slide, and where each section starts */
  const NAMES = ["Title", "The problem", "What Clerse is", "Why now", "Live demo", "A: first word, sooner", "How Claude Code's caching works", "B1: new chat, two ways", "B2: twenty forks", "B: trim at a miss", "Future work", "Questions"];
  const GROUPS = { 1: "Intro", 5: "Demo", 6: "Benchmarks", 11: "Close" };
  /* talk-time budget per slide in seconds (about 11 min in a 9 to 12 min slot); shown small, bottom right, with the running clock to be at */
  const TIMES = [15, 60, 45, 60, 150, 40, 45, 40, 40, 45, 120, 0];
  const mmss = t => `${Math.floor(t / 60)}:${String(t % 60).padStart(2, "0")}`;
  const timeTag = n => { const t = TIMES[n - 1] || 0, end = TIMES.slice(0, n).reduce((a, b) => a + b, 0); return t ? `aim ${mmss(t)} · done by ${mmss(end)}` : `questions · ${mmss(end)} so far`; };
  const SIDE_W = 248;

  /* ---- the deck ---- */
  let deck, stage, num, side, sideOn = /[?&]side=1\b/.test(location.search) || (!/[?&]side=0\b/.test(location.search) && innerWidth >= 900), secs_ = [], on = false, cur = 1, sub = 0, pending = false, seq = 0, q = Promise.resolve();
  /* after every load handler has run: the preview picks its tab in one of them (demo.js waits the same way) */
  const loaded = new Promise(r => { const f = () => setTimeout(r, 0); if (document.readyState === "complete") f(); else window.addEventListener("load", f); });
  const D = () => window.DEMO, dsteps = () => D().steps.length;
  /* one DEMO call at a time: go() must never start while an earlier go() is still switching demo mode on */
  const demo = f => (q = q.then(() => loaded).then(f).catch(e => console.error(e)));
  const demoGo = n => demo(() => D().on && !D().busy && D().current === n ? null : D().go(n));
  const fit = () => { if (!stage) return; const w = sideOn ? SIDE_W : 0; deck.style.setProperty("--side", w + "px"); deck.classList.toggle("dk-sideon", sideOn);
    stage.style.transform = `translate(-50%, -50%) scale(${Math.min((innerWidth - w) / 1920, innerHeight / 1080)})`;
    const t = deck.querySelector(".dk-tab"); if (t) { t.textContent = sideOn ? "‹" : "›"; t.title = sideOn ? "Hide the slide list (s)" : "Show the slide list (s)"; } };
  /* mark the current slide (and demo step) in the list and keep it in view */
  const sync = () => { if (!side) return; const dc = SLIDES[cur - 1].demo && window.DEMO ? D().current : 0;
    side.querySelectorAll(".dk-it").forEach(el => { const me = +el.dataset.n === cur; if (me && !el.classList.contains("cur")) el.scrollIntoView({ block: "nearest" }); el.classList.toggle("cur", me); });
    side.querySelectorAll(".dk-st").forEach(el => el.classList.toggle("cur", +el.dataset.k === dc)); };
  const toggleSide = () => { sideOn = !sideOn; fit(); };
  const label = () => { num.textContent = timeTag(cur) + "   ·   " + (SLIDES[cur - 1].demo && window.DEMO ? `${cur} · ${D().current > dsteps() ? "end" : D().current + "/" + dsteps()}` : String(cur)); sync(); };
  const setStep = (s, anim) => { sub = s; const S = SLIDES[cur - 1], el = secs_[cur - 1]; el.dataset.step = s; if (S.set) S.set(s, anim); };
  const show = (n, s) => {   /* s: a step number, or "last" when arriving from the slide after */
    cur = Math.min(N, Math.max(1, n)); const S = SLIDES[cur - 1], my = ++seq;
    secs_.forEach((el, i) => el.classList.toggle("on", i === cur - 1 && !S.demo)); deck.classList.remove("dk-live"); pending = !!S.demo;
    if (S.demo) demoGo(s === "last" ? dsteps() + 1 : s > 0 ? s : 1).then(() => { if (my !== seq || !on) return; pending = false; deck.classList.add("dk-live"); label(); });
    else setStep(s === "last" ? stepsOf(cur) : s || 0, false);
    label(); if (location.hash !== "#slide-" + cur) location.hash = "slide-" + cur;
  };
  const advance = () => {
    if (!on || pending) return; const S = SLIDES[cur - 1];
    if (S.demo) { if (D().busy) return; if (D().current > dsteps()) show(cur + 1, 0); else D().next(); return; }
    if (sub < stepsOf(cur)) setStep(sub + 1, true); else if (cur < N) show(cur + 1, 0);
  };
  const back = () => {
    if (!on || pending) return; const S = SLIDES[cur - 1];
    if (S.demo) { if (!D().busy && D().current <= 1) show(cur - 1, "last"); else D().prev(); return; }
    if (sub > 0) setStep(sub - 1, false); else if (cur > 1) show(cur - 1, "last");
  };
  const fromHash = () => { const m = /^#slide-(\d+)$/.exec(location.hash); return m ? Math.min(N, Math.max(1, +m[1])) : 0; };
  const build = () => {
    deck = document.createElement("div"); deck.id = "deck"; deck.hidden = true;
    deck.innerHTML = `<div class="dk-stage">${SLIDES.map((S, i) => `<div class="dk-s" data-n="${i + 1}" data-step="0">${S.html ? S.html() : ""}</div>`).join("")}</div><div class="dk-num"></div>`;
    document.body.appendChild(deck); stage = deck.firstChild; num = deck.lastChild; secs_ = [...stage.children];
    SLIDES.forEach((S, i) => { if (S.init) S.set = S.init(secs_[i]); });
    /* the slide list: a small live copy of each slide (its last step), click to jump. Clicks here never advance the deck */
    side = document.createElement("div"); side.className = "dk-side";
    side.innerHTML = SLIDES.map((S, i) => `${GROUPS[i + 1] ? `<div class="dk-grp">${GROUPS[i + 1]}</div>` : ""}<div class="dk-it" data-n="${i + 1}"><span class="dk-itn">${i + 1}</span><div class="dk-th">${S.demo ? '<div class="dk-thd">Live demo</div>' : ""}</div><div class="dk-itt">${NAMES[i] || ""}</div>${S.demo ? '<div class="dk-sts"></div>' : ""}</div>`).join("");
    SLIDES.forEach((S, i) => { if (S.demo) return; const c = secs_[i].cloneNode(true); c.classList.add("on"); c.dataset.step = S.init ? 0 : S.steps || 0; c.querySelectorAll("[id]").forEach(e => e.removeAttribute("id")); side.querySelectorAll(".dk-th")[i].appendChild(c); });
    const tab = document.createElement("button"); tab.className = "dk-tab"; tab.type = "button";   /* the collapse handle on the list's edge; fit() sets its arrow */
    deck.append(side, tab);
    tab.addEventListener("click", e => { e.stopPropagation(); toggleSide(); });
    side.addEventListener("click", e => { e.stopPropagation(); const st = e.target.closest(".dk-st"), it = e.target.closest(".dk-it"); if (it) { show(+it.dataset.n, st ? +st.dataset.k : 0); if (innerWidth < 900 && sideOn) toggleSide(); } });   /* on a phone the list closes after a jump */
    loaded.then(() => { const box = side.querySelector(".dk-sts"); if (box && window.DEMO) { box.innerHTML = D().steps.map((t, k) => `<button class="dk-st" data-k="${k + 1}" title="${String(t.title || "").replace(/"/g, "&quot;")}">${k + 1}</button>`).join(""); sync(); } });
    deck.addEventListener("click", advance); window.addEventListener("resize", fit); fit();
    window.addEventListener("demo:step", () => on && label());
    window.addEventListener("hashchange", () => { const n = fromHash(); if (on && n && n !== cur) show(n, 0); });
  };
  const turnOn = () => { if (!deck) build(); on = true; deck.hidden = false; document.documentElement.classList.add("dk-on"); const n = fromHash() || cur; show(n, n === cur ? sub : 0); if (!SLIDES[cur - 1].demo) demoGo(1); };
  const turnOff = () => { on = false; seq++; pending = false; deck.hidden = true; document.documentElement.classList.remove("dk-on"); demo(() => D().off()); };
  const toggle = () => on ? turnOff() : turnOn();
  const inField = t => t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));

  /* window capture, registered before demo.js and the app: while the deck is on, no key reaches either of them */
  window.addEventListener("keydown", e => {
    if (!e.isTrusted || e.ctrlKey || e.metaKey || e.altKey || /^F\d+$/.test(e.key)) return;
    const k = e.key, isD = k === "d" || k === "D";
    if (!on) return;
    e.preventDefault(); e.stopImmediatePropagation(); if (e.repeat) return;
    if (isD) return; else if (k === "s" || k === "S") toggleSide();
    else if (k === "ArrowUp") { if (cur > 1) show(cur - 1, 0); } else if (k === "ArrowDown") { if (cur < N) show(cur + 1, 0); }
    else if (k === "Home") show(1, 0); else if (k === "End") show(N, 0);
    else if (k === "ArrowRight" || k === " " || k === "PageDown") advance(); else if (k === "ArrowLeft" || k === "PageUp") back();
  }, true);

  window.DECK = { go: n => on && show(n, 0), advance, back, toggle, show: turnOn, hide: turnOff, get current() { return cur; }, get step() { return sub; }, get on() { return on; }, get pending() { return pending; } };
  const start = () => { if (fromHash()) turnOn(); };   /* the bottom switcher (switcher.js) opens the deck; a #slide-N link opens it directly */
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start); else start();
})();
