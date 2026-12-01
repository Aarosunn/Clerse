-- Linked View -> context (V010-SPEC 4): an attachment the daemon added for a linked View names it.
-- What a chain last sent for a View is read back from these rows. No FK: purged Views leave it.
ALTER TABLE attachments ADD COLUMN view_id INTEGER NULL;
