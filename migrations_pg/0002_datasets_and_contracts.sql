-- Datasets: WHERE the data lives. Independent of any contract.
CREATE TABLE datasets (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    workspace_id UUID        NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name         TEXT        NOT NULL,
    description  TEXT,
    storage_kind TEXT        NOT NULL CHECK (storage_kind IN ('s3', 'local')),
    uri          TEXT        NOT NULL,   -- s3://bucket/key or a path under the mounted data dir
    format       TEXT        NOT NULL CHECK (format IN ('parquet', 'csv')),
    schema_json  JSONB,                  -- filled by POST /v1/datasets/{id}/profile
    profiled_at  TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (workspace_id, name)
);

-- Contracts: WHAT the rules are. Independent of any dataset.
CREATE TABLE contracts (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    workspace_id   UUID        NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name           TEXT        NOT NULL,
    description    TEXT,
    latest_version INTEGER     NOT NULL DEFAULT 0,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at     TIMESTAMPTZ,          -- soft delete: executions must keep pointing at their version
    UNIQUE (workspace_id, name)
);

-- Immutable. PUT /v1/contracts/{id} inserts a new row here, it never updates one.
CREATE TABLE contract_versions (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    contract_id UUID        NOT NULL REFERENCES contracts (id) ON DELETE CASCADE,
    version     INTEGER     NOT NULL CHECK (version >= 1),
    body        TEXT        NOT NULL,   -- the exact TOML; this is what gets hashed and executed
    body_hash   TEXT        NOT NULL,   -- sha256 hex of body
    s3_key      TEXT,                   -- copy under contracts/{workspace}/{contract}/v{n}.toml
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (contract_id, version)
);

-- Many-to-many: one contract can govern many datasets, one dataset can have many contracts.
CREATE TABLE contract_datasets (
    contract_id UUID        NOT NULL REFERENCES contracts (id) ON DELETE CASCADE,
    dataset_id  UUID        NOT NULL REFERENCES datasets (id)  ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (contract_id, dataset_id)
);
CREATE INDEX idx_contract_datasets_dataset ON contract_datasets (dataset_id);

