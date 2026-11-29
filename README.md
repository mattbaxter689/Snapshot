# Snapshot

## Defined as Complete V1
When all of the above happens. We will also include:
- Sqlx to store the results of the check to a sqlite database, allowing for point in time correctness snapshots of data checks
- simple API to serve the data quality checks for the respective files available
- All components above are able to process the good and bad example files in the application

# Snapshot
 
Snapshot is a command-line tool that checks a data file (Parquet or CSV) against a feature contract written in TOML. For each feature it checks the null ratio and, optionally, min/max bounds. All checks run in a single DataFusion query, with one scan of the file and one row back.
 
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
 
```bash
# Review first, then run
cargo run --release -- plan sample_data/batch_1.parquet -c sample_data/batch_1.toml
cargo run --release -- validate sample_data/batch_1.parquet -c sample_data/batch_1.toml
 
# Or do both at once
cargo run --release -- execute sample_data/batch_1.parquet -c sample_data/batch_1.toml
```
 
Run `plan` and `validate` from the same directory, since the plan cache (`.plans/`) is created relative to the working directory.
 
### Exit codes
 
| Code | Meaning |
| --- | --- |
| `0` | All rules passed |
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

## Things to know
 
- **NULL inputs to `sql_expr`.** In the `error_rate` example above, a NULL `request_count` makes the CASE return NULL (`NULL = 0` is not true, so it takes the ELSE branch). With `max_null_ratio = 0.0`, a single such row fails the feature.
- **One plan per feature set.** The plan is cached under the feature set name. Running `plan` on one file and `validate` on another with the same contract reports a stale plan.
- **Feature set names become file names** in `.plans/`, so avoid `/` and `\` in `feature_set.name`.
- **Stale detection is cheap.** It uses file size and modified time, not a content hash.
## Project layout
 
```
src/
  lib.rs        module declarations
  main.rs       clap CLI: plan | validate | execute
  config/       contract types and validation
  sql_verify/   SQL parsing and column extraction
  spec.rs       TableSpec: file format, required columns, table registration, fingerprint
  plan.rs       Plan, SQL generation, expected output columns
  cache.rs      PlanCache: save / load / clear
  commands.rs   plan(), validate(), execute(), SQL verification, evaluation, FeatureResult
  report.rs     comfy-table output
```
 
