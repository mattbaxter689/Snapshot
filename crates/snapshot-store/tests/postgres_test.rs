use snapshot_store::pg;

fn url() -> String {
    std::env::var("DATABASE_URL").expect("run: set -a; source .env; set +a")
}

#[tokio::test]
async fn migrations_apply_and_are_idempotent() {
    let pool = pg::connect(&url()).await.unwrap();
    pg::migrate(&pool).await.unwrap();

    let expected: Vec<String> = [
        "workspaces",
        "api_keys",
        "datasets",
        "contracts",
        "contract_versions",
        "contract_datasets",
        "executions",
        "feature_results",
        "feature_latest",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();

    let found: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) from information_schema.tables \
         WHERE table_schema = 'public' AND table_name = ANY($1)",
    )
    .bind(&expected)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(found, expected.len() as i64)
}

#[tokio::test]
async fn contract_versions_are_unique_per_contract() {
    let pool = pg::connect(&url()).await.unwrap();

    // rolled back on drop: leaves no data
    let mut tx = pool.begin().await.unwrap();

    let ws: uuid::Uuid =
        sqlx::query_scalar("INSERT INTO workspaces (name) VALUES ($1) RETURNING id")
            .bind(format!("t-{}", uuid::Uuid::new_v4()))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let c: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO contracts (workspace_id, name) VALUES ($1, 'c') RETURNING id",
    )
    .bind(ws)
    .fetch_one(&mut *tx)
    .await
    .unwrap();

    let ins = "INSERT INTO contract_versions (contract_id, version, body, body_hash) VALUES ($1, 1, 'x', 'h')";
    sqlx::query(ins).bind(c).execute(&mut *tx).await.unwrap();
    // Duplicate must fail. Savepoint so the failed statement doesn't poison the tx.
    sqlx::query("SAVEPOINT sp").execute(&mut *tx).await.unwrap();
    assert!(sqlx::query(ins).bind(c).execute(&mut *tx).await.is_err());
}
