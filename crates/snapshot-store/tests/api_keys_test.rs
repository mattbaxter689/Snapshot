use snapshot_store::{api_keys, pg, workspaces};

#[tokio::test]
async fn key_authenticates_its_workspace_and_nothing_else() {
    let pool = pg::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    let name = format!("t-{}", uuid::Uuid::new_v4());
    let (ws, key) = api_keys::create_workspace_with_key(&pool, &name)
        .await
        .unwrap();

    assert_eq!(
        api_keys::authenticate(&pool, &key).await.unwrap(),
        Some(ws.id)
    );
    assert_eq!(
        api_keys::authenticate(&pool, "snk_wrong").await.unwrap(),
        None
    );

    // Make sure that revoked keys stop working
    sqlx::query("UPDATE api_keys SET revoked_at = now() WHERE workspace_id = $1")
        .bind(ws.id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(api_keys::authenticate(&pool, &key).await.unwrap(), None);

    // Duplicate workspace names are rejected
    assert!(
        api_keys::create_workspace_with_key(&pool, &name)
            .await
            .is_err()
    );

    workspaces::delete(&pool, ws.id).await.unwrap();
}
