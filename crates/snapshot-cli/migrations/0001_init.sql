-- One row per validate/execute run. Append-only: this is the point-in-time record.
CREATE TABLE runs (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    started_at       TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    feature_set      TEXT    NOT NULL,
    table_name       TEXT    NOT NULL,
    data_file        TEXT    NOT NULL,
    file_size        INTEGER NOT NULL,
    file_modified_ns INTEGER NOT NULL,
    contract_hash    TEXT    NOT NULL,
    contract_toml    TEXT    NOT NULL,   -- the exact rules that applied at the time
    query_sql        TEXT    NOT NULL,
    total_rows       INTEGER NOT NULL,
    passed           INTEGER NOT NULL CHECK (passed IN (0, 1))
);

CREATE INDEX idx_runs_feature_set_time ON runs (feature_set, started_at);

-- One row per feature per run. Append-only.
CREATE TABLE feature_results (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id         INTEGER NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    feature        TEXT    NOT NULL,
    total_rows     INTEGER NOT NULL,
    null_count     INTEGER NOT NULL,
    null_ratio     REAL,                 -- NULL when the file had no rows
    max_null_ratio REAL    NOT NULL,
    out_of_bounds  INTEGER,              -- NULL when the feature has no bounds
    passed         INTEGER NOT NULL CHECK (passed IN (0, 1)),
    failures       TEXT    NOT NULL DEFAULT '',
    UNIQUE (run_id, feature)
);

-- Current state: exactly one row per feature per feature set, upserted on every run.
CREATE TABLE feature_latest (
    feature_set    TEXT    NOT NULL,
    feature        TEXT    NOT NULL,
    run_id         INTEGER NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    total_rows     INTEGER NOT NULL,
    null_count     INTEGER NOT NULL,
    null_ratio     REAL,
    max_null_ratio REAL    NOT NULL,
    out_of_bounds  INTEGER,
    passed         INTEGER NOT NULL CHECK (passed IN (0, 1)),
    failures       TEXT    NOT NULL DEFAULT '',
    updated_at     TEXT    NOT NULL,
    PRIMARY KEY (feature_set, feature)
);
