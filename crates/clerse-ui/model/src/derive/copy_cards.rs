use super::copies::Named;
use super::*;
use crate::canvas::changes::CopyChanges;
use crate::state::copy_cards::{CopyCard, CopyStands, HeldBack, Note, copy_shown_in};
use clerse_protocol::{CopyDoing, CopyMerged};
use clerse_theme::components::{CopyFoot, CopySays, Who, WhyNot};

const GONE: &str = "This copy is not there any more.";
const GONE_UNSEEN: &str = "The connection was lost, and the copy is gone now. \
                           Look in your project whether its changes are there.";
const STILL_THERE: &str = "The connection was lost. Nothing was added yet.";
const ADDED_UNSEEN: &str = "The connection was lost, but the changes are in your project. \
                            The copy is still there.";
const NEWER: &str = "New changes came in. Look again, then add them.";
const CHANGED: &str = "Something changed since you looked. \
                       Nothing was added: look again, then add it.";
const UNKNOWN: &str = "Nothing was added. Nobody can say whether everything is committed.";
const KEPT: &str = "The copy is still there";
const NOT_DELETED: &str = "Deleting the copy failed";

fn why_not(held: HeldBack, named: &Named) -> WhyNot {
    let says = match held {
        HeldBack::Works(chat) => {
            return WhyNot::WorksHere(match named.who(chat.node_id) {
                Some(Who::Chat { name, .. }) => name.clone(),
                _ => "a chat".into(),
            });
        }
        HeldBack::Uncommitted => "uncommitted changes",
        HeldBack::Nothing => "nothing to add yet",
        HeldBack::AddedAlready => ADDED_UNSEEN,
        HeldBack::Doing(CopyDoing::Merge) => "a merge is not finished there",
        HeldBack::Doing(CopyDoing::Rebase) => "a rebase is not finished there",
        HeldBack::Doing(CopyDoing::Unknown) => "git is not finished there",
        HeldBack::NotConnected => "not connected",
        HeldBack::Reading => "reading its changes",
        HeldBack::NotRead(why) => return WhyNot::Says(plain_line(why).into()),
    };
    WhyNot::Says(says.into())
}

fn deletes(card: &CopyCard) -> CopySays {
    let shown = card.shown.as_ref();
    CopySays::Deletes {
        ignored: shown.map_or_else(|| [].into(), |shown| shown.ignored.clone()),
        all_known: shown.is_none_or(|shown| shown.all_ignored_known),
    }
}

fn says_of_note(card: &CopyCard, note: &Note) -> CopySays {
    let shown = card.shown.as_ref();
    match note {
        Note::Newer => CopySays::Words(NEWER.into()),
        Note::Changed => CopySays::Words(CHANGED.into()),
        Note::UnknownIfCommitted => CopySays::Words(UNKNOWN.into()),
        Note::NotRead(why) => CopySays::Words(
            format!(
                "Nothing was added. The copy could not be read: {}",
                plain_line(why)
            )
            .into(),
        ),
        Note::Refused(why) | Note::Outdated(why) => CopySays::Words(plain_line(why).into()),
        Note::Lost { .. } | Note::LostBefore => CopySays::Words(STILL_THERE.into()),
        Note::ChangedOnBothSides(files) => {
            let all = shown.map_or(&[][..], |shown| &shown.files.files);
            let named = |at: &usize| Some((*at, all.get(*at)?.path.clone()));
            CopySays::ChangedOnBothSides(files.iter().filter_map(named).collect())
        }
    }
}

fn says(card: &CopyCard) -> Vec<CopySays> {
    let note = card.note.as_ref().map(|note| says_of_note(card, note));
    note.into_iter().chain([deletes(card)]).collect()
}

fn foot(card: &CopyCard, stands: CopyStands, is_there: bool, named: &Named) -> CopyFoot {
    match stands {
        CopyStands::Merging => CopyFoot::Adding,
        CopyStands::Merged(CopyMerged { kept, .. }) => CopyFoot::Added {
            into: card.into.clone().map(Into::into),
            kept: kept.as_deref().map(|why| {
                let what = if is_there { KEPT } else { NOT_DELETED };
                format!("{what}: {}", plain_line(why)).into()
            }),
        },
        CopyStands::Gone => CopyFoot::Gone(match card.note {
            Some(Note::Lost { .. }) => GONE_UNSEEN.into(),
            _ => GONE.into(),
        }),
        CopyStands::HeldBack(why) => {
            CopyFoot::Off(why.into_iter().map(|held| why_not(held, named)).collect())
        }
        CopyStands::LooksAgain => CopyFoot::LooksAgain(says(card)),
        CopyStands::Ready => CopyFoot::Ready(says(card)),
    }
}

pub(super) fn fill(model: &Model, d: &mut Derived) {
    let cards: HashMap<WinId, &str> = (model.views.iter())
        .filter_map(|v| Some((viewer::view_win(v.id), copy_shown_in(&v.item)?)))
        .collect();
    if cards.is_empty() {
        return;
    }
    let named = Named::of(model, &d.scene.windows);
    for w in &mut d.scene.windows {
        let Some(path) = cards.get(&w.id) else {
            continue;
        };
        let Some(card) = model.copy_card(path) else {
            continue;
        };
        let is_there = model.copies().any(|copy| copy.path == *path);
        let changes = CopyChanges {
            files: card.shown.as_ref().map(|shown| shown.files.clone()),
            uncommitted: card.uncommitted,
            into: card.into.clone().map(Into::into),
            foot: foot(card, model.copy_stands(path), is_there, &named),
        };
        w.meta = (changes.count().filter(|n| *n > 0)).map(|n| match n {
            1 => "1 file".into(),
            n => format!("{n} files"),
        });
        w.body = Body::Copy(changes);
    }
}
