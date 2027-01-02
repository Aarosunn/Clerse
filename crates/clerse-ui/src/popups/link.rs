use clerse_theme::components::{self as ui, RingHandler};
use gpui::{Context, Pixels, Point, SharedString};
use std::rc::Rc;
use url::Url;

use super::words::Words;
use crate::app::workbench::Workbench;

fn opens(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        let scheme = url.scheme();
        let line_of_file =
            scheme.contains('.') && url.path().starts_with(|c: char| c.is_ascii_digit());
        let drive = scheme.len() == 1;
        !line_of_file && !drive
    })
}

fn opens_from_elsewhere(address: &str) -> bool {
    let is_shown_there = |url: Url| matches!(url.scheme(), "http" | "https" | "mailto");
    Url::parse(address).is_ok_and(is_shown_there)
}

fn names_a_file(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| url.scheme() == "file")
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
            this.update(cx, |t, _| t.words.press_is_on(Words::Link(address)))
                .ok();
        })));
    }

    pub(super) fn link_card(
        &self,
        at: Point<Pixels>,
        address: &SharedString,
        cx: &mut Context<Self>,
    ) -> ui::LinkCard {
        let this = cx.entity().downgrade();
        let act = |f: fn(&str, &mut gpui::App)| -> RingHandler {
            let (this, address) = (this.clone(), address.clone());
            Rc::new(move |_, cx| {
                f(&address, cx);
                this.update(cx, Workbench::close_words).ok();
            })
        };
        let far = (self.live_ref()).filter(|live| !live.model.is_of_this_machine());
        let is_from_here = far.is_none();
        let is_elsewhere = far.filter(|_| names_a_file(address));
        let may_open = opens(address) && (is_from_here || opens_from_elsewhere(address));
        ui::LinkCard {
            at,
            panel: ui::LinkPanel {
                address: spelled_out(address).into(),
                host: host_read_otherwise(address).map(Into::into),
                not_opened: is_elsewhere.map(|live| live.model.file_is_elsewhere().into()),
                on_open: may_open.then(|| act(|address, cx| cx.open_url(address))),
                on_copy: act(|address, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(address.into()));
                }),
            },
            on_dismiss: act(|_, _| {}),
        }
    }
}

#[cfg(test)]
mod tests;
