-- One row per execution. Append-only: this is the point-in-time record.
-- It points at the exact contract VERSION and dataset used, and also snapshots the
-- rendered SQL and the data file's fingerprint, so a result is reproducible.
CREATE TABLE executions (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    workspace_id        UUID        NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    contract_id         UUID        NOT NULL REFERENCES contracts (id),
    contract_version_id UUID        NOT NULL REFERENCES contract_versions (id),
    dataset_id          UUID        NOT NULL REFERENCES datasets (id),
    started_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at         TIMESTAMPTZ,
    status              TEXT        NOT NULL DEFAULT 'running'
                        CHECK (status IN ('running', 'passed', 'failed', 'error')),
    error_message       TEXT,
    contract_hash       TEXT        NOT NULL,
    query_sql           TEXT        NOT NULL,
    data_uri            TEXT        NOT NULL,
    data_size           BIGINT,
    data_etag           TEXT,
    data_modified_at    TIMESTAMPTZ,
    total_rows          BIGINT
);
CREATE INDEX idx_executions_ws_time       ON executions (workspace_id, started_at DESC);
CREATE INDEX idx_executions_contract_ds   ON executions (contract_id, dataset_id, started_at DESC);

-- One row per feature per execution. Append-only.
CREATE TABLE feature_results (
    id             BIGSERIAL PRIMARY KEY,
    execution_id   UUID             NOT NULL REFERENCES executions (id) ON DELETE CASCADE,
    feature        TEXT             NOT NULL,
    total_rows     BIGINT           NOT NULL,
    null_count     BIGINT           NOT NULL,
    null_ratio     DOUBLE PRECISION,
    max_null_ratio DOUBLE PRECISION NOT NULL,
    out_of_bounds  BIGINT,
    passed         BOOLEAN          NOT NULL,
    failures       TEXT             NOT NULL DEFAULT '',
    UNIQUE (execution_id, feature)
);

-- Current state: one row per feature per (contract, dataset) pair.
CREATE TABLE feature_latest (
    contract_id    UUID             NOT NULL REFERENCES contracts (id) ON DELETE CASCADE,
    dataset_id     UUID             NOT NULL REFERENCES datasets (id)  ON DELETE CASCADE,
    feature        TEXT             NOT NULL,
    execution_id   UUID             NOT NULL REFERENCES executions (id) ON DELETE CASCADE,
    total_rows     BIGINT           NOT NULL,
    null_count     BIGINT           NOT NULL,
    null_ratio     DOUBLE PRECISION,
    max_null_ratio DOUBLE PRECISION NOT NULL,
    out_of_bounds  BIGINT,
    passed         BOOLEAN          NOT NULL,
    failures       TEXT             NOT NULL DEFAULT '',
    updated_at     TIMESTAMPTZ      NOT NULL,
    PRIMARY KEY (contract_id, dataset_id, feature)
);

