use crate::terminal::{KeptOutput, ShownOutput, TerminalCardView};
use clerse_theme::components::TerminalSize;
use clerse_theme::tokens::{CANVAS, color, u};
use gpui::{Context, Entity, Window, div, prelude::*};

const NAME: &str = "terminal-card";
const SIZE: (f32, f32) = (640., 420.);
const RECORDED_AT: TerminalSize = TerminalSize {
    columns: 77,
    rows: 16,
};
pub const RECORDED: &str = concat!(
    "\x1b]133;A\x07\x1b[34m~/clerse\x1b[m \x1b[33mmain\x1b[m \x1b[90m$ \x1b[m",
    "\x1b]133;B\x07git status\r\n\x1b]133;C\x07",
    "On branch main\r\n",
    "Your branch is up to date with 'origin/main'.\r\n",
    "\r\n",
    "Changes not staged for commit:\r\n",
    "  (use \"git add <file>...\" to update what will be committed)\r\n",
    "\t\x1b[31mmodified:   crates/clerse-daemon/src/permissions.rs\x1b[m\r\n",
    "\t\x1b[31mmodified:   crates/clerse-daemon/tests/timeouts.rs\x1b[m\r\n",
    "\r\n",
    "Untracked files:\r\n",
    "  (use \"git add <file>...\" to include in what will be committed)\r\n",
    "\t\x1b[31mdocs/tool-timeouts.md\x1b[m\r\n",
    "\r\n",
    "no changes added to commit (use \"git add\" and/or \"git commit -a\")\r\n",
    "\x1b]133;D;0\x07",
    "\x1b]133;A\x07\x1b[34m~/clerse\x1b[m \x1b[33mmain\x1b[m \x1b[90m$ \x1b[m\x1b]133;B\x07",
);

pub fn shows(name: &str) -> bool {
    name == NAME
}

pub struct OneCard(Entity<TerminalCardView>);

impl OneCard {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shown = [ShownOutput {
            size: RECORDED_AT,
            bytes: RECORDED.as_bytes(),
        }];
        let kept = KeptOutput {
            start_after_a_cut: None,
            shown: &shown,
        };
        OneCard(cx.new(|cx| TerminalCardView::new(1, "zsh", SIZE, &kept, window, cx)))
    }
}

impl Render for OneCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let card = div().absolute().left(u(60.)).top(u(40.));
        div()
            .size_full()
            .bg(color(CANVAS))
            .child(card.child(self.0.clone()))
    }
}
