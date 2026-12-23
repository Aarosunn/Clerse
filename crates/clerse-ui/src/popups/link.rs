use clerse_theme::components::{self as ui, RingHandler};
use gpui::{
    Context, IntoElement, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Subscription,
};
use std::rc::Rc;
use url::Url;

use crate::app::workbench::Workbench;
use crate::canvas::drag::MOVE_SLOP;

#[derive(Default)]
pub(crate) struct LinkPopup {
    press: Option<Press>,
    open: Option<Open>,
}

struct Press {
    at: Point<Pixels>,
    address: Option<SharedString>,
}

struct Open {
    at: Point<Pixels>,
    address: SharedString,
    _keys: Subscription,
}

fn moved(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let d = to - from;
    f32::from(d.x).hypot(f32::from(d.y)) >= MOVE_SLOP
}

impl LinkPopup {
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(crate) fn is_pressed(&self) -> bool {
        (self.press.as_ref()).is_some_and(|p| p.address.is_some())
    }

    pub(crate) fn press_begins(&mut self, e: &MouseDownEvent) {
        self.press = (e.button == MouseButton::Left).then_some(Press {
            at: e.position,
            address: None,
        });
    }

    pub(crate) fn press_moves(&mut self, to: Point<Pixels>) {
        self.press.take_if(|p| moved(p.at, to));
    }
}

fn opens(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        let scheme = url.scheme();
        let line_of_file =
            scheme.contains('.') && url.path().starts_with(|c: char| c.is_ascii_digit());
        let drive = scheme.len() == 1;
        !line_of_file && !drive
    })
}

fn spelled_out(address: &str) -> String {
    let hides = |c: char| {
        c.is_control()
            || (c.is_whitespace() && c != ' ')
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
                | '\u{e0000}'..='\u{e007f}')
    };
    let mut out = String::with_capacity(address.len());
    for c in address.chars() {
        match hides(c) {
            true => out.extend(c.escape_unicode()),
            false => out.push(c),
        }
    }
    out
}

fn host_read_otherwise(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let read = url.host_str()?;
    let written = address.split_once("://").and_then(|(_, rest)| {
        let host = rest.split(['/', '\\', '?', '#']).next()?;
        host.rsplit('@').next()
    });
    let same = written.is_some_and(|w| w.to_ascii_lowercase().starts_with(read));
    (!same).then(|| read.to_string())
}

impl Workbench {
    pub(crate) fn hear_link_presses(cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        cx.set_global(ui::OnLinkPress(Rc::new(move |address, cx| {
            this.update(cx, |t, _| {
                if let Some(press) = &mut t.link.press {
                    press.address = Some(address);
                }
            })
            .ok();
        })));
    }

    pub(crate) fn link_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.link.press_moves(at);
        let Some(address) = self.link.press.take().and_then(|p| p.address) else {
            return;
        };
        let this = cx.entity().downgrade();
        let keys = cx.intercept_keystrokes(move |e, _, cx| {
            cx.stop_propagation();
            if e.keystroke.key == "escape" {
                this.update(cx, super::super::app::workbench::Workbench::close_link)
                    .ok();
            }
        });
        self.link.open = Some(Open {
            at,
            address,
            _keys: keys,
        });
        cx.notify();
    }

    pub(crate) fn close_link(&mut self, cx: &mut Context<Self>) {
        if self.link.open.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn link_card(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let Open { at, address, .. } = self.link.open.as_ref()?;
        let this = cx.entity().downgrade();
        let act = |f: fn(&str, &mut gpui::App)| -> RingHandler {
            let (this, address) = (this.clone(), address.clone());
            Rc::new(move |_, cx| {
                f(&address, cx);
                this.update(cx, super::super::app::workbench::Workbench::close_link)
                    .ok();
            })
        };
        Some(ui::LinkCard {
            at: *at,
            panel: ui::LinkPanel {
                address: spelled_out(address).into(),
                host: host_read_otherwise(address).map(Into::into),
                on_open: opens(address).then(|| act(|address, cx| cx.open_url(address))),
                on_copy: act(|address, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(address.into()));
                }),
            },
            on_dismiss: act(|_, _| {}),
        })
    }
}

#[cfg(test)]
mod tests;
