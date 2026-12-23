-- The note that the user said no in a side question, owed to the next message of the branch made
-- of it. A row: owed; with `taken_by`: sent with that message, owed again if it is deleted.
-- It replaces `asides.deny_note` (0 | 1 owed | 2 taken) and `asides.deny_note_node`.

CREATE TABLE deny_notes (
    aside_id INTEGER PRIMARY KEY REFERENCES asides(id),
    taken_by INTEGER NULL REFERENCES nodes(id) -- the user node that took it
);

INSERT INTO deny_notes (aside_id, taken_by)
    SELECT id, CASE deny_note WHEN 2 THEN deny_note_node END FROM asides WHERE deny_note IN (1, 2);

ALTER TABLE asides DROP COLUMN deny_note_node;
ALTER TABLE asides DROP COLUMN deny_note;
