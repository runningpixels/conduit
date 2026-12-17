-- Revert for saved apps: an update from the chat's page keeps the version it
-- replaced, so the user can go back one step. Revert swaps the two, so a
-- revert can itself be reverted. `prev_manifest_json` and `prev_payload` are
-- encrypted like `manifest_json` and `payload`.
ALTER TABLE apps ADD COLUMN prev_version TEXT;
ALTER TABLE apps ADD COLUMN prev_manifest_json TEXT;
ALTER TABLE apps ADD COLUMN prev_payload TEXT;
ALTER TABLE apps ADD COLUMN prev_content_hash TEXT;
