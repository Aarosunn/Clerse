use super::super::content::tool_spinner;
use super::super::markdown::{
    MD_CODE_LINE, MD_CODE_PAD_X, MD_CODE_PAD_Y, MD_CODE_RADIUS, MD_CODE_TYPE,
};
use super::*;
use crate::motion;
use gpui::{Div, StatefulInteractiveElement, prelude::FluentBuilder};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum FormulaFix {
    Offer,
    Fixing,
    Failed,
    Fixed {
        by: Rc<[SharedString]>,
        as_written: bool,
    },
}

pub type FormulaFixes = Rc<[(SharedString, FormulaFix)]>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenFormula {
    pub source: SharedString,
    pub why: SharedString,
}

pub type OnFormula = Rc<dyn Fn(BrokenFormula, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct FormulaButtons {
    pub fixes: FormulaFixes,
    pub on_click: OnFormula,
}

impl PartialEq for FormulaButtons {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.on_click, &other.on_click) && self.fixes == other.fixes
    }
}

pub fn fix_of(fixes: &[(SharedString, FormulaFix)], source: &str) -> FormulaFix {
    let found = fixes.iter().find(|(of, _)| of == source);
    found.map_or(FormulaFix::Offer, |(_, fix)| fix.clone())
}

pub(in crate::components) struct FixButton {
    pub(in crate::components) fix: FormulaFix,
    pub(in crate::components) on_click: OnFormula,
    pub(in crate::components) agent: AgentLook,
    pub(in crate::components) at_rest: bool,
}

const TYPE: f32 = 12.;
const HIGH: f32 = 24.;
const PAD: f32 = 8.;
const TOP: f32 = 7.5;
const RIGHT: f32 = 7.5;
const LEFT: f32 = 8.;
const LEFT_OF_DRAWN: f32 = 12.;
const GAP: f32 = 7.;
const HIT: f32 = 9.;
const RADIUS: f32 = 6.;
const STILL: &str = "Still cannot be drawn";
const STILL_TYPE: f32 = 12.5;
const STILL_LINE: f32 = 1.45;
const STILL_UP: f32 = 3.;
const STILL_BELOW: f32 = 0.7;
const FADE: f32 = 24.;

struct Words {
    name: &'static str,
    label: &'static str,
    tip: Option<String>,
}

fn words(fix: &FormulaFix, agent: AgentLook) -> Words {
    let who = match agent {
        AgentLook::Claude => "Claude",
        AgentLook::Other => "the agent",
        named => named.name(),
    };
    match fix {
        FormulaFix::Offer | FormulaFix::Failed => Words {
            name: "formula-fix",
            label: "Fix",
            tip: Some(format!("Ask {who} to correct this formula")),
        },
        FormulaFix::Fixing => Words {
            name: "formula-fixing",
            label: "Fixing\u{2026}",
            tip: None,
        },
        FormulaFix::Fixed {
            as_written: false, ..
        } => Words {
            name: "formula-fixed",
            label: "fixed",
            tip: Some(format!("Show the code as {who} wrote it")),
        },
        FormulaFix::Fixed {
            as_written: true, ..
        } => Words {
            name: "formula-as-written",
            label: "as written",
            tip: Some("Show the corrected formula".to_owned()),
        },
    }
}

#[derive(Default)]
pub(super) struct Seen {
    fix: Option<Option<FormulaFix>>,
    changes: usize,
    had_button: bool,
}

impl Seen {
    pub(super) fn now(&mut self, fix: Option<&FormulaFix>, at_rest: bool) -> (usize, bool) {
        if self.fix.as_ref().is_none_or(|was| was.as_ref() != fix) {
            self.changes = match self.fix.is_some() && !at_rest {
                true => self.changes + 1,
                false => 0,
            };
            self.had_button = matches!(self.fix, Some(Some(_)));
            self.fix = Some(fix.cloned());
        }
        (self.changes, self.had_button)
    }
}

pub(super) struct Broken {
    pub(super) id: SharedString,
    pub(super) of: BrokenFormula,
    pub(super) size: f32,
    pub(super) color: u32,
    pub(super) code: AnyElement,
    pub(super) button: FixButton,
    pub(super) changes: usize,
    pub(super) had_button: bool,
}

impl Broken {
    pub(super) fn draw(mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let k = self.size / TYPE_BODY;
        let code = std::mem::replace(&mut self.code, gpui::Empty.into_any_element());
        let lines = self.of.source.trim_end_matches('\n').split('\n').count();
        let code_high =
            self.size * (lines as f32 * MD_CODE_LINE * MD_CODE_TYPE + 2. * MD_CODE_PAD_Y);
        let code_high = code_high.max(TOP * k + HIGH * k);
        let drawn = match &self.button.fix {
            FormulaFix::Fixed { by, .. } => Some(self.corrected(&by.clone(), window, cx)),
            _ => None,
        };
        let (block, high) = match (drawn, &self.button.fix) {
            (Some((drawn, high)), FormulaFix::Fixed { as_written, .. }) => {
                let high = high.max(HIGH * k);
                match as_written {
                    false => (self.in_place(drawn, k, window, cx), high),
                    true => {
                        let centred = lines == 1;
                        let block = self.code_box(code, k, centred, window, cx).min_h(u(high));
                        (block, high.max(code_high))
                    }
                }
            }
            (_, FormulaFix::Failed) => {
                let still = self.arrives("still", still(self.size));
                let still_high = (STILL_TYPE * STILL_LINE - STILL_UP + STILL_BELOW * TYPE_BODY) * k;
                let block = self.code_box(code, k, false, window, cx).child(still);
                (block, code_high + still_high)
            }
            _ => (self.code_box(code, k, false, window, cx), code_high),
        };
        let at = match self.button.at_rest {
            true => high,
            false => motion::glide(self.key("high"), high, motion::TOOL_UNFOLD, window, cx),
        };
        let block = block.flex_none().w_full();
        (div().w_full().min_w_0().flex().flex_col())
            .when(at != high, |d| d.h(u(at)).overflow_hidden())
            .child(block)
            .into_any_element()
    }

    fn key(&self, part: &str) -> SharedString {
        format!("{part}{}", self.id).into()
    }

    fn arrives(&self, part: &str, el: Div) -> AnyElement {
        if self.changes == 0 {
            return el.into_any_element();
        }
        let id = self.key(&format!("{part}{}", self.changes));
        motion::play(el, id, motion::WORD_IN, Styled::opacity)
    }

    fn corrected(&self, by: &[SharedString], window: &mut Window, cx: &mut App) -> (Div, f32) {
        let gap = self.size * MD_BLOCK_GAP;
        let mut high = -gap;
        let all: Vec<AnyElement> = (by.iter().enumerate())
            .map(|(n, source)| {
                let id = self.key(&format!("fix{n}"));
                match drawing(id, source, (self.color, self.size), window, cx) {
                    Ok((formula, h)) => {
                        high += h + gap;
                        formula.into_any_element()
                    }
                    Err(_) => {
                        high += self.size * PROSE_LINE + gap;
                        mono(self.size * MD_CODE_TYPE, TEXT_PROSE)
                            .child(source.clone())
                            .into_any_element()
                    }
                }
            })
            .collect();
        let column = (div().flex_none().flex().flex_col().items_center())
            .gap(u(gap))
            .children(all);
        (column, high.max(0.))
    }

    fn in_place(&self, drawn: Div, k: f32, window: &mut Window, cx: &mut App) -> Div {
        let sheet = sideways(self.key("formula"), div().flex_initial().min_w_0(), drawn)
            .fades(self.button.agent.grey(CHAT_WINDOW), FADE * k);
        let sheet = div().flex_initial().min_w_0().flex().child(sheet);
        let button = (div().flex_none().ml(u(LEFT_OF_DRAWN * k)).mr(u(RIGHT * k)))
            .child(self.button(k, window, cx));
        (div().flex().items_center())
            .child(div().flex_1().min_w_0())
            .child(self.arrives("sheet", sheet))
            .child((div().flex_1().flex_shrink_0().flex().justify_end()).child(button))
    }

    fn code_box(
        &self,
        code: AnyElement,
        k: f32,
        centred: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let button = (div().flex_none().ml(u(LEFT * k)).mr(u(RIGHT * k)))
            .when(centred, Styled::self_center)
            .when(!centred, |d| d.self_start().mt(u(TOP * k)))
            .child(self.button(k, window, cx));
        let row = (div().w_full().flex_1().flex().items_center())
            .child(code)
            .child(button);
        (div().relative().flex().flex_col())
            .rounded(u(MD_CODE_RADIUS))
            .bg(color(self.button.agent.grey(CHAT_RAISED)))
            .child(row)
    }

    fn button(&self, k: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let FixButton { fix, agent, .. } = &self.button;
        let (agent, Words { name, label, tip }) = (*agent, words(fix, *agent));
        let waits = *fix == FormulaFix::Fixing;
        let is_note = matches!(fix, FormulaFix::Fixed { .. });
        let letters = label.chars().count() as f32 * TYPE * MONO_ADVANCE;
        let spinner = if waits { TOOL_SPIN + GAP } else { 0. };
        let wide = (letters + spinner + 2. * PAD + 2.) * k;
        let wide = motion::glide(self.key("button"), wide, motion::CHAT_LIFT, window, cx);
        let (ink, line) = match (waits, is_note) {
            (true, _) => (TEXT_SECONDARY, Some(CHAT_LINE)),
            (_, true) => (MSG_ACTION_TEXT, None),
            _ => (TEXT_PROSE, Some(CHAT_METER)),
        };
        let hover = match fix {
            FormulaFix::Fixed {
                as_written: false, ..
            } => MSG_ACTION_HOVER,
            _ => CHAT_CONTROL,
        };
        let group = self.key("group");
        let shown = mono(TYPE * k, ink)
            .debug_selector(move || name.to_owned())
            .line_height(gpui::relative(1.25))
            .whitespace_nowrap()
            .w(u(wide))
            .h(u(HIGH * k))
            .flex_none()
            .overflow_hidden()
            .rounded(u(RADIUS * k))
            .border_1()
            .border_color(line.map_or(gpui::transparent_black(), |g| color(agent.grey(g))))
            .flex()
            .items_center()
            .justify_center()
            .gap(u(GAP * k))
            .children(waits.then(|| tool_spinner(k, agent)))
            .child(label)
            .when(!waits, |d| {
                d.group_hover(group.clone(), move |s| {
                    s.bg(color(agent.grey(hover))).text_color(color(TEXT))
                })
            });
        let shown = match self.changes > 0 && !self.had_button {
            true => {
                let id = self.key(&format!("late{}", self.changes));
                motion::play(shown, id, motion::HINT, Styled::opacity)
            }
            false => shown.into_any_element(),
        };
        let area = (div().id(self.key("press")).group(group).absolute())
            .inset(u(-HIT * k))
            .flex()
            .items_center()
            .justify_center()
            .child(shown);
        let area = match tip {
            None => area,
            Some(tip) => {
                let (on, of) = (self.button.on_click.clone(), self.of.clone());
                (area.cursor_pointer().tooltip(text_tip(tip)))
                    .on_click(move |_, window, cx| on(of.clone(), window, cx))
            }
        };
        (div().relative().w(u(wide)).h(u(HIGH * k)))
            .child(area)
            .into_any_element()
    }
}

fn still(size: f32) -> Div {
    let k = size / TYPE_BODY;
    text(STILL_TYPE * k, TEXT_SECONDARY)
        .debug_selector(|| "formula-still".into())
        .line_height(gpui::relative(STILL_LINE))
        .mt(u(-STILL_UP * k))
        .px(u(size * MD_CODE_PAD_X))
        .pb(u(size * STILL_BELOW))
        .child(STILL)
}
