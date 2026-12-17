use snapshot_store::error::StoreError;
use snapshot_store::{api_keys, contracts, pg, workspaces};
use uuid::Uuid;

async fn pool() -> snapshot_store::PgPool {
    pg::connect(&std::env::var("DATABASE_URL").expect("run: set -a; source .env; set +a"))
        .await
        .unwrap()
}

async fn workspace(pool: &snapshot_store::PgPool) -> Uuid {
    let name = format!("t-{}", Uuid::new_v4());
    api_keys::create_workspace_with_key(pool, &name)
        .await
        .unwrap()
        .0
        .id
}

async fn make(pool: &snapshot_store::PgPool, ws: Uuid, name: &str) -> Uuid {
    let id = Uuid::new_v4();
    contracts::create(pool, ws, id, name, None, "body-1", "hash-1", "k/v1.toml")
        .await
        .unwrap();
    id
}

#[tokio::test]
async fn create_versions_and_fetch() {
    let pool = pool().await;
    let ws = workspace(&pool).await;
    let id = make(&pool, ws, "c").await;

    // v2 and v3 append; versions are never edited
    contracts::add_version(&pool, ws, id, 2, "body-2", "hash-2", "k/v2.toml")
        .await
        .unwrap();
    contracts::add_version(&pool, ws, id, 3, "body-3", "hash-3", "k/v3.toml")
        .await
        .unwrap();

    assert_eq!(
        contracts::get(&pool, ws, id).await.unwrap().latest_version,
        3
    );
    assert_eq!(
        contracts::get_version(&pool, ws, id, None)
            .await
            .unwrap()
            .body,
        "body-3"
    );
    assert_eq!(
        contracts::get_version(&pool, ws, id, Some(1))
            .await
            .unwrap()
            .body,
        "body-1"
    );
    assert!(matches!(
        contracts::get_version(&pool, ws, id, Some(9)).await,
        Err(StoreError::NotFound(_))
    ));
    assert_eq!(
        contracts::list_versions(&pool, ws, id).await.unwrap().len(),
        3
    );

    workspaces::delete(&pool, ws).await.unwrap();
}

#[tokio::test]
async fn duplicate_names_and_stale_versions_conflict() {
    let pool = pool().await;
    let ws = workspace(&pool).await;
    let id = make(&pool, ws, "dup").await;

    let again = contracts::create(&pool, ws, Uuid::new_v4(), "dup", None, "b", "h", "k").await;
    assert!(matches!(again, Err(StoreError::Conflict(_))));

    // skipping a number, or repeating one, means a concurrent update happened
    let skip = contracts::add_version(&pool, ws, id, 3, "b", "h", "k").await;
    assert!(matches!(skip, Err(StoreError::Conflict(_))));
    let repeat = contracts::add_version(&pool, ws, id, 1, "b", "h", "k").await;
    assert!(matches!(repeat, Err(StoreError::Conflict(_))));

    workspaces::delete(&pool, ws).await.unwrap();
}

#[tokio::test]
async fn soft_delete_hides_the_contract_and_frees_the_name() {
    let pool = pool().await;
    let ws = workspace(&pool).await;
    let id = make(&pool, ws, "gone").await;

    contracts::soft_delete(&pool, ws, id).await.unwrap();
    assert!(matches!(
        contracts::get(&pool, ws, id).await,
        Err(StoreError::NotFound(_))
    ));
    assert!(
        contracts::list(&pool, ws, 10, None)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        contracts::soft_delete(&pool, ws, id).await,
        Err(StoreError::NotFound(_))
    ));

    // the name is reusable, and the old row still exists for old executions
    make(&pool, ws, "gone").await;
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM contracts WHERE id = $1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 1);

    workspaces::delete(&pool, ws).await.unwrap();
}

#[tokio::test]
async fn workspaces_cannot_see_each_other() {
    let pool = pool().await;
    let (a, b) = (workspace(&pool).await, workspace(&pool).await);
    let id = make(&pool, a, "private").await;

    assert!(matches!(
        contracts::get(&pool, b, id).await,
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        contracts::get_version(&pool, b, id, None).await,
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        contracts::list_versions(&pool, b, id).await,
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        contracts::add_version(&pool, b, id, 2, "x", "x", "x").await,
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        contracts::soft_delete(&pool, b, id).await,
        Err(StoreError::NotFound(_))
    ));
    assert!(
        contracts::list(&pool, b, 10, None)
            .await
            .unwrap()
            .is_empty()
    );
    // and the owner is unaffected
    assert!(contracts::get(&pool, a, id).await.is_ok());

    // the same name is fine in two workspaces
    make(&pool, b, "private").await;

    workspaces::delete(&pool, a).await.unwrap();
    workspaces::delete(&pool, b).await.unwrap();
}

#[tokio::test]
async fn list_pages_by_name_cursor() {
    let pool = pool().await;
    let ws = workspace(&pool).await;
    for n in ["a", "b", "c", "d", "e"] {
        make(&pool, ws, n).await;
    }
    let first = contracts::list(&pool, ws, 2, None).await.unwrap();
    assert_eq!(
        first.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    let second = contracts::list(&pool, ws, 2, Some("b")).await.unwrap();
    assert_eq!(
        second.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["c", "d"]
    );
    let last = contracts::list(&pool, ws, 2, Some("d")).await.unwrap();
    assert_eq!(last.len(), 1);

    workspaces::delete(&pool, ws).await.unwrap();
}

#[tokio::test]
async fn link_and_unlink_datasets() {
    let pool = pool().await;
    let (a, b) = (workspace(&pool).await, workspace(&pool).await);
    let id = make(&pool, a, "linked").await;

    let insert = "INSERT INTO datasets (workspace_id, name, storage_kind, uri, format) \
                  VALUES ($1, 'd', 's3', 's3://x/y.parquet', 'parquet') RETURNING id";
    let ds: Uuid = sqlx::query_scalar(insert)
        .bind(a)
        .fetch_one(&pool)
        .await
        .unwrap();
    let foreign: Uuid = sqlx::query_scalar(insert)
        .bind(b)
        .fetch_one(&pool)
        .await
        .unwrap();

    contracts::link_dataset(&pool, a, id, ds).await.unwrap();
    contracts::link_dataset(&pool, a, id, ds).await.unwrap(); // idempotent
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM contract_datasets WHERE contract_id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(n, 1);

    // a dataset from another workspace, or one that does not exist, cannot be linked
    assert!(matches!(
        contracts::link_dataset(&pool, a, id, foreign).await,
        Err(StoreError::NotFound(_))
    ));
    assert!(matches!(
        contracts::link_dataset(&pool, a, id, Uuid::new_v4()).await,
        Err(StoreError::NotFound(_))
    ));

    contracts::unlink_dataset(&pool, a, id, ds).await.unwrap();
    contracts::unlink_dataset(&pool, a, id, ds).await.unwrap(); // idempotent
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM contract_datasets WHERE contract_id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(n, 0);

    workspaces::delete(&pool, a).await.unwrap();
    workspaces::delete(&pool, b).await.unwrap();
}
