use super::*;
use crate::icons::{ANTIGRAVITY_COLOUR_PATH, CODEX_COLOUR_PATH, Icon, icon};
use crate::motion;
use gpui::{
    AnyElement, Background, ImageSource, InteractiveElement, IntoElement, ParentElement, Resource,
    StatefulInteractiveElement, img, linear_color_stop, linear_gradient,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentLook {
    #[default]
    Claude,
    Codex,
    Antigravity,
    Other,
}

impl AgentLook {
    pub const ALL: [AgentLook; 4] = [
        AgentLook::Claude,
        AgentLook::Codex,
        AgentLook::Antigravity,
        AgentLook::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AgentLook::Claude => "Claude Code",
            AgentLook::Codex => "Codex",
            AgentLook::Antigravity => "Antigravity",
            AgentLook::Other => "another agent",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            AgentLook::Claude => Icon::AgentClaude,
            AgentLook::Codex => Icon::AgentCodex,
            AgentLook::Antigravity => Icon::AgentAntigravity,
            AgentLook::Other => Icon::SquareTerminal,
        }
    }

    pub fn colour_icon(self) -> AnyElement {
        const SIZE: f32 = 15.;
        let coloured = |path: &'static str| {
            img(ImageSource::Resource(Resource::Embedded(path.into())))
                .size(u(SIZE))
                .flex_none()
                .into_any_element()
        };
        match self {
            AgentLook::Claude => icon(self.icon(), u(SIZE), color(CLAUDE_BRAND)).into_any_element(),
            AgentLook::Codex => coloured(CODEX_COLOUR_PATH),
            AgentLook::Antigravity => coloured(ANTIGRAVITY_COLOUR_PATH),
            AgentLook::Other => icon(self.icon(), u(SIZE), color(TEXT_HINT)).into_any_element(),
        }
    }

    pub fn colours(self) -> AgentColours {
        match self {
            AgentLook::Codex => CODEX_COLOURS,
            AgentLook::Antigravity => ANTIGRAVITY_COLOURS,
            AgentLook::Claude | AgentLook::Other => CLAUDE_COLOURS,
        }
    }

    pub fn grey(self, grey: Grey) -> u32 {
        match self {
            AgentLook::Codex => grey.codex,
            AgentLook::Antigravity => grey.antigravity,
            AgentLook::Claude | AgentLook::Other => grey.claude,
        }
    }

    fn bar_stops(self) -> &'static [(f32, u32)] {
        match self {
            AgentLook::Claude => &[(0., ACCENT_OUTLINE), (1., ACCENT_OUTLINE)],
            AgentLook::Codex => &[(0., CODEX_FROM), (1., CODEX_TO)],
            AgentLook::Antigravity => &[
                (0., ANTIGRAVITY_BLUE),
                (0.4, ANTIGRAVITY_GREEN),
                (0.7, ANTIGRAVITY_YELLOW),
                (1., ANTIGRAVITY_RED),
            ],
            AgentLook::Other => &[(0., TEXT_HINT), (1., TEXT_HINT)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BarPiece {
    w: f32,
    from: u32,
    to: u32,
    to_at: f32,
    last: bool,
}

impl BarPiece {
    fn paint(&self) -> Background {
        linear_gradient(
            90.,
            linear_color_stop(color(self.from), 0.),
            linear_color_stop(color(self.to), self.to_at),
        )
    }
}

/// The colours span the whole bar and the fill cuts them. gpui's gradient takes two: a piece per pair.
fn bar_pieces(stops: &[(f32, u32)], fill_w: f32) -> impl Iterator<Item = BarPiece> + '_ {
    stops
        .windows(2)
        .map(|s| (s[0].0 * USAGE_BAR_W, s[1].0 * USAGE_BAR_W, s[0].1, s[1].1))
        .take_while(move |&(start, ..)| start < fill_w)
        .map(move |(start, end, from, to)| {
            let w = end.min(fill_w) - start;
            BarPiece {
                w,
                from,
                to,
                to_at: (end - start) / w,
                last: fill_w <= end,
            }
        })
}

pub fn usage_bar(look: AgentLook, percent: u8) -> Div {
    let fill_w = USAGE_BAR_W * f32::from(percent.min(100)) / 100.;
    div()
        .w(u(USAGE_BAR_W))
        .h(u(USAGE_BAR_H))
        .flex_none()
        .flex()
        .rounded(u(USAGE_BAR_RADIUS))
        .bg(color(STATUS_RULE))
        .overflow_hidden()
        .children(
            bar_pieces(look.bar_stops(), fill_w)
                .enumerate()
                .map(|(i, p)| {
                    let mut d = div().w(u(p.w)).h_full().flex_none().bg(p.paint());
                    if i == 0 {
                        d = d.rounded_l(u(USAGE_BAR_RADIUS));
                    }
                    if p.last {
                        d = d.rounded_r(u(USAGE_BAR_RADIUS));
                    }
                    d
                }),
        )
}

pub fn agents_pill(others: Vec<AgentLook>) -> AnyElement {
    let (n, names) = (others.len() as f32, others.iter().map(|a| a.name()));
    let tip = format!("Also used here: {}", names.collect::<Vec<_>>().join(", "));
    let w = n * AGENTS_PILL_MARK + (n - 1.) * AGENTS_PILL_GAP + 2. * AGENTS_PILL_PAD_X;
    let h = AGENTS_PILL_MARK + 2. * AGENTS_PILL_PAD_Y;
    let pill = motion::play(div(), "agents-pill-pop", motion::ROW_CHIP, move |d, t| {
        let k = motion::ROW_CHIP_SCALE + (1. - motion::ROW_CHIP_SCALE) * t;
        d.absolute()
            .left(u(w * (1. - k) / 2. - motion::ROW_CHIP_SLIDE * (1. - t)))
            .top(u(h * (1. - k) / 2.))
            .w(u(w * k))
            .h(u(h * k))
            .flex()
            .items_center()
            .justify_center()
            .gap(u(AGENTS_PILL_GAP * k))
            .rounded_full()
            .bg(color_a(PILL_DARK_A))
            .opacity(t)
            .children(others.iter().map(|a| {
                icon(
                    a.icon(),
                    u(AGENTS_PILL_MARK * k),
                    color(AGENT_MARK_ON_ACCENT),
                )
            }))
    });
    div()
        .id("agents-pill")
        .debug_selector(|| "agents-pill".into())
        .relative()
        .flex_none()
        .ml(u(AGENTS_PILL_LEFT))
        .w(u(w))
        .h(u(h))
        .tooltip(text_tip(tip))
        .child(pill)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shorter_fill_cuts_the_bars_colours_and_does_not_squeeze_them() {
        let pieces = |look: AgentLook, percent: f32| -> Vec<BarPiece> {
            bar_pieces(look.bar_stops(), USAGE_BAR_W * percent).collect()
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        let codex = pieces(AgentLook::Codex, 0.5);
        assert_eq!(codex.len(), 1);
        assert!(near(codex[0].w, 80.) && near(codex[0].to_at, 2.) && codex[0].last);
        let full = pieces(AgentLook::Antigravity, 1.);
        let widths: Vec<f32> = full.iter().map(|p| p.w).collect();
        assert_eq!(full.len(), 3);
        assert!(near(widths[0], 64.) && near(widths[1], 48.) && near(widths[2], 48.));
        assert!(full.iter().all(|p| near(p.to_at, 1.)));
        let ends = |ps: &[BarPiece]| ps.iter().map(|p| p.last).collect::<Vec<_>>();
        assert_eq!(ends(&full), [false, false, true]);
        let half = pieces(AgentLook::Antigravity, 0.55);
        assert_eq!(ends(&half), [false, true]);
        assert!(near(half[1].w, 24.) && near(half[1].to_at, 2.));
        assert_eq!((half[1].from, half[1].to), (full[1].from, full[1].to));
        assert!(pieces(AgentLook::Claude, 0.).is_empty());
    }
}
