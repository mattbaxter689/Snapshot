use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use snapshot_api::{AppState, router};
use snapshot_store::{AppConfig, Storage, api_keys, pg, workspaces};
use tower::ServiceExt;

async fn get(app: &axum::Router, path: &str, key: Option<&str>) -> (StatusCode, serde_json::Value) {
    let mut req = Request::get(path);
    if let Some(k) = key {
        req = req.header("Authorization", format!("Bearer {k}"));
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

#[tokio::test]
async fn health_ready_and_auth() {
    let cfg = AppConfig::from_env().expect("run: set -a; source .env; set +a");
    let pool = pg::connect(&cfg.database_url).await.unwrap();
    let state = AppState {
        pg: pool.clone(),
        storage: Storage::new(&cfg).unwrap(),
    };
    let app = router(state);

    // open routes
    assert_eq!(get(&app, "/v1/health", None).await.0, StatusCode::OK);
    let (status, body) = get(&app, "/v1/ready", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["postgres"], true);
    assert_eq!(body["s3"], true);

    // protected route: no key, wrong key
    assert_eq!(
        get(&app, "/v1/whoami", None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, body) = get(&app, "/v1/whoami", Some("snk_wrong")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");

    // protected route: valid key sees its own workspace
    let name = format!("t-{}", uuid::Uuid::new_v4());
    let (ws, key) = api_keys::create_workspace_with_key(&pool, &name)
        .await
        .unwrap();
    let (status, body) = get(&app, "/v1/whoami", Some(&key)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], name);

    workspaces::delete(&pool, ws.id).await.unwrap();
}
