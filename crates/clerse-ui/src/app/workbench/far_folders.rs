//! Picking a folder of the daemon's machine: the field for a path, with that machine's folders
//! below it (`REMOTE.md` §7, `dir.list`).

use clerse_protocol::Dir;
use clerse_theme::components as ui;
use clerse_theme::icons::{Icon, icon};
use clerse_theme::tokens::{TEXT, TEXT_HINT, TEXT_SECONDARY, TYPE_LABEL, color, u};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};

use super::Workbench;
use crate::chat::live::Live;
use crate::derive::plain_line;
use crate::viewer::far;

const LIST_H: f32 = 320.;

type Then = Box<dyn FnOnce(&mut Live, String)>;

pub(crate) struct FarFolders {
    then: Then,
    shown: Option<Dir>,
    why: Option<String>,
    asked: u64,
}

impl Workbench {
    pub(super) fn pick_far_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Live, String) + 'static,
    ) {
        self.with_live(window, cx, |l| {
            l.model.open_path_field();
            l.dirty = true;
        });
        self.far_folders = Some(FarFolders {
            then: Box::new(then),
            shown: None,
            why: None,
            asked: 0,
        });
        self.list_far_folder(None, cx);
    }

    fn list_far_folder(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        let Some(l) = self.live_ref() else { return };
        let (line, machine) = (l.model.far_line(), l.model.far_machine().cloned());
        let (Some(machine), Some(picks)) = (machine, &mut self.far_folders) else {
            return;
        };
        picks.asked += 1;
        let asked = picks.asked;
        let list = (cx.background_executor())
            .spawn(async move { far::folders(&line, &machine, path).await });
        cx.spawn(async move |this, cx| {
            let listed = list.await;
            this.update(cx, |t, cx| t.far_folder_listed(asked, listed, cx))
                .ok();
        })
        .detach();
    }

    fn far_folder_listed(
        &mut self,
        asked: u64,
        listed: Result<Dir, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(picks) = self.far_folders.as_mut().filter(|p| p.asked == asked) else {
            return;
        };
        match listed {
            Ok(dir) => {
                let path = dir.path.clone();
                (picks.shown, picks.why) = (Some(dir), None);
                self.path_input.update(cx, |i, cx| {
                    i.set_text(path);
                    cx.notify();
                });
            }
            Err(why) => picks.why = Some(why),
        }
        cx.notify();
    }

    pub(super) fn far_folder_picked(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let path = path.trim().to_owned();
        let Some(picks) = self.far_folders.take_if(|_| !path.is_empty()) else {
            return false;
        };
        self.with_live(window, cx, |l| {
            l.model.close_path_field();
            (picks.then)(l, path);
            l.dirty = true;
        });
        true
    }

    pub(super) fn far_folder_rows(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picks = self.far_folders.as_ref()?;
        let row = |name: String, path: String, cx: &mut Context<Self>| {
            let label = plain_line(&name);
            ui::hit(SharedString::from(format!("far-folder {name}")))
                .debug_selector(move || format!("far-folder-{name}"))
                .h(u(32.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(10.))
                .child(icon(Icon::FolderClosed, u(13.), color(TEXT_SECONDARY)))
                .child(ui::text(TYPE_LABEL, TEXT).truncate().child(label))
                .on_click(cx.listener(move |t, _, _, cx| t.list_far_folder(Some(path.clone()), cx)))
                .into_any_element()
        };
        let says = |why: String| {
            (ui::text(TYPE_LABEL, TEXT_HINT)
                .px(u(10.))
                .py(u(7.))
                .child(why))
            .into_any_element()
        };
        let mut rows: Vec<_> = picks.why.iter().map(|why| says(plain_line(why))).collect();
        if let Some(dir) = &picks.shown {
            let up = dir.parent.clone();
            rows.extend(up.map(|up| row("..".into(), up, cx)));
            for entry in dir.entries.iter().filter(|e| e.is_dir) {
                let path = format!("{}/{}", dir.path.trim_end_matches('/'), entry.name);
                rows.push(row(entry.name.clone(), path, cx));
            }
            let not_all = "Not everything in this folder is listed: type the path.";
            rows.extend(dir.truncated.then(|| says(not_all.into())));
        }
        let list = div()
            .id("far-folders")
            .max_h(u(LIST_H))
            .overflow_y_scroll()
            .p(u(6.))
            .flex()
            .flex_col()
            .children(rows);
        Some(list.into_any_element())
    }
}
