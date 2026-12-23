-- Shared apps (`.conduitapp` files). `apps.provenance_json` says where an
-- imported app came from (author, license, the file's hash); encrypted like
-- `manifest_json`, NULL for apps made here.
-- `artifacts.imported` marks a page that holds a stranger's code: the page an
-- imported app is changed in, and anything made in the same chat after it. It
-- outlives the app, so deleting the app doesn't lift the limits on the page
-- (`db/repository/page_policy.rs`).
ALTER TABLE apps ADD COLUMN provenance_json TEXT;
ALTER TABLE artifacts ADD COLUMN imported INTEGER NOT NULL DEFAULT 0;
