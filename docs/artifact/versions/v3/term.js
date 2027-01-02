/* Terminals (v3): a pretend shell and its screen. window.TERM holds every shell; index.html gives a shell its card and may move that anywhere: the same element moves, so nothing restarts.
   Shells outlive the page like tmux sessions: they are kept in localStorage, and what ran goes on from the clock (a job is { k: the command, t0: when it began, n: lines printed so far }).
   A line is a list of [text, colour]; canned output writes a colour as <g>ok</g>: g green, r red, y amber, b blue, m clay, d dim, w bright. */
window.TERM = (() => {
  const KEY = "v3-clerse-term", KEEP = 600, MAX = 3000, ROW = 20, HEAD = 80, TAIL = 120;   /* HEAD, TAIL: a longer text goes to a chat as its first and last lines */
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const esc = t => t.replace(/[&<>]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
  const seg = s => { const out = []; for (const m of s.matchAll(/<([grybmdw])>(.*?)<\/\1>|[^<]+|</g)) out.push(m[1] ? [m[2], m[1]] : [m[0], ""]); return out; };
  const text = l => l.map(s => s[0]).join(""), plural = n => `${n} line${n === 1 ? "" : "s"}`;
  const clock = ms => new Date(ms).toLocaleTimeString("en-GB");

  /* ---- what the commands print ---- */
  const DIRS = { "~/clerse": ["Cargo.lock", "Cargo.toml", "README.md", "crates/", "docs/", "package.json", "site/"], "~/clerse/crates": ["clerse-daemon/", "clerse-protocol/", "clerse-ui/"], "~/clerse/docs": ["DEVELOPING.md", "spec/", "tool-timeouts.md"], "~/clerse/site": ["index.html", "src/", "vite.config.ts"],
    "~/clerse/crates/clerse-daemon": ["Cargo.toml", "src/", "tests/"], "~/clerse/crates/clerse-protocol": ["Cargo.toml", "src/"], "~/clerse/crates/clerse-ui": ["Cargo.toml", "src/", "tests/"] };
  const FILES = { "Cargo.toml": ["[workspace]", "resolver = \"2\"", "members = [\"crates/*\"]", "", "[workspace.package]", "edition = \"2024\"", "", "[workspace.dependencies]", "serde = { version = \"1\", features = [\"derive\"] }", "tokio = { version = \"1\", features = [\"full\"] }", "rusqlite = \"0.37\""],
    "README.md": ["# Clerse", "", "A canvas for coding agents.", "", "    cargo build", "    target/debug/clerse"], "package.json": ["{", "  \"name\": \"clerse-site\",", "  \"version\": \"0.3.0\",", "  \"scripts\": {", "    \"dev\": \"vite\"", "  }", "}"] };
  const GIT = ["On branch main", "Your branch is up to date with 'origin/main'.", "", "Changes not staged for commit:", "  (use \"git add <file>...\" to update what will be committed)", "\t<r>modified:   crates/clerse-daemon/src/permissions.rs</r>", "\t<r>modified:   crates/clerse-daemon/tests/timeouts.rs</r>", "", "Untracked files:", "  (use \"git add <file>...\" to include in what will be committed)", "\t<r>docs/tool-timeouts.md</r>", "", "no changes added to commit (use \"git add\" and/or \"git commit -a\")"].map(l => l.replace("\t", "        "));
  const SITE = ["site/src/Canvas.tsx", "site/src/Tour.tsx", "site/src/styles.css", "site/src/Canvas.tsx", "site/index.html"];
  const TESTS = (() => {   /* cargo test: every line with the second it comes at */
    const out = [], put = (t, s) => out.push([t, s]), W = "denies on_timeout keeps_order after_restart twice empty_input unknown_field round_trips clamps_low clamps_high survives_reload is_ignored in_a_branch without_parent with_a_long_name".split(" ");
    const suite = (t, dt, bin, mods, n, bad) => { put(t, ""); put(t, `     <g>Running</g> ${bin}`); put(t, ""); put(t, `running ${n} tests`); for (let i = 0; i < n; i++) { const m = mods[i % mods.length], name = bad && i === n - 9 ? bad : `${m}::${m.split("_")[0]}_${W[(i * 7 + m.length) % W.length]}_${1 + Math.floor(i / mods.length)}`; put(t + dt * i / n, `test ${name} ... ${name === bad ? "<r>FAILED</r>" : "<g>ok</g>"}`); } put(t + dt, ""); };
    ["serde v1.0.228", "tokio v1.48.0", "rusqlite v0.37.0", "clerse-protocol v0.3.0 (~/clerse/crates/clerse-protocol)", "clerse-daemon v0.3.0 (~/clerse/crates/clerse-daemon)"].forEach((c, i) => put(.2 + i * .3, `   <g>Compiling</g> ${c}`));
    put(1.9, "    <g>Finished</g> `test` profile [unoptimized + debuginfo] target(s) in 1.84s");
    suite(2, .7, "unittests src/lib.rs (target/debug/deps/clerse_protocol-7c1e)", ["message", "events", "ids"], 48); put(2.7, "test result: <g>ok</g>. 48 passed; 0 failed; 0 ignored; finished in 0.04s");
    suite(2.8, 1.8, "unittests src/main.rs (target/debug/deps/clerse_daemon-19fa)", ["store", "permissions", "settings", "pool", "socket"], 164, "permissions::an_expired_request_is_logged_once");
    ["failures:", "", "---- permissions::an_expired_request_is_logged_once stdout ----", "", "thread 'permissions::an_expired_request_is_logged_once' <r>panicked</r> at crates/clerse-daemon/src/permissions.rs:88:9:", "assertion `left == right` failed: one line in the log per request", "  left: <r>2</r>", " right: <g>1</g>", "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace", "", "", "failures:", "    permissions::an_expired_request_is_logged_once", "", "test result: <r>FAILED</r>. 163 passed; 1 failed; 0 ignored; finished in 1.71s", "", "<r>error</r>: test failed, to rerun pass `-p clerse-daemon --bin clerse-daemon`"].forEach(l => put(4.7, l));
    return out; })();
  /* line(n, t0): the n-th line as [second, text], null: no more. dur: it ends by itself; none: it runs on */
  const JOBS = {
    "cargo test": { dur: 4.8, code: 101, line: n => TESTS[n] },
    "npm run dev": { line: (n, t0) => { const first = [[.2, ""], [.2, "> clerse-site@0.3.0 dev"], [.2, "> vite"], [.2, ""], [.8, "  <g>VITE v7.1.2</g>  <d>ready in</d> <w>412</w> <d>ms</d>"], [.8, ""], [.8, "  <g>\u279c</g>  <w>Local:</w>   <b>http://localhost:5173/</b>"], [.8, "  <g>\u279c</g>  <d>press</d> <w>h + enter</w> <d>to show help</d>"], [.8, ""]]; if (n < first.length) return first[n];
      const k = n - first.length, s = 4 + k * 7 + k * 37 % 5; return [s, `<d>${clock(t0 + s * 1000)}</d> <b>[vite]</b> <g>${k % 4 === 3 ? "page reload" : "hmr update"}</g> <d>/${SITE[k % 5]}</d>`]; } } };
  const CMDS = ["cargo test", "clear", "exit", "git status", "ls", "npm run dev", "vim README.md"];

  const all = [], dirty = { on: false };
  let ids = 0;
  class Shell {
    constructor(o = {}) {
      Object.assign(this, { id: ++ids, ws: "", cwd: "~/clerse", name: "", hist: [], lines: [], base: 0, cmds: [], job: null, code: 0 }, o); ids = Math.max(ids, this.id);
      /* base: the number of the first kept line; cmds: { c: the command, a: its line's number, z: one past its output, null while it runs }; what is typed: input, pos */
      Object.assign(this, { input: "", pos: 0, hi: -1, draft: "", on: false, sel: null, vim: null, cols: 80, rows: 24, follow: true, fresh: 0, ended: false, used: Date.now() + this.id, cb: {} });
      this.build(); all.push(this); dirty.on = true;
    }
    /* ---- the shell ---- */
    get next() { return this.base + this.lines.length; }
    prompt() { return [[this.cwd, "b"], [" ", ""], ["main", "y"], [" $ ", this.code ? "r" : "d"]]; }
    rename(v) { this.name = v === this.title() ? "" : v; dirty.on = true; this.named(); }
    label() { return this.name || this.title(); }
    title() { return this.vim ? this.vim.name : this.job ? this.job.k : "zsh"; }
    busy() { return !!this.job || !!this.vim; }
    put(ls) { if (!ls.length) return; this.lines.push(...ls); const over = this.lines.length - MAX; if (over > 0) { this.lines.splice(0, over); this.base += over; this.cmds = this.cmds.filter(c => (c.z ?? Infinity) > this.base); this.redo = true; } if (!this.follow) this.fresh += ls.length; dirty.on = true; this.draw(); }
    say(...ls) { this.put(ls.map(seg)); }
    run(cmd) {
      const c = cmd.trim(), [w, ...rest] = c.split(/\s+/), arg = rest.join(" "); this.put([[...this.prompt(), [cmd, ""]]]); this.input = ""; this.pos = 0; this.hi = -1; this.code = 0; this.follow = true; this.fresh = 0; if (!c) return;
      if (this.hist.at(-1) !== c) this.hist.push(c); const rec = { c, a: this.next - 1, z: null }; this.cmds.push(rec); if (this.cmds.length > 60) this.cmds.shift();
      const at = p => { const parts = (p[0] === "/" || p[0] === "~" ? p : this.cwd + "/" + p).split("/"), out = []; parts.forEach(q => { if (q === "..") out.pop(); else if (q && q !== ".") out.push(q); }); return out.join("/") || "~"; };
      const fail = (t, code = 1) => { this.say(t); this.code = code; };
      if (JOBS[c]) { this.job = { k: c, t0: Date.now(), n: 0 }; this.named(); this.tick(); return; }
      if (w === "clear") this.clear();
      else if (w === "exit") { rec.z = this.next; this.cb.exit?.(); return; }
      else if (w === "ls") { const L = DIRS[at(arg || ".")]; if (L) this.columns(L); else if (Object.keys(DIRS).some(d => (DIRS[d] || []).includes(arg.replace(/\/$/, "") + "/"))) this.say(""); else fail(`ls: cannot access '${arg}': No such file or directory`, 2); }
      else if (w === "pwd") this.say(this.cwd.replace("~", "/home/you"));
      else if (w === "echo") this.put([[[arg.replace(/^(["'])(.*)\1$/, "$2"), ""]]]);
      else if (w === "cd") { const to = arg ? at(arg) : "~"; if (DIRS[to]) this.cwd = to; else fail(`cd: no such file or directory: ${arg}`); }
      else if (w === "cat" && FILES[arg]) this.put(FILES[arg].map(l => [[l, ""]]));
      else if (w === "cat") fail(`cat: ${arg || "-"}: No such file or directory`);
      else if (c === "git status") this.say(...GIT);
      else if (w === "git") fail(`git: '${rest[0] || ""}' is not a git command. See 'git --help'.`);
      else if (w === "cargo") fail(`<r>error</r>: no such command: \`${arg}\``, 101);
      else if (w === "vim" || w === "vi") { this.vimOpen(arg); return; }
      else fail(`zsh: command not found: ${w}`, 127);
      if (this.cmds.includes(rec)) rec.z = this.next; this.named(); this.draw();
    }
    columns(L) { const w = Math.max(...L.map(f => f.length)) + 2, n = Math.max(1, Math.floor(this.cols / w)), rows = Math.ceil(L.length / n); this.put(Array.from({ length: rows }, (_, r) => L.filter((_, i) => i % rows === r).map(f => [f.replace(/\/$/, "").padEnd(w), f.endsWith("/") ? "b" : ""]))); }
    clear() { this.base = this.next; this.lines = []; this.cmds = []; this.sel = null; this.redo = true; dirty.on = true; this.draw(); }
    tick() {
      const j = this.job; if (!j) return; const J = JOBS[j.k], t = Math.min((Date.now() - j.t0) / 1000, J.dur ?? Infinity), add = [];
      for (let x; (x = J.line(j.n, j.t0)) && x[0] <= t; j.n++) add.push(x[1]);
      if (add.length) this.put(add.slice(-MAX).map(seg)); if (t === J.dur) this.over(J.code);
    }
    over(code) { const r = this.cmds.at(-1); if (r && r.z === null) r.z = this.next; this.job = null; this.code = code; dirty.on = true; this.named(); this.draw(); }
    stop() { if (this.vim) { this.vimClose(); return; } this.put([[[this.job ? "^C" : "", ""]]].slice(this.job ? 0 : 1)); if (this.job) this.over(130); }
    end() { if (this.ended) return; if (this.vim) this.vim = null; if (this.job) this.stop(); this.ended = true; this.asked = null; const i = all.indexOf(this); if (i >= 0) all.splice(i, 1); dirty.on = true; }
    revive() { if (!this.ended) return; this.ended = false; all.push(this); dirty.on = true; this.redo = true; this.draw(); }   /* a closed tab that comes back: its text is still there, with a new shell below it */
    named() { this.cb.named?.(); }

    /* ---- vim, just enough of it ---- */
    vimOpen(name) { const f = FILES[name]; this.vim = { name: "vim" + (name ? " " + name : ""), file: name, buf: f ? [...f] : [""], r: 0, c: 0, top: 0, mode: "n", cmd: "", msg: name ? f ? `"${name}" ${f.length}L` : `"${name}" [New]` : "", dirty: false }; this.sel = null; this.named(); this.redo = true; this.draw(); }
    vimClose() { this.vim = null; const r = this.cmds.at(-1); if (r && r.z === null) r.z = this.next; this.redo = true; this.named(); this.draw(); }
    vimType(t) { const v = this.vim; v.msg = v.mode === ":" ? v.msg : "";
      for (const ch of t) { const l = v.buf[v.r];
        if (v.mode === ":") v.cmd += ch;
        else if (v.mode === "i") { v.buf[v.r] = l.slice(0, v.c) + ch + l.slice(v.c); v.c++; v.dirty = true; }
        else if (ch === ":") { v.mode = ":"; v.cmd = ""; v.msg = ""; } else if ("hjkl".includes(ch)) this.vimMove(ch);
        else if ("iaAIoO".includes(ch)) { if (ch === "a" && l) v.c++; if (ch === "A") v.c = l.length; if (ch === "I") v.c = 0; if (ch === "o" || ch === "O") { v.r += ch === "o" ? 1 : 0; v.buf.splice(v.r, 0, ""); v.c = 0; v.dirty = true; } v.mode = "i"; }
        else if (ch === "x" && l) { v.buf[v.r] = l.slice(0, v.c) + l.slice(v.c + 1); v.dirty = true; } else if (ch === "0") v.c = 0; else if (ch === "$") v.c = Math.max(0, l.length - 1); else if (ch === "G") v.r = v.buf.length - 1; else if (ch === "g") v.r = 0; }
      this.vimFix(); }
    vimMove(k) { const v = this.vim; if (k === "h") v.c--; if (k === "l") v.c++; if (k === "k") v.r--; if (k === "j") v.r++; }
    vimFix() { const v = this.vim; if (!v) return; v.r = Math.max(0, Math.min(v.buf.length - 1, v.r)); v.c = Math.max(0, Math.min(v.buf[v.r].length - (v.mode === "i" ? 0 : 1), v.c)); v.c = Math.max(0, v.c); const h = Math.max(1, this.rows - 1); if (v.r < v.top) v.top = v.r; if (v.r >= v.top + h) v.top = v.r - h + 1; this.draw(); }
    vimKey(k) { const v = this.vim, go = { ArrowLeft: "h", ArrowRight: "l", ArrowUp: "k", ArrowDown: "j" }[k];
      if (v.mode === ":") { if (k === "Escape" || k === "Backspace" && !v.cmd) v.mode = "n"; else if (k === "Backspace") v.cmd = v.cmd.slice(0, -1); else if (k === "Enter") { const c = v.cmd.trim(); v.mode = "n"; v.cmd = "";
          if (/^(w|wq|x)$/.test(c)) { if (v.file) { FILES[v.file] = [...v.buf]; v.dirty = false; v.msg = `"${v.file}" ${v.buf.length}L written`; } else { v.msg = "E32: No file name"; this.draw(); return; } }
          if (/^(q!|qa!|wq|x)$/.test(c) || /^qa?$/.test(c) && !v.dirty) { this.vimClose(); return; } if (/^qa?$/.test(c)) v.msg = "E37: No write since last change (add ! to override)"; else if (!/^w$|^$/.test(c)) v.msg = `E492: Not an editor command: ${c}`; } }
      else if (go) this.vimMove(go); else if (k === "Escape") { if (v.mode === "i") { v.mode = "n"; v.c--; } }
      else if (v.mode === "i" && k === "Enter") { const l = v.buf[v.r]; v.buf.splice(v.r, 1, l.slice(0, v.c), l.slice(v.c)); v.r++; v.c = 0; v.dirty = true; }
      else if (v.mode === "i" && k === "Tab") { this.vimType("  "); return; }
      else if (v.mode === "i" && k === "Backspace") { if (v.c) { v.buf[v.r] = v.buf[v.r].slice(0, v.c - 1) + v.buf[v.r].slice(v.c); v.c--; v.dirty = true; } else if (v.r) { const l = v.buf.splice(v.r, 1)[0]; v.r--; v.c = v.buf[v.r].length; v.buf[v.r] += l; v.dirty = true; } }
      this.vimFix(); }
    vimLines() { const v = this.vim, h = Math.max(1, this.rows - 1), out = []; for (let i = 0; i < h; i++) { const l = v.buf[v.top + i]; out.push(l === undefined ? [["~", "b"]] : [[l.slice(0, this.cols), ""]]); }
      const left = v.mode === ":" ? ":" + v.cmd : v.mode === "i" ? "-- INSERT --" : v.msg, right = `${v.r + 1},${v.c + 1}`; out.push([[left.slice(0, this.cols), v.mode === "i" ? "w" : /^E\d/.test(left) ? "r" : ""], v.mode === ":" || left.length + right.length + 4 > this.cols ? ["", ""] : [right.padStart(this.cols - left.length - 3), "d"]]); return out; }

    /* ---- keys: all of them, while the terminal has them ---- */
    type(t) { if (this.vim) { this.vimType(t); return; } this.input = this.input.slice(0, this.pos) + t + this.input.slice(this.pos); this.pos += t.length; this.toEnd(); }
    key(e) {
      const k = e.key, c = e.ctrlKey || e.metaKey, low = k.toLowerCase(); if (e.isComposing || /^F\d+$/.test(k) || /^(Shift|Control|Alt|Meta|Dead|Process|AltGraph|CapsLock)$/.test(k) || e.getModifierState?.("AltGraph")) return;
      if (c && low === "v") return;   /* the browser pastes into the hidden box */
      if (!c && !e.altKey && k.length === 1) { this.unselect(); return; }   /* a letter: it comes as input */
      e.preventDefault();
      if (c && low === "c" && (this.sel || e.shiftKey || e.metaKey)) { if (this.sel) this.copy(); return; }   /* with text selected ctrl c copies, as in the rest of Clerse; without, it stops the command */
      if (e.shiftKey && /^Page/.test(k)) { this.scr.scrollTop += (k === "PageUp" ? -1 : 1) * this.scr.clientHeight * .9; return; }
      this.unselect();
      if (this.vim) { if (!c) this.vimKey(k); else if (low === "c" || k === "[") this.vimKey("Escape"); return; }
      const i = this.input, p = this.pos, set = (t, n = t.length) => { this.input = t; this.pos = n; };
      if (c) { if (low === "c") { if (this.job) this.stop(); else { this.put([[...this.prompt(), [i + "^C", ""]]]); this.code = 130; set(""); this.hi = -1; } }
        else if (low === "d") { if (!i && !this.job) this.cb.exit?.(); } else if (low === "l") { if (this.job) return; const keep = this.input; this.clear(); set(keep, p); }
        else if (low === "a") this.pos = 0; else if (low === "e") this.pos = i.length; else if (low === "u") set(i.slice(p), 0); else if (low === "k") set(i.slice(0, p)); else if (low === "w") { const l = i.slice(0, p).replace(/\S+\s*$/, ""); set(l + i.slice(p), l.length); } else return; }
      else if (e.altKey) return;
      else if (k === "Enter") { if (this.job) { this.put([[[i, ""]]]); set(""); } else this.run(i); }
      else if (k === "Backspace") { if (p) set(i.slice(0, p - 1) + i.slice(p), p - 1); } else if (k === "Delete") set(i.slice(0, p) + i.slice(p + 1), p);
      else if (k === "ArrowLeft") this.pos = Math.max(0, p - 1); else if (k === "ArrowRight") this.pos = Math.min(i.length, p + 1); else if (k === "Home") this.pos = 0; else if (k === "End") this.pos = i.length;
      else if (k === "Tab") { const m = i && CMDS.find(x => x.startsWith(i)); if (m && !this.job) set(m); }
      else if ((k === "ArrowUp" || k === "ArrowDown") && !this.job) { const H = this.hist; if (!H.length || k === "ArrowDown" && this.hi < 0) return; if (this.hi < 0) { this.draft = i; this.hi = H.length; } this.hi += k === "ArrowUp" ? -1 : 1; if (this.hi >= H.length) { this.hi = -1; set(this.draft); } else { this.hi = Math.max(0, this.hi); set(H[this.hi]); } }
      this.toEnd();
    }
    toEnd() { this.follow = true; this.fresh = 0; this.draw(); }

    /* ---- the screen ---- */
    build() {
      const el = this.el = document.createElement("div"); el.className = "tty"; el._shell = this;
      el.innerHTML = '<div class="tty-scr"><div class="tty-pad"><div class="tty-rows"></div><div class="tty-live"></div><div class="tty-sel"></div><i class="tty-cur"></i></div></div><textarea class="tty-in" rows="1" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck="false" aria-label="Terminal"></textarea><button type="button" class="sh-q sh-end" hidden></button><div class="tty-bar"><i class="tty-what"></i><button type="button" class="sh-q tty-send"></button></div><div class="tty-ask" role="alertdialog" hidden><i></i><button type="button" class="tty-yes">Close</button><button type="button" class="tty-no">Keep</button></div><i class="tty-probe" aria-hidden="true"></i>';
      const q = s => el.querySelector(s); Object.assign(this, { scr: q(".tty-scr"), pad: q(".tty-pad"), rowsEl: q(".tty-rows"), live: q(".tty-live"), selEl: q(".tty-sel"), cur: q(".tty-cur"), box: q(".tty-in"), endB: q(".sh-end"), what: q(".tty-what"), sendB: q(".tty-send"), askEl: q(".tty-ask") }); q(".tty-probe").textContent = "0".repeat(200);
      this.box.addEventListener("input", e => { if (e.isComposing) return; const t = this.box.value; this.box.value = ""; if (t) this.type(this.vim ? t : t.replace(/\n+$/, "").replace(/\s*\n\s*/g, " ")); });
      this.box.addEventListener("compositionend", () => { const t = this.box.value; this.box.value = ""; if (t) this.type(t); });
      this.box.addEventListener("focus", () => { this.on = true; this.used = Date.now(); el.classList.add("on"); this.cb.focus?.(true); this.draw(); });
      this.box.addEventListener("blur", () => { this.on = false; el.classList.remove("on"); this.cb.focus?.(false); this.draw(); });
      this.scr.addEventListener("scroll", () => { if (this.quiet || !this.scr.clientHeight) return; this.follow = this.vim || this.scr.scrollHeight - this.scr.scrollTop - this.scr.clientHeight < 8; if (this.follow) this.fresh = 0; this.top = this.scr.scrollTop; this.endDraw(); }, { passive: true });
      this.scr.addEventListener("mousedown", e => this.press(e));
      el.addEventListener("mousedown", e => { if (!e.target.closest("textarea")) e.preventDefault(); });   /* no click in here takes the keys from the hidden box */
      this.endB.addEventListener("click", () => { this.toEnd(); this.focus(); });
      this.sendB.addEventListener("click", () => this.cb.send?.());
      q(".tty-yes").addEventListener("click", () => this.answer(true)); q(".tty-no").addEventListener("click", () => this.answer(false));
      new ResizeObserver(() => this.fit()).observe(this.scr); document.fonts?.ready.then(() => { this.redo = true; this.fit(); });
    }
    focus() { if (this.askEl.hidden) this.box.focus({ preventScroll: true }); }
    /* its card (host): that moves as a whole, so the text, the scroll place and what runs stay */
    mount(host, cb) { this.cb = cb; if (this.el.parentNode === host) return; this.leave(); host.append(this.el); this.draw(); }
    leave() { if (document.activeElement === this.box) this.box.blur(); this.asked = null; this.askEl.hidden = true; this.el.remove(); }
    /* a picture of the screen for the miniature you drag */
    still() { const d = document.createElement("div"); d.className = "tty still"; d.innerHTML = '<div class="tty-scr"><div class="tty-pad"></div></div>'; d.querySelector(".tty-pad").append(...(this.vim ? this.vimLines() : [...this.lines.slice(-40), this.liveLine()]).map(l => this.lineEl(l))); requestAnimationFrame(() => { d.firstChild.scrollTop = 1e6; }); return d; }
    /* the size in columns and rows follows the window. Zoom is a transform on the canvas, so it changes neither */
    fit() { const w = this.scr.clientWidth, h = this.scr.clientHeight; if (!w || !h) return; const cw = this.el.querySelector(".tty-probe").offsetWidth / 200 || 7.8, cols = Math.max(8, Math.floor((w - 28 + .01) / cw)), rows = Math.max(2, Math.floor((h - 20) / ROW));
      if (cols !== this.cols || rows !== this.rows || cw !== this.cw) { if (cols !== this.cols || cw !== this.cw) this.redo = true; Object.assign(this, { cols, rows, cw }); this.vimFix(); } this.draw(); }
    rowsOf(l) { return Math.max(1, Math.ceil(l.reduce((n, s) => n + s[0].length, 0) / this.cols)); }
    lineEl(l) { const d = document.createElement("div"); let h = "", col = 0; const cut = "</div><div>"; h = "<div>"; for (const [t, c] of l) for (let i = 0; i < t.length;) { if (col === this.cols) { h += cut; col = 0; } const part = t.slice(i, i + this.cols - col), x = esc(part).replace(/[^\x00-\u02ff]/g, u => `<u>${u}</u>`); h += c ? `<i class="t-${c}">${x}</i>` : x; col += part.length; i += part.length; } d.innerHTML = h + "</div>"; return d; }
    draw() { if (this.raf) return; this.raf = requestAnimationFrame(() => { this.raf = 0; this.paint(); }); }
    paint() {
      const { rowsEl: R, scr } = this; if (!scr.clientHeight || !this.cw) { this.redo = true; return; } const v = this.vim; this.quiet = true; this.el.classList.toggle("full", !!v);
      if (v) { R.replaceChildren(...this.vimLines().map(l => this.lineEl(l))); this.live.replaceChildren(); this.redo = true; scr.scrollTop = 0; }
      else { if (this.redo || R.childElementCount > this.lines.length || this.drawn > this.next) { R.replaceChildren(); this.drawn = this.base; this.redo = false; } if (this.drawn < this.next) R.append(...this.lines.slice(this.drawn - this.base).map(l => this.lineEl(l))); this.drawn = this.next;
        this.live.replaceChildren(this.lineEl(this.liveLine())); }
      const head = v ? 0 : this.job ? 0 : text(this.prompt()).length, off = head + this.pos, at = v ? v.mode === ":" ? [this.rows - 1, v.cmd.length + 1] : [v.r - v.top, v.c] : [Math.floor(off / this.cols), off % this.cols], y0 = v ? 0 : this.lines.reduce((n, l) => n + this.rowsOf(l), 0);
      if (!v && at[0] >= this.rowsOf(this.liveLine())) this.live.firstChild.append(document.createElement("div"));
      Object.assign(this.cur.style, { left: at[1] * this.cw + "px", top: (y0 + at[0]) * ROW + "px", width: this.cw + "px" }); this.cur.classList.toggle("bar", !!v && v.mode === "i"); this.cur.textContent = v ? (v.mode === ":" ? "" : v.buf[v.r][v.c] || "") : this.input[this.pos] || "";
      const st = [at[1], y0 + at[0]].join(); if (st !== this.curAt) { this.curAt = st; this.cur.style.animation = "none"; void this.cur.offsetWidth; this.cur.style.animation = ""; }   /* solid while you type */
      this.selDraw(); if (!v) scr.scrollTop = this.follow ? scr.scrollHeight : this.top || 0; this.quiet = false; this.endDraw(); this.barDraw();
    }
    liveLine() { return this.job ? [[this.input, ""]] : [...this.prompt(), [this.input, ""]]; }
    endDraw() { this.endB.hidden = this.follow || !!this.vim; const t = this.fresh ? `\u2193 ${this.fresh} new line${this.fresh === 1 ? "" : "s"}` : "\u2193 Latest"; if (this.endB.textContent !== t) this.endB.textContent = t; }
    barDraw() { const g = this.grab(), t = !g ? "" : `${g.name} \u00b7 ${plural(g.n)}`; if (this.what.textContent !== t) this.what.textContent = this.what.title = t; this.sendB.disabled = !g; }

    /* ---- selecting with the mouse: points are [line, column]; the line after the last one is what you are typing ---- */
    shown() { return this.vim ? this.vimLines() : [...this.lines, this.liveLine()]; }
    pointAt(e) { const r = this.pad.getBoundingClientRect(), z = r.width / this.pad.offsetWidth || 1, L = this.shown(), x = Math.max(0, Math.round((e.clientX - r.left) / z / this.cw)); let row = Math.floor((e.clientY - r.top) / z / ROW); if (row < 0) return [0, 0];
      for (let i = 0; i < L.length; i++) { const n = this.rowsOf(L[i]); if (row < n) return [i, Math.min(text(L[i]).length, row * this.cols + Math.min(this.cols, x))]; row -= n; } return [L.length - 1, text(L.at(-1)).length]; }
    press(e) {
      if (e.button !== 0 || e.shiftKey) return; const a = this.pointAt(e), L = this.shown(), t = text(L[a[0]]); this.focus();
      if (e.detail === 2) { let i = a[1], j = a[1]; while (i > 0 && /\S/.test(t[i - 1])) i--; while (j < t.length && /\S/.test(t[j])) j++; this.sel = i < j ? { a: [a[0], i], b: [a[0], j] } : null; this.selDraw(); this.barDraw(); return; }
      if (e.detail > 2) { this.sel = t ? { a: [a[0], 0], b: [a[0], t.length] } : null; this.selDraw(); this.barDraw(); return; }
      this.sel = null; this.selDraw(); this.barDraw(); let last = e, timer = 0; const mark = m => { last = m; const b = this.pointAt(m); this.sel = b[0] === a[0] && b[1] === a[1] ? null : { a, b }; this.selDraw(); };
      const roll = () => { const r = this.scr.getBoundingClientRect(), d = last.clientY < r.top ? -1 : last.clientY > r.bottom ? 1 : 0; if (d && this.sel) { this.scr.scrollTop += d * ROW; mark(last); } };
      const up = () => { removeEventListener("mousemove", mark); removeEventListener("mouseup", up); clearInterval(timer); this.barDraw(); }; addEventListener("mousemove", mark); addEventListener("mouseup", up); timer = setInterval(roll, 60);
    }
    span() { const s = this.sel; if (!s) return null; const back = s.a[0] > s.b[0] || s.a[0] === s.b[0] && s.a[1] > s.b[1]; return back ? [s.b, s.a] : [s.a, s.b]; }
    unselect() { if (this.sel) { this.sel = null; this.selDraw(); this.draw(); } }
    selDraw() { const s = this.span(); if (!s) { if (this.selEl.firstChild) this.selEl.replaceChildren(); return; } const L = this.shown(), out = []; let y = 0;
      for (let i = 0; i < L.length && i <= s[1][0]; i++) { const n = this.rowsOf(L[i]); if (i >= s[0][0]) { const from = i === s[0][0] ? s[0][1] : 0, to = i === s[1][0] ? s[1][1] : text(L[i]).length; for (let r = 0; r < n; r++) { const a = Math.max(from, r * this.cols), b = Math.min(to, (r + 1) * this.cols); if (b > a || i < s[1][0] && to === from && r === 0) { const d = document.createElement("div"); Object.assign(d.style, { left: (a - r * this.cols) * this.cw + "px", top: (y + r) * ROW + "px", width: Math.max(.5, b - a) * this.cw + "px" }); out.push(d); } } } y += n; }
      this.selEl.replaceChildren(...out); }
    picked() { const s = this.span(); if (!s) return null; return this.shown().slice(s[0][0], s[1][0] + 1).map((l, i, L) => { let t = text(l); if (i === L.length - 1) t = t.slice(0, s[1][1]); return i ? t : t.slice(s[0][1]); }); }
    copy() { const t = (this.picked() || []).map(l => l.trimEnd()).join("\n"); if (!t) return; const b = this.box; b.value = t; b.select(); let ok = false; try { ok = document.execCommand("copy"); } catch (e) {} b.value = ""; if (!ok) try { navigator.clipboard.writeText(t).catch(() => {}); } catch (e) {} this.unselect(); this.cb.say?.("copied"); }

    /* what "Send to chat" takes, and what an agent would get: the selection, a full-screen program's screen, else the last command with all of its output. { name, text, n: its lines, left: how many were left out } */
    grab(agent) {
      let L, name; const s = !agent && this.picked(), r = this.cmds.at(-1);
      if (s && s.some(l => l.trim())) { L = s; name = "Selection"; } else if (this.vim) { L = this.vimLines().map(text); name = this.vim.name; } else if (r && r.a >= this.base) { L = this.lines.slice(r.a - this.base + 1, (r.z ?? this.next) - this.base).map(text); name = r.c; } else return null;
      L = L.map(l => l.trimEnd()); while (L.length && !L.at(-1)) L.pop(); const n = L.length, left = n > HEAD + TAIL ? n - HEAD - TAIL : 0; if (left) L = [...L.slice(0, HEAD), `\u2026 ${left} lines left out \u2026`, ...L.slice(-TAIL)];
      if (!s && !this.vim) L.unshift("$ " + name); return { name, text: L.join("\n"), n, left };
    }
    /* a question in the card's own bottom line; yes() when you agree */
    ask(t, yes) { this.asked = yes; this.askEl.querySelector("i").textContent = t; this.askEl.hidden = false; this.askEl.querySelector(".tty-yes").focus({ preventScroll: true }); }
    answer(ok) { const f = this.asked; this.asked = null; this.askEl.hidden = true; if (ok && f) f(); else this.focus(); }
    sendTo(t) { if (this.sendB.textContent !== t) this.sendB.textContent = this.sendB.title = t; }
    took() { const t = this.job ? Math.floor((Date.now() - this.job.t0) / 1000) : 0, h = Math.floor(t / 3600), m = Math.floor(t / 60) % 60; return h ? `${h}h ${m}m` : m ? `${m}m ${t % 60}s` : `${t}s`; }
    data() { return { id: this.id, ws: this.ws, cwd: this.cwd, name: this.name, hist: this.hist.slice(-50), lines: this.lines.slice(-KEEP), base: this.next - Math.min(KEEP, this.lines.length), cmds: this.cmds, job: this.job, code: this.code, from: this.from }; }
  }

  /* ---- kept over a reload: the shells, and per canvas what floats, windows with their cards and single cards (free: { ws: [...] }, written by TW in index.html). Where the others stand is saved with their chat's section ---- */
  let free = {}; try { const k = JSON.parse(localStorage.getItem(KEY)); if (k) { (k.shells || []).forEach(o => new Shell(o)); free = k.free || {}; } } catch (e) {}
  const save = () => { if (!dirty.on) return; dirty.on = false; try { localStorage.setItem(KEY, JSON.stringify({ shells: all.map(s => s.data()), free })); } catch (e) {} };
  setInterval(save, 1500); addEventListener("pagehide", save); setInterval(() => all.forEach(s => s.tick()), 100);
  const has = t => t && t.closest ? t.closest(".tty")?._shell : null;
  /* first in line on the window (this file loads before every other key handler): a key pressed in a terminal belongs to its shell and nothing of Clerse sees it. Not while a window is dragged: there Esc ends the drag */
  addEventListener("keydown", e => { const s = e.target.matches?.(".tty-in") && has(e.target); if (!s || document.querySelector(".play.tdrag, .cm-root")) return; e.stopImmediatePropagation(); s.key(e); }, true);
  addEventListener("keydown", e => { const s = e.target.closest?.(".tty-ask") && has(e.target); if (!s) return; e.stopImmediatePropagation(); if (e.key === "Escape") { e.preventDefault(); s.answer(false); } }, true);   /* the same for the question in it: Tab and Enter work on its buttons */
  /* a press anywhere else gives the keys back to Clerse */
  addEventListener("pointerdown", e => { const a = document.activeElement; if (a?.matches(".tty-in") && !e.target.closest?.(".tty")) a.blur(); }, true);
  return { all, reduced, save, open: o => new Shell(o), get: id => all.find(s => s.id === id), of: ws => all.filter(s => s.ws === ws), end: ws => { all.filter(s => s.ws === ws).forEach(s => s.end()); delete free[ws]; dirty.on = true; save(); },
    freeOf: ws => free[ws] || [], setFree: (ws, L) => { free[ws] = L; dirty.on = true; },
    running: ws => all.filter(s => s.ws === ws && s.busy()).map(s => ({ cmd: s.title(), place: s.from || "Terminal", time: () => s.took(), stop: () => s.stop() })) };
})();
