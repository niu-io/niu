-- BH1 (.145): Durable server-assigned readable references (`draft-1001`, etc.) on unsent
-- composer drafts so `?draft=draft-1001` never exposes internal UUIDs in browser URLs while
-- remaining strictly scoped to the authenticated workspace and owner.
CREATE SEQUENCE IF NOT EXISTS product_chat_draft_reference_sequence START WITH 1001;

ALTER TABLE chat_unsent_drafts
    ADD COLUMN reference TEXT NOT NULL
    DEFAULT ('draft-' || nextval('product_chat_draft_reference_sequence')::text)
    CHECK (reference ~ '^draft-[1-9][0-9]{0,18}$');

CREATE UNIQUE INDEX chat_unsent_drafts_reference_idx
    ON chat_unsent_drafts (organization_id, project_id, owner, reference);
