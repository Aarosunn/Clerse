//! The parts of the window that stand still while the canvas moves or a reply streams: the rail,
//! the crumb, the bottom bar, the minimap's header, the "sample data" tag.
//!
//! gpui renders the workbench in every frame, whatever changed. Each part is therefore a view of
//! its own whose paint is kept. It is made from what it shows and from nothing else: `draw` gets
//! no more than that and a handle for its clicks, so a part cannot go stale by reading something
//! nobody compared.

use gpui::{
    AnyElement, AnyView, App, Context, Entity, IntoElement, Render, StyleRefinement, WeakEntity,
    Window, div, prelude::*,
};

use super::{Workbench, chrome};
use clerse_theme::components::Percent;

/// Draws a part from what it shows; clicks go to the workbench.
type Draw<S> = fn(&S, &WeakEntity<Workbench>, &mut Window, &mut App) -> AnyElement;

struct Part<S> {
    shows: S,
    draw: Draw<S>,
    workbench: WeakEntity<Workbench>,
}

impl<S: 'static> Render for Part<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The box: a view's own top element stands at its corner, whatever `left` and `top` it has.
        (div().size_full()).child((self.draw)(&self.shows, &self.workbench, window, cx))
    }
}

/// Where a part is kept from frame to frame.
pub(crate) struct Slot<S>(Option<Entity<Part<S>>>);

impl<S> Default for Slot<S> {
    fn default() -> Self {
        Slot(None)
    }
}

impl<S: PartialEq + 'static> Slot<S> {
    /// The part over the whole window, drawn again only if it `shows` something else than before.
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
    /// What the bottom bar reads its number from.
    pub(crate) percent: Percent,
}
