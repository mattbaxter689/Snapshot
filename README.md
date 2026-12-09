# Snapshot
 
Snapshot is a command-line tool that checks a data file (Parquet or CSV) against a feature contract written in TOML. For each feature it checks the null ratio and, optionally, min/max bounds. All checks run in a single DataFusion query, with one scan of the file and one row back.
The same data is available over a read-only HTTP API to keep things simple
 
## Build
 
```bash
cargo build --release
```
 
The binary is `target/release/snapshot` (named after the package in `Cargo.toml`).
 
## Usage
 
Every command takes a data file and a contract:
 
```bash
snapshot <COMMAND> <FILE> -c <CONTRACT>
```
 
| Command | What it does |
| --- | --- |
| `plan` | Builds the plan, verifies the SQL with a dry run, prints the plan and SQL, and saves it to `.plans/`. Nothing is executed against the data. |
| `validate` | Loads the saved plan, checks it isn't stale, re-verifies the SQL, runs the query and prints the results. Add `--show-sql` to print the SQL first. |
| `execute` | `plan` followed by `validate` in one command. |
| `status [--feature-set <NAME>] [--as-of <TIMESTAMP>]` | Shows the stored state per feature. Without options it shows the latest state of every feature set. With `--as-of` it shows the results of the last run at or before that time (requires `--feature-set`). |
| `history <FEATURE_SET> [--feature <NAME>] [--limit <N>]` | Shows every stored result for a feature set, newest first. `--limit` defaults to 20. |
| `serve [--addr <ADDR>]` | Starts a read-only HTTP API over the stored results. Defaults to `127.0.0.1:3000`. Stops on Ctrl-C or SIGTERM. |
 
`--db` sets the database file and applies to every command. It defaults to `snapshot.db` in the current directory, and the file and schema are created on first use.
 
```bash
# Review first, then run
snapshot plan sample_data/batch_1.parquet -c sample_data/batch_1.toml
snapshot validate sample_data/batch_1.parquet -c sample_data/batch_1.toml
 
# Or do both at once
snapshot execute sample_data/batch_1.parquet -c sample_data/batch_1.toml

# Current state of everything, or one feature set
snapshot status
snapshot status --feature-set service_health
 
# What did service_health look like at a given moment?
snapshot status --feature-set service_health --as-of 2026-11-29T12:00:00Z
 
# How has one feature changed over time?
snapshot history service_health --feature error_rate --limit 10
 
# Use a different database
snapshot --db ./data/runs.db status

# Serve the stored data over HTTP
snapshot serve
snapshot serve --addr 0.0.0.0:8080
```
 
Run `plan` and `validate` from the same directory, since the plan cache (`.plans/`) is created relative to the working directory.
 
### Exit codes
 
| Code | Meaning |
| --- | --- |
| `0` | All rules passed, a read-only command succeeded, or the server shut down cleanly |
| `1` | One or more rules failed |
| `2` | Could not run (bad config, missing columns, SQL error, missing or stale plan) |
 
## Contract format
 
```toml
[feature_set]
name = "service_health"        # also the table name in the SQL and the plan cache key
entity_key = "entity_id"
event_timestamp = "event_ts"
 
# Direct column mapping
[[features]]
name = "latency_ms"
source_col = "latency_ms"
min_bound = 0.0
max_bound = 5000.0
max_null_ratio = 0.05
 
# Computed feature
[[features]]
name = "error_rate"
sql_expr = "CASE WHEN request_count = 0 THEN 0.0 ELSE CAST(error_count AS DOUBLE) / request_count END"
min_bound = 0.0
max_bound = 1.0
max_null_ratio = 0.0
```
 
### Rules
 
- Unknown keys are rejected.
- There must be at least one feature, and feature names must be unique.
- Each feature needs exactly one of `source_col` or `sql_expr`.
- `min_bound` and `max_bound` are optional. If both are set, `min_bound <= max_bound`.
- `max_null_ratio` is required and must be between 0 and 1.
- A feature's `name` is the column name used inside the query and the row label in the results. It does not need to match a column in the file.
- `entity_key`, `event_timestamp` and every column referenced by `source_col` or `sql_expr` must exist in the file.

## How it works
 
**Plan** (`plan`):
1. Load and validate the contract, and work out the required columns.
2. Register the file as a table named after `feature_set.name`, and check the required columns exist.
3. Build one SQL query.
4. Verify the SQL with DataFusion (parse and analyze, no execution) and check that its output columns match what's expected.
5. Print the plan and SQL, then save it to `.plans/<feature_set.name>.plan.json`. This includes a hash of the contract text and a fingerprint (size and modified time) of the data file.
If any of steps 1 to 4 fail, nothing is shown or saved.
 
**Validate** (`validate`):
1. Load the saved plan. It is an error if there isn't one.
2. Compare the contract hash and file fingerprint to the plan. If either changed, the plan is stale and it is an error.
3. Register the file and check the required columns again, then re-verify the SQL.
4. Run the query and evaluate the results in Rust, looking up each feature's counts by name.

### The query
 
```sql
WITH feat AS (
  SELECT
    "latency_ms" AS "latency_ms",
    (CASE WHEN ... END) AS "error_rate"
  FROM "service_health"
)
SELECT
  COUNT(*) AS "total_rows",
  COUNT(*) FILTER (WHERE "latency_ms" IS NULL) AS "latency_ms__nulls",
  COUNT(*) FILTER (WHERE "latency_ms" < 0.0 OR "latency_ms" > 5000.0) AS "latency_ms__oob",
  ...
FROM feat
```
 
Out-of-bounds counts are only included for features that set a bound.
 
### Pass and fail
 
A feature fails if:
- its null ratio (`nulls / total_rows`) is above `max_null_ratio`
- it has any out-of-bounds values
- the file has no rows

## Stored data
 
Each `validate` or `execute` run is written to SQLite in a single transaction, using sqlx. The schema is in `migrations/0001_init.sql` and is applied automatically when the database is opened.
 
| Table | Contents |
| --- | --- |
| `runs` | One row per run, never updated: timestamp (UTC), feature set, data file, file size and modified time, contract hash, the full contract TOML, the SQL, total rows and overall pass/fail. |
| `feature_results` | One row per feature per run, never updated: counts, ratios, pass/fail and failure reasons. |
| `feature_latest` | The current state: exactly one row per feature per feature set, upserted on every run. Features removed from the contract are dropped from this table on the next run. |
 
`runs` and `feature_results` are the point-in-time record. Because each run stores the contract text, you can see which rules applied when a result was recorded. `status` reads `feature_latest`, `status --as-of` reads the history tables, and `history` lists the history rows directly.
 
Failed rule checks are recorded as well (exit code 1). Runs that couldn't execute at all (exit code 2) are not.
 
### Schema changes
 
Add a new numbered file such as `migrations/0002_add_something.sql` rather than editing `0001`. sqlx checks the checksum of every applied migration and refuses to start if one has changed.

## HTTP API
 
`snapshot serve` exposes the stored data as JSON. It only reads: results are still written by `validate` and `execute`, and it uses the same `--db` file. Because the database runs in WAL mode, you can keep the server running while `execute` writes new runs, and the server sees them as soon as they are committed.
 
| Method and path | Returns |
| --- | --- |
| `GET /health` | `{"status":"ok"}` |
| `GET /feature-sets` | Each feature set with its run count and most recent run (id, time, pass/fail) |
| `GET /status` | Latest state of every feature in every feature set |
| `GET /feature-sets/{name}/status` | Latest state for one feature set. Add `?as_of=<TIMESTAMP>` for a point in time. |
| `GET /feature-sets/{name}/history` | Stored results, newest first. Options: `?feature=<NAME>` and `?limit=<N>` (default 20, clamped to 1 to 1000). |
| `GET /runs/{id}` | One run with its contract TOML, SQL, file info and per-feature results |
 
```bash
curl localhost:3000/feature-sets
curl "localhost:3000/feature-sets/service_health/status?as_of=2026-11-29T12:00:00Z"
curl "localhost:3000/feature-sets/service_health/history?feature=error_rate&limit=10"
curl localhost:3000/runs/1
```
 
Errors are JSON, such as `{"error":"run 42 not found"}`. A missing run, or a feature set with no stored results on `/status`, returns 404. `/history` returns an empty list instead. Database failures return a generic 500, and the details go to the server's stderr.
 
**Stopping the server.** Press Ctrl-C in the terminal, or send SIGTERM (`kill <pid>`, `docker stop`, systemd). In-flight requests are allowed to finish, then the process exits with code 0.
 
**Security.** There is no authentication, and `/runs/{id}` returns the contract text, the SQL and the data file path. The default address `127.0.0.1` keeps the server local. If you bind `0.0.0.0`, put it behind something that handles authentication. There is no CORS support, so a browser app on another origin is blocked unless you add it.

 
## Things to know
 
- **NULL inputs to `sql_expr`.** In the `error_rate` example above, a NULL `request_count` makes the CASE return NULL (`NULL = 0` is not true, so it takes the ELSE branch). With `max_null_ratio = 0.0`, a single such row fails the feature.
- **One plan per feature set.** The plan is cached under the feature set name. Running `plan` on one file and `validate` on another with the same contract reports a stale plan.
- **Feature set names become file names** in `.plans/`, so avoid `/` and `\` in `feature_set.name`.
- **Stale detection is cheap.** It uses file size and modified time, not a content hash.
- **`--as-of` compares timestamps as text.** Use a full ISO 8601 timestamp such as `2026-11-29T12:00:00Z`. A bare date sorts before any run on that day.
- **Git.** Add `snapshot.db*` and `.plans/` to `.gitignore`. SQLite's WAL mode also creates `-wal` and `-shm` files next to the database.


## Future development updates:
- [ ] Add rig-core for a simple agentic approach to loading and reading contract information in the plan, or to create simple toml files for the contracts based on the data
- [ ] Organize the API file into a crate and hold the information there to serve the API
- [ ] Deploy via a simple docker compose file, employing postgres for the database rather than sqlite
- [ ] Expose prometheus logging endpoint to enable dashboarding of application logs


## Possible "Ultimate End-Goal Architecture"
I've had a bit of a drive as of the last 48 hours to turn this project into something that may actually be a tangible product that can be used. Right now, it lives as a CLI, but I have plans for the following:
- Utilize docker for self-hosted deployment of application across teams, ensuring data stays on your machine, and all contracts associated are self-contained
- Utilize axum with proper authentication to host and maintain the contracts and data checks to run the service, along with plans
- Turn the application into a full API based application to better expand across for teams to Utilize
- Incorporate full contract versioning for the application
- Implement the use of S3 to store the artifacts and data, enabling a lookup rather than transfer of data over http
- Only include AI services when the project is at this completion point. Then we can observe the use of voice features and functionality to improve upon it, along with agentic features

# Remember:
Add in the integration test for the workspace here.

- We should probably also have the CLI start a background or daemon process instead of the serve command running the server and listening on that port
- add in proper logging to the application API
