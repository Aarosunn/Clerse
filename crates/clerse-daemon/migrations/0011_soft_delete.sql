-- Soft delete (V010-SPEC 3): a deleted btw or branch is hidden, restorable, purged later
-- (`Store::purge_deleted`). On nodes only the branch's first node is stamped; its subtree is hidden
-- with it. Chats keep their own trash (`state` in the root's content_json, migration 0006).
ALTER TABLE asides ADD COLUMN deleted_at INTEGER NULL;
ALTER TABLE nodes  ADD COLUMN deleted_at INTEGER NULL;
