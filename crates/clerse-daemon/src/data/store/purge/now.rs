use super::super::clear::{window_head, window_ids};
use super::super::views::count_new_items;
use super::super::wipe::{Leaves, Moved, branches_of};
use super::super::{DbResult, Store, old_words, to_json};
use super::{Chats, SessionsOfTheChat, ToErase, messages_sql};
use clerse_protocol::NodeId;
use rusqlite::params;
use std::collections::HashSet;

const THE_CHAT_BEFORE_ITS_WIPE: Chats = Chats {
    heads: "id = ?1",
    wiped_apart: "SELECT chat_id FROM wipes WHERE chat_id <> ?1
                  UNION ALL SELECT value FROM json_each(?2)",
};

impl Store {
    pub(crate) fn wipe_now(
        &self,
        asked: Leaves,
        node: NodeId,
        at: i64,
    ) -> DbResult<Option<(Moved, SessionsOfTheChat)>> {
        let mut view_changes = self.view_changes();
        let mut wiped = self.wiped_asides();
        let mut db = self.db();
        self.save_late(&db);
        let tx = db.transaction()?;
        let Some(hidden) = self.wipe_in(&tx, asked, node, at)? else {
            return Ok(None);
        };
        let mut moved = hidden.moved;
        let to_erase = ToErase {
            chat: moved.wipe.chat,
            lists_sessions_at: Some(at),
        };
        let gone = self.erase_in(&tx, to_erase)?;
        moved.done_on(&tx)?;
        tx.commit()?;
        self.forget_unsaved(&gone.nodes, &gone.asides);
        wiped.extend(gone.asides);
        let mut rewritten = [hidden.rewritten_cards, gone.rewritten_cards].concat();
        rewritten.sort_unstable();
        rewritten.dedup();
        count_new_items(&mut view_changes, &rewritten);
        moved.cards.extend(&rewritten);
        moved.new_items = rewritten;
        moved.inboxes = gone.inboxes;
        Ok(Some((moved, gone.sessions)))
    }

    pub(crate) fn erased_with(&self, node: NodeId) -> DbResult<HashSet<NodeId>> {
        let db = self.db();
        let Some(chat) = window_head(&db, node)? else {
            return Ok(HashSet::new());
        };
        let branches = branches_of(&db, &window_ids(&db, chat)?)?;
        let all = format!(
            "{} SELECT id FROM sub",
            messages_sql(THE_CHAT_BEFORE_ITS_WIPE)
        );
        let mut all = db.prepare(&all)?;
        let all = all.query_map(params![chat, to_json(&branches)], |r| r.get(0))?;
        all.collect()
    }

    pub(crate) fn old_words_are_gone(&self) -> DbResult<bool> {
        old_words::are_gone(&self.db())
    }
}
