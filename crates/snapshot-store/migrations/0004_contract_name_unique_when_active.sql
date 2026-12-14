-- A soft-deleted contract must not block reuse of its name.
-- Replaces the plain UNIQUE (workspace_id, name) from 0002 with a partial unique index.
ALTER TABLE contracts DROP CONSTRAINT contracts_workspace_id_name_key;
CREATE UNIQUE INDEX contracts_workspace_name_active
    ON contracts (workspace_id, name)
    WHERE deleted_at IS NULL;

