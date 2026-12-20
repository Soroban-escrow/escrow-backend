-- #19: Trigram indexes for literal search, composite indexes for filter+sort, and repo primary language.
CREATE EXTENSION IF NOT EXISTS pg_trgm;

ALTER TABLE repos ADD COLUMN IF NOT EXISTS language TEXT;

CREATE INDEX IF NOT EXISTS idx_bounties_issue_title_trgm
    ON bounties USING gin (issue_title gin_trgm_ops);

CREATE INDEX IF NOT EXISTS idx_repos_full_name_trgm
    ON repos USING gin (full_name gin_trgm_ops);

CREATE INDEX IF NOT EXISTS idx_bounties_status_id
    ON bounties (status, id DESC);

CREATE INDEX IF NOT EXISTS idx_bounties_status_amount_id
    ON bounties (status, amount DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_bounties_status_deadline_id
    ON bounties (status, deadline ASC, id DESC);

CREATE INDEX IF NOT EXISTS idx_bounties_status_token_id
    ON bounties (status, token, id DESC);
