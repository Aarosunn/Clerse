-- plan_base was never read or written after de415c3 (review-7 #5).
ALTER TABLE asides DROP COLUMN plan_base;
