//! gpui renders the workbench in every frame: what stands still is a cached view of its own, drawn
//! from what it shows and nothing else.

use gpui::{
    AnyElement, AnyView, App, Context, Entity, IntoElement, Render, StyleRefinement, WeakEntity,
    Window, div, prelude::*,
};

use super::{Workbench, chrome};
use clerse_theme::components::{Percent, RailPopupAt};

type Draw<S> = fn(&S, &WeakEntity<Workbench>, &mut Window, &mut App) -> AnyElement;

struct Part<S> {
    shows: S,
    draw: Draw<S>,
    workbench: WeakEntity<Workbench>,
}

impl<S: 'static> Render for Part<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // gpui: a view's own top element stands at its corner, whatever `left` and `top` it has.
        (div().size_full()).child((self.draw)(&self.shows, &self.workbench, window, cx))
    }
}

pub(crate) struct Slot<S>(Option<Entity<Part<S>>>);

impl<S> Default for Slot<S> {
    fn default() -> Self {
        Slot(None)
    }
}

impl<S: PartialEq + 'static> Slot<S> {
    pub(crate) fn show(
        &mut self,
        shows: S,
        draw: Draw<S>,
        cx: &mut Context<Workbench>,
    ) -> AnyElement {
        let part = match &self.0 {
            Some(part) => {
                part.update(cx, |part, cx| {
                    if part.shows != shows {
                        part.shows = shows;
                        cx.notify();
                    }
                });
                part.clone()
            }
            None => {
                let workbench = cx.entity().downgrade();
                let part = cx.new(|_| Part {
                    shows,
                    draw,
                    workbench,
                });
                self.0.insert(part).clone()
            }
        };
        AnyView::from(part)
            .cached(StyleRefinement::default().absolute().size_full())
            .into_any_element()
    }
}

#[derive(Default)]
pub(crate) struct Parts {
    pub(crate) rail: Slot<chrome::RailShows>,
    pub(crate) crumb: Slot<chrome::CrumbShows>,
    pub(crate) bar: Slot<chrome::BarShows>,
    pub(crate) map_head: Slot<chrome::MapHeadShows>,
    pub(crate) sample: Slot<()>,
    pub(crate) percent: Percent,
    pub(crate) rail_popup: RailPopupAt,
}
