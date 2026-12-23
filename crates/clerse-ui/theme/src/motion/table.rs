//! Every motion, by what moves. The string is its source: text of
//! `docs/artifact/versions/ux/<file>` ("…" joins pieces that stand apart), and a test reads the
//! duration, delay and curve back out of it.

use super::curves::*;
use std::time::Duration;

/// For a loop, `ms` is one round.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub ms: u64,
    pub delay_ms: u64,
    pub ease: Ease,
}

impl Motion {
    /// From the start of the wait to the end.
    pub const fn total_ms(self) -> u64 {
        self.delay_ms + self.ms
    }

    /// Eased progress `ms` after the start: 0 through the wait, 1 from the end on.
    pub fn at(self, ms: f32) -> f32 {
        let past = ms - self.delay_ms as f32;
        if past >= self.ms as f32 {
            1.
        } else if past <= 0. {
            0.
        } else {
            (self.ease)(past / self.ms as f32)
        }
    }

    /// The whole run (wait included), or zero with motion off.
    pub fn dur(self) -> Duration {
        super::dur(self.total_ms())
    }
}

pub struct Row {
    pub name: &'static str,
    pub motion: Motion,
    pub file: &'static str,
    pub source: &'static str,
}

/// How long something holds or is held back, with nothing moving.
pub struct WaitRow {
    pub name: &'static str,
    pub ms: u64,
    pub file: &'static str,
    pub source: &'static str,
}

const PAGE: &str = "index.html";
const MENU: &str = "menu.css";
const MENU_JS: &str = "menu.js";

macro_rules! motions {
    ($($(#[$doc:meta])* $name:ident: $ms:literal $(after $delay:literal)?, $ease:ident, $file:ident, $source:literal;)+) => {
        $($(#[$doc])* pub const $name: Motion = Motion {
            ms: $ms,
            delay_ms: 0 $(+ $delay)?,
            ease: $ease,
        };)+
        pub const MOTIONS: &[Row] = &[$(Row {
            name: stringify!($name),
            motion: $name,
            file: $file,
            source: $source,
        }),+];
    };
}

macro_rules! waits {
    ($($(#[$doc:meta])* $name:ident: $ms:literal, $file:ident, $source:literal;)+) => {
        $($(#[$doc])* pub const $name: u64 = $ms;)+
        pub const WAITS: &[WaitRow] = &[$(WaitRow {
            name: stringify!($name),
            ms: $name,
            file: $file,
            source: $source,
        }),+];
    };
}

motions! {
    HOVER: 120, ease_css, PAGE, "transition: background-color .12s, color .12s";
    /// A tooltip or a row of small buttons showing.
    HINT: 120, ease_css, PAGE, "pointer-events: none; transition: opacity .12s; }";
    CARET_TURN: 150, ease_css, PAGE, "transition: transform .15s; } .pcrumb .car";
    PILL_SWAP: 260, ease_lift, PAGE, "animation: pillSwap .26s cubic-bezier(.2, .8, .3, 1)";
    /// See [`breath`](super::breath) for its shape.
    BREATH: 1400, ease_soft, PAGE, "animation: pillBreath 1.4s ease-in-out infinite";
    PING: 1600, ease_out, PAGE, "animation: pillPing 1.6s ease-out infinite";
    WAIT_PULSE: 1800, ease_soft, PAGE, "animation: attnPulse 1.8s ease-in-out infinite";
    SPINNER: 750, linear, PAGE, "animation: tspin .75s linear infinite";
    /// What is outside the focus stage dims, and link lines and windows light up.
    STAGE_FADE: 250, ease_css, PAGE, ".play .bwin, .play .blinks, .play .psection { transition: filter .25s; }";
    SCROLLBAR_OUT: 350, ease_css, PAGE, "transition: opacity .35s, background .15s, left .15s, width .15s";
    SCROLLBAR_WIDEN: 150, ease_css, PAGE, "background .15s, left .15s, width .15s";
    MARK_FLOAT: 1500, ease_float, PAGE, "animation: bob 1.5s cubic-bezier(.37, 0, .63, 1) infinite alternate";

    BOX_FADE: 180, ease_css, PAGE, "opacity: 0; transition: opacity .18s; } .play .bmark.on";
    BOX_GLIDE: 220, ease_land, PAGE, "DGLIDE = 220, … /* cubic-bezier(.2, .8, .25, 1) */";
    HELD_SHRINK: 160, ease_land, PAGE, "dEase((now - t0) / 160) … /* cubic-bezier(.2, .8, .25, 1) */";
    HELD_LAND: 260, ease_land, PAGE, "DLAND = 260; … /* cubic-bezier(.2, .8, .25, 1) */";

    TILE_GLIDE: 260, ease_out_cubic, PAGE, "clampN((t - g.t0) / 260, 0, 1); glApply(g, 1 - (1 - k) ** 3)";
    TILE_FADE: 200, ease_out, PAGE, "{ duration: 200, easing: \"ease-out\" }";
    /// Sections pushed out of each other's way.
    RELAX: 300, ease_out_cubic, PAGE, "(now - t0) / 300), e = k < 1 ? 1 - (1 - k) ** 3 : 1";
    /// Branches outside a section pushed out of each other's way.
    BRANCH_NUDGE: 260, ease_out_cubic, PAGE, "(now - t0) / 260), e = k < 1 ? 1 - (1 - k) ** 3 : 1";
    CHAT_LIFT: 160, ease_lift, PAGE, "transition: transform .16s cubic-bezier(.2, .8, .3, 1)";
    CHAT_DROP: 220, ease_lift, PAGE, "animation: drop .22s cubic-bezier(.2, .8, .3, 1)";
    CAM_FIT: 320, ease_glide, PAGE, "(now - t0) / 320), e = glide(k)";
    CAM_GO: 320, ease_out_cubic, PAGE, "(now - t0) / 320), e = 1 - Math.pow(1 - k, 3)";
    CAM_ZOOM: 220, ease_glide, PAGE, "(now - t0) / 220); setZoom(from + (target - from) * glide(p))";
    /// The camera makes room for a popup that opens past the edge.
    CAM_ROOM: 280, ease_out_cubic, PAGE, "(now - t0) / 280), e = 1 - Math.pow(1 - k, 3)";

    WINDOW_FLY: 260, ease_land, PAGE, "{ duration: 260, easing: \"cubic-bezier(.2, .8, .25, 1)\" }";
    CARD_IN: 240, ease_lift, PAGE, "animation: tfIn .24s cubic-bezier(.2, .8, .3, 1) both";
    /// What a View card shows coming in again when a click asks for it anew.
    CARD_SWAP: 240, ease_lift, PAGE, ".play .tfloat .tp-body.swap { animation: tfSwap .24s cubic-bezier(.2, .8, .3, 1) both; }";
    CARD_FOLD: 300, ease_lift, PAGE, ".play .tview.anim { transition: height .3s cubic-bezier(.2, .8, .3, 1)";
    /// The link line of a View under the pointer.
    LINK_MARCH: 1000, linear, PAGE, "animation: vMarch 1s linear infinite";
    /// A View answers a click on what it already shows.
    CARD_PING: 500, ease_out, PAGE, "animation: vping .5s ease-out";
    TAB_IN: 260, ease_lift, PAGE, "animation: tfTab .26s cubic-bezier(.2, .8, .3, 1) both";
    TAB_GROW: 240, ease_lift, PAGE, "transition: height .24s cubic-bezier(.2, .8, .3, 1)";
    /// The gap beside a tab that is no longer shown closes once its tail is in.
    TAB_GAP_CLOSE: 240 after 160, ease_lift, PAGE, "margin .24s cubic-bezier(.2, .8, .3, 1) … .play .tf-t:not(.on) { transition-delay: 0s, .16s";
    /// The shown tab's tail: out once the gap is there; back in at once.
    TAB_TAIL_OUT: 240 after 120, ease_lift, PAGE, "transition: transform .24s cubic-bezier(.2, .8, .3, 1); pointer … .play .tf-t.on .tf-curve { transition-delay: .12s";
    TAB_TAIL_IN: 240, ease_lift, PAGE, "transition: transform .24s cubic-bezier(.2, .8, .3, 1); pointer";
    TAB_TINT: 200, ease_css, PAGE, ".tf-curve path { fill: var(--tb); transition: fill .2s";
    TAB_BODY: 240, ease_lift, PAGE, "animation: tfSwap .24s cubic-bezier(.2, .8, .3, 1) both";
    SYMBOL_TINT: 150, ease_css, PAGE, "transition: background .15s, box-shadow .15s; } .play .psection .vsym[hidden]";

    BRANCH_IN: 320, ease_lift, PAGE, "animation: bwIn .32s cubic-bezier(.2, .8, .3, 1) both";
    WINDOW_FOLD: 300, ease_lift, PAGE, "transition: width .3s cubic-bezier(.2, .8, .3, 1), height .3s";
    WINDOW_FOLD_FADE: 180, ease_css, PAGE, ".play .cwin-body > * { transition: opacity .18s; }";
    BRANCH_LABEL: 150, ease_css, PAGE, ".play .bwin .bw-turn { position: relative; opacity: 0; transition: opacity .15s; }";
    MESSAGE_PULL: 200, ease_land, PAGE, "dEase((now - t0) / 200) … /* cubic-bezier(.2, .8, .25, 1) */";
    /// The text a branch was made from.
    BRANCHED: 700, ease_out, PAGE, "animation: branched .7s ease-out";
    BRANCH_FLASH: 1300, ease_out, PAGE, "animation: bFlash 1.3s ease-out";
    MESSAGE_FLASH: 3000, ease_out, PAGE, "animation: bFlashM 3s ease-out";

    EYE_TURN: 1100, ease_look, PAGE, "animation: agEye 1.1s cubic-bezier(.5, .1, .5, .9) infinite";
    LEFT_POPUP_IN: 280, ease_lift, PAGE, "animation: libIn .28s cubic-bezier(.2, .8, .3, 1) both";
    LEFT_POPUP_OUT: 190, ease_in, PAGE, "animation: libOut .19s ease-in both";
    FAN_HUB_IN: 160, ease_lift, PAGE, "animation: radHub .16s cubic-bezier(.2, .8, .3, 1) both";
    FAN_BUTTON_IN: 220, ease_spring, PAGE, "animation: radFan .22s cubic-bezier(.2, .9, .3, 1.2) both";
    FAN_BUTTON_OUT: 140, ease_in, PAGE, "animation: radFanX .14s ease-in both";
    FAN_HUB_OUT: 140 after 70, ease_in, PAGE, "animation: radHubX .14s ease-in .07s both";

    MENU_IN: 300, ease_unroll, PAGE, "animation: dropIn .3s cubic-bezier(.16, 1, .3, 1) backwards";
    MENU_OUT: 160, ease_in, PAGE, "animation: dropOut .16s ease-in both";
    SUGGEST_IN: 260, ease_lift, PAGE, "animation: sugUp .26s cubic-bezier(.2, .8, .3, 1) both";
    SUGGEST_OUT: 160, ease_in, PAGE, "animation: sugDown .16s ease-in both";
    EFFORT_FADE: 150, ease_css, PAGE, "opacity: .4; transition: opacity .15s; }";
    MODE_SWAP: 220, ease_lift, PAGE, "animation: pillSwap .22s cubic-bezier(.2, .8, .3, 1)";
    CONTEXT_IN: 320, ease_unroll, PAGE, "animation: cxIn .32s cubic-bezier(.16, 1, .3, 1) backwards";
    CONTEXT_BAR: 500, ease_lift, PAGE, "animation: cxGrow .5s cubic-bezier(.2, .8, .3, 1) both";
    CONTEXT_LIST: 300, ease_unroll, PAGE, "transition: max-height .3s cubic-bezier(.16, 1, .3, 1)";
    CONTEXT_LIST_FADE: 200, ease_css, PAGE, "opacity .2s, padding-bottom .3s";
    CONTEXT_METER: 400, ease_css, PAGE, "transition: width .4s; }";
    SEND_RECOIL: 280, ease_lift, PAGE, "animation: sent .28s cubic-bezier(.2, .8, .3, 1)";
    COMPOSER_GLIDE: 420, ease_lift, PAGE, "{ duration: 420, easing: \"cubic-bezier(.2, .8, .3, 1)\" }";
    /// Text brought back from history.
    RECALL: 220, ease_out, PAGE, "animation: recall .22s ease-out";
    QUEUE_IN: 220, ease_out, PAGE, "animation: cqIn .22s ease-out both";
    QUEUE_MORE: 300, ease_out, PAGE, "animation: cqMore .3s ease-out";
    QUEUE_SLIDE: 380, ease_lift, PAGE, "{ duration: 380, easing: \"cubic-bezier(.2, .8, .3, 1)\" }";

    MESSAGE_IN: 600, ease_bump, PAGE, "animation: bump .6s cubic-bezier(.22, .7, .3, 1) both";
    WORD_UP: 600, ease_bump, PAGE, "animation: wordup .6s cubic-bezier(.22, .7, .3, 1) both";
    WORD_IN: 340, ease_out, PAGE, "animation: word .34s ease-out both";
    TOOL_FOLD: 220, ease_in_out, PAGE, "{ duration: 220, easing: \"cubic-bezier(.4, 0, .2, 1)\" }";
    TOOL_UNFOLD: 240, ease_lift, PAGE, "{ duration: 240, easing: \"cubic-bezier(.2, .8, .3, 1)\" }";
    PLAN_IN: 300, ease_lift, PAGE, "animation: cpIn .3s cubic-bezier(.2, .8, .3, 1) both";
    PLAN_UNFOLD: 220, ease_lift, PAGE, "transition: grid-template-rows .22s cubic-bezier(.2, .8, .3, 1)";
    /// A turn's time under the pointer, and once after the turn ([`linger`](super::linger)).
    TURN_TIME: 300, ease_css, PAGE, "opacity: 0; transition: opacity .3s; }";
    TURN_LINGER: 3400, ease_css, PAGE, "animation: tdur 3.4s ease both";

    CLEAR_OUT: 260, ease_in_out, PAGE, "{ duration: 260, delay: Math.min(i, 8) * 18, easing: ease … const ease = \"cubic-bezier(.4,0,.2,1)\"";
    CLEAR_LINE: 700, ease_in_out, PAGE, "{ duration: 700, easing: ease, … const ease = \"cubic-bezier(.4,0,.2,1)\"";
    CLEAR_LABEL_OUT: 220 after 480, ease_in_out, PAGE, "{ duration: 220, delay: 480, easing: ease, … const ease = \"cubic-bezier(.4,0,.2,1)\"";
    CLEAR_LABEL_IN: 260, ease_in_out, PAGE, "{ duration: 260, easing: ease }); }); … const ease = \"cubic-bezier(.4,0,.2,1)\"";
    CLEAR_COMPOSER: 600, ease_in_out, PAGE, "{ duration: 600, easing: ease } … const ease = \"cubic-bezier(.4,0,.2,1)\"";
    CLEAR_HEAD_IN: 300 after 120, ease_in_out, PAGE, "{ duration: 300, delay: 120, easing: ease, … const ease = \"cubic-bezier(.4,0,.2,1)\"";
    CLEAR_HELLO_IN: 300 after 160, ease_in_out, PAGE, "{ duration: 300, delay: 160, easing: ease, … const ease = \"cubic-bezier(.4,0,.2,1)\"";

    DRAWER_IN: 280, ease_drawer, PAGE, "animation: rlExt .28s cubic-bezier(.2, .9, .25, 1) both";
    DRAWER_OUT: 180, ease_in, PAGE, "animation: rlExt .18s ease-in reverse both";
    LOGO_TURN: 420, ease_overshoot, PAGE, "animation: logoTurn .42s cubic-bezier(.3, 1.5, .5, 1)";
    LOGO_PRESS: 120, ease_out, PAGE, ".rl-logo svg { transition: transform .12s ease-out; }";
    SPLASH_OUT: 350 after 120, ease_css, PAGE, "transition: opacity .35s ease; … reduced ? 200 : 350); }, 120); };";

    HUB_IN: 170, ease_quick, MENU_JS, "{ duration: 170, easing: 'cubic-bezier(.2,0,0,1)' }";
    HUB_OUT: 140, ease_out, MENU_JS, "{ duration: 140, easing: 'ease-out' }";
    HUB_TURN: 420, ease_overshoot, MENU, "animation: cmTurn .42s cubic-bezier(.3, 1.5, .5, 1)";
    SIDEBAR: 280, ease_in_out, MENU_JS, "DUR = 280, … EASE = 'cubic-bezier(.4,0,.2,1)'";
    SIDEBAR_LABEL_IN: 130 after 130, linear, MENU, "animation:lblIn .13s .13s linear backwards";
    BULGE_OUT: 240, ease_drawer, MENU, "transition:clip-path .24s cubic-bezier(.2,.9,.25,1)";
    BULGE_BACK: 180, ease_in, MENU, "transition:clip-path .18s ease-in";
    BULGE_GLIDE: 220, ease_drawer, MENU, "top .22s cubic-bezier(.2,.9,.25,1),width .22s cubic-bezier(.2,.9,.25,1)";
    BULGE_LABEL: 160, ease_out, MENU_JS, "{ duration: 160, easing: 'ease-out' }";
    BULGE_ICON: 220, ease_drawer, MENU, "transition:transform .22s cubic-bezier(.2,.9,.25,1)";
    COUNT_BUMP: 500, ease_slide, MENU, "animation:cmBump .5s cubic-bezier(.32,.72,0,1)";
    FIELD_IN: 280, ease_slide, MENU, "animation:cmSlide .28s cubic-bezier(.32,.72,0,1)";
    FIELD_OUT: 220, ease_slide, MENU, "animation:cmSlideOut .22s cubic-bezier(.32,.72,0,1) forwards";
    ROW_CHIP: 220, ease_lift, MENU, "animation:cmAgPop .22s cubic-bezier(.2,.8,.3,1) both";
    WAIT_IN: 260, ease_slide, MENU, "animation:wtPop .26s cubic-bezier(.32,.72,0,1)";
    WAIT_OPEN: 380, ease_slide, MENU, "transition: grid-template-rows var(--dur) var(--ease); … --ease: cubic-bezier(.32,.72,0,1); --dur: .38s;";
    WAIT_LEAVE_FADE: 200, ease_css, MENU, "opacity .2s ease, max-height";
    WAIT_LEAVE_FOLD: 380 after 120, ease_slide, MENU, "--ease: cubic-bezier(.32,.72,0,1); --dur: .38s; … max-height var(--dur) var(--ease) .12s";
    KEYS_DIM: 200, ease_css, MENU, "animation:cmKeysFade .2s ease";
    KEYS_PANEL: 320, ease_slide, MENU, "animation:cmKeysUp .32s cubic-bezier(.32,.72,0,1)";
    DIALOG_IN: 200, ease_slide, MENU, "animation:cmDlg .2s cubic-bezier(.32,.72,0,1)";
    CHOICE_IN: 160, ease_quick, MENU, "animation:pmPop .16s cubic-bezier(.2,0,0,1)";
    CHOICE_CHEVRON: 200, ease_css, MENU, "transition:transform .2s ease";
    RULE_FADE: 200, ease_css, MENU, "opacity .2s ease,height .3s";
    RULE_FOLD: 300 after 100, ease_slide, MENU, "height .3s cubic-bezier(.32,.72,0,1) .1s";
    USAGE_FOLD: 260, ease_slide, MENU, "transition:grid-template-rows .26s cubic-bezier(.32,.72,0,1)";
    USAGE_FADE: 200, ease_css, MENU, ",opacity .2s}";
    USAGE_CHEVRON: 200, ease_quick, MENU, "transition:transform .2s cubic-bezier(.2,0,0,1)";
    COST_TIP: 120, ease_quick, MENU, "left .12s cubic-bezier(.2,0,0,1),top .12s cubic-bezier(.2,0,0,1)";
    COST_DIM: 120, ease_css, MENU, "border-radius:6px;transition:opacity .12s}";
}

waits! {
    /// How long a new place must hold before the box goes there.
    BOX_SETTLE_MS: 70, PAGE, "DSETTLE = 70,";
    /// How long a held card stands over a hidden tab before that tab opens.
    TAB_PEEK_MS: 450, PAGE, "now - peek.t > 450";
    /// Away from the tab for longer than this, the stop there starts anew.
    TAB_PEEK_AWAY_MS: 1000, PAGE, "now - peek.last > 1000";
    /// How long a window stays lit after a jump; after a click on its tool row; a message.
    FLASH_MS: 1400, PAGE, "flashEl = (el, ms = 1400)";
    FLASH_TOOL_MS: 900, PAGE, "flashEl(vw.el, 900)";
    FLASH_MESSAGE_MS: 3000, PAGE, "flashEl(m, 3000)";
    /// The fan opens after this long on its zone; button `i` starts at 50 + 40 i ms (closing, 50
    /// earlier); it stays this long after the pointer leaves it.
    FAN_OPEN_DELAY_MS: 90, PAGE, "show(); chk(); } }, 90)";
    FAN_BUTTON_DELAY_MS: 50, PAGE, "--d:${50 + i * 40}ms";
    FAN_BUTTON_STAGGER_MS: 40, PAGE, "--d:${50 + i * 40}ms";
    FAN_REMOVE_MS: 230, PAGE, "ring.classList.remove(\"show\", \"closing\"); }, 230)";
    FAN_LINGER_MS: 200, PAGE, "chk(); else hide(); }, 200)";
    SCROLL_FADE_MS: 1100, PAGE, "sb.classList.remove(\"show\"); }, 1100)";
    LIST_THUMB_MS: 900, PAGE, "el.removeAttribute(\"data-sc\"), 900)";
    MSG_COPIED_MS: 1200, PAGE, "btn.innerHTML = ICON.copy; }, 1200)";
    SPLASH_SKIP_AFTER_MS: 50, PAGE, "addEventListener(\"keydown\", fin, true); } }, 50)";
    /// Each message starts this long after the one above it.
    CLEAR_STAGGER_MS: 18, PAGE, "Math.min(i, 8) * 18";
}
