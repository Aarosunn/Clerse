-- The user node whose turn took a btw branch's deny note (`deny_note` 2, migration 0022). The note
-- is owed again once that node is deleted or gone: the next turn on the btw reply resumes the same
-- transcript, denials included. NULL on notes taken before this column: they stay taken.
ALTER TABLE asides ADD COLUMN deny_note_node INTEGER NULL;
