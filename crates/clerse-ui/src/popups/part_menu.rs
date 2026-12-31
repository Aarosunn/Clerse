use clerse_theme::components as ui;
use clerse_theme::tokens::u;
use gpui::{Context, Div, ParentElement, Pixels, Point, Styled, div};

use crate::app::workbench::Workbench;
use crate::canvas::paint::shown_agent;
use crate::canvas::scene::WinId;
use crate::chat::items::CommandPart;

const UNDER_THE_POINTER: f32 = 12.;

impl Workbench {
    pub(super) fn part_menu(
        &self,
        at: Point<Pixels>,
        win: WinId,
        part: &CommandPart,
        cx: &mut Context<Self>,
    ) -> Div {
        let (pick, shut) = (cx.entity().downgrade(), cx.entity().downgrade());
        let part = part.clone();
        let anchor = div().h(u(UNDER_THE_POINTER));
        let menu = ui::popover(
            "part-menu",
            anchor,
            vec![ui::popover_row("Ask about this")],
            None,
        )
        .below()
        .clear_of_answers(at)
        .agent(shown_agent(&self.windows, win, cx))
        .on_pick(move |_, window, cx| {
            pick.update(cx, |t, cx| {
                t.close_words(cx);
                t.ask_about_part(win, &part, window, cx);
            })
            .ok();
        })
        .on_dismiss(move |_, cx| {
            shut.update(cx, Self::close_words).ok();
        });
        div().absolute().left(at.x).top(at.y).child(menu)
    }
}
