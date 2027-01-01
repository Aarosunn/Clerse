use super::card::EditRows;
use super::*;
use crate::canvas::changes::{ChangedFiles, CopyChanges};
use crate::canvas::scene::CodeLang;
use clerse_theme::motion;
use ui::{CopyFootHit, FileHead, FilesView};

const LIT_MS: f64 = 1100.;
const LIT_HOLDS: f64 = 0.35;

struct Files(ChangedFiles);

impl ui::ChangedFiles for Files {
    type Lines = EditRows;

    fn count(&self) -> usize {
        self.0.files.len()
    }
    fn same(&self, was: &Self) -> bool {
        self.0 == was.0
    }
    fn head(&self, file: usize) -> FileHead {
        let f = &self.0.files[file];
        FileHead {
            path: f.path.clone(),
            new_file: f.new_file,
            added: f.added,
            removed: f.removed,
        }
    }
    fn lines(&self, file: usize) -> EditRows {
        let f = &self.0.files[file];
        EditRows {
            rows: f.rows.clone(),
            places: None,
            lang: CodeLang::of_path(&f.path),
        }
    }
    fn one_sided(&self, file: usize) -> bool {
        self.0.files[file].rows.one_sided()
    }
    fn left_out(&self) -> usize {
        self.0.left_out
    }
}

fn files_of(body: &Body) -> Option<&ChangedFiles> {
    match body {
        Body::Copy(CopyChanges { files, .. }) => files.as_ref(),
        _ => None,
    }
}

fn light(ms: f64) -> f32 {
    let fades = (ms / LIT_MS - LIT_HOLDS) / (1. - LIT_HOLDS);
    (1. - fades).clamp(0., 1.) as f32
}

impl ThreadWindow {
    pub(super) fn note_new_changes(&mut self, new: &Win) {
        let (was, now) = (files_of(&self.win.body), files_of(&new.body));
        if let (Some(was), Some(now)) = (was, now)
            && was != now
        {
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.new_changes = Some(clerse_theme::components::now_ms());
        }
    }

    pub(super) fn changes_move(&self) -> bool {
        let now = clerse_theme::components::now_ms();
        let runs = |since: Option<f64>, ms: f64| since.is_some_and(|at| now - at < ms);
        let moves = runs(self.new_changes, motion::CARD_SWAP.total_ms() as f64);
        !motion::disabled() && (moves || runs(self.file_lit, LIT_MS))
    }

    fn show_file(&mut self, file: usize, cx: &mut Context<Self>) {
        self.stops.to(file);
        self.file_lit = Some(clerse_theme::components::now_ms());
        cx.notify();
    }

    pub(super) fn copy_body(&self, copy: &CopyChanges) -> AnyElement {
        let id = self.win.id;
        let now = clerse_theme::components::now_ms();
        let moves = !motion::disabled();
        let empty = match (copy.uncommitted, &copy.files) {
            (_, None) => "",
            (true, _) => "Nothing is committed yet",
            (false, _) => "No changes yet",
        };
        let changes = match copy.files.as_ref().filter(|f| !f.files.is_empty()) {
            None => ui::text(TYPE_LABEL, TEXT_PLACEHOLDER)
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .child(empty)
                .into_any_element(),
            Some(files) => FilesView {
                id: ("scroll", id as usize).into(),
                scroll: self.scroll.clone(),
                files: Files(files.clone()),
                beside: self.win.rect.w >= VIEW_DIFF_STACK_W,
                stops: self.stops.clone(),
                moved: self.redraws(),
                lit: (self.file_lit.filter(|_| moves)).map_or(0., |at| light(now - at)),
                here: (self.new_changes.filter(|_| moves))
                    .map_or(1., |at| motion::CARD_SWAP.at((now - at) as f32)),
            }
            .into_any_element(),
        };
        let (on, me) = (self.on_event.clone(), self.me.clone());
        let hit = move |hit, window: &mut Window, cx: &mut App| match hit {
            CopyFootHit::Add => on(WinEvent::AddCopy(id), window, cx),
            CopyFootHit::File(file) => {
                if let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade) {
                    me.update(cx, |t, cx| t.show_file(file, cx));
                }
            }
        };
        let foot = (copy.files.is_some() || copy.foot != ui::CopyFoot::Off(vec![])).then(|| {
            let foot = copy.foot.clone();
            ui::copy_foot(
                ("copy-foot", id as usize),
                foot,
                copy.into.clone(),
                Rc::new(hit),
            )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(changes)
            .children(foot)
            .into_any_element()
    }
}
