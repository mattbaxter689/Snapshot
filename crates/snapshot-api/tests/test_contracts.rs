//! Stage 5 gate. Needs `docker compose up -d` and the .env variables exported.
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use snapshot_api::{AppState, router};
use snapshot_store::storage::Keys;
use snapshot_store::{AppConfig, Storage, api_keys, pg, workspaces};
use tower::ServiceExt;
use uuid::Uuid;

const CONTRACT: &str = include_str!("../../../sample_data/batch_1.toml");

async fn call(
    app: &axum::Router,
    method: Method,
    path: &str,
    key: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("Authorization", format!("Bearer {key}"));
    let body = match body {
        Some(v) => {
            req = req.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn contract_lifecycle_versions_and_isolation() {
    let cfg = AppConfig::from_env().expect("run: set -a; source .env; set +a");
    let pool = pg::connect(&cfg.database_url).await.unwrap();
    let storage = Storage::new(&cfg).unwrap();
    let app = router(AppState {
        pg: pool.clone(),
        storage: storage.clone(),
    });

    let (ws_a, key_a) =
        api_keys::create_workspace_with_key(&pool, &format!("t-{}", Uuid::new_v4()))
            .await
            .unwrap();
    let (ws_b, key_b) =
        api_keys::create_workspace_with_key(&pool, &format!("t-{}", Uuid::new_v4()))
            .await
            .unwrap();

    // create -> 201, version 1
    let (status, created) = call(
        &app,
        Method::POST,
        "/v1/contracts",
        &key_a,
        Some(json!({ "name": "service_health", "description": "demo", "body": CONTRACT })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["latest_version"], 1);
    assert_eq!(created["version"]["version"], 1);
    let id = created["id"].as_str().unwrap().to_string();

    // the S3 copy exists under the documented key
    let key_v1 = Keys::contract(&ws_a.id.to_string(), &id, 1);
    assert_eq!(
        &storage.get(&key_v1).await.unwrap()[..],
        CONTRACT.as_bytes()
    );

    // duplicate name -> 409; malformed contract -> 422; blank name -> 400
    let (s, _) = call(
        &app,
        Method::POST,
        "/v1/contracts",
        &key_a,
        Some(json!({ "name": "service_health", "body": CONTRACT })),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, e) = call(
        &app,
        Method::POST,
        "/v1/contracts",
        &key_a,
        Some(json!({ "name": "bad", "body": "not a contract" })),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"]["code"], "unprocessable");
    let (s, _) = call(
        &app,
        Method::POST,
        "/v1/contracts",
        &key_a,
        Some(json!({ "name": "  ", "body": CONTRACT })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // PUT with an identical body creates nothing
    let path = format!("/v1/contracts/{id}");
    let (s, same) = call(
        &app,
        Method::PUT,
        &path,
        &key_a,
        Some(json!({ "body": CONTRACT })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(same["latest_version"], 1);

    // PUT with a changed body appends version 2
    let changed = CONTRACT.replace("max_bound = 5000.0", "max_bound = 6000.0");
    assert_ne!(changed, CONTRACT);
    let (s, v2) = call(
        &app,
        Method::PUT,
        &path,
        &key_a,
        Some(json!({ "body": changed })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v2}");
    assert_eq!(v2["latest_version"], 2);
    let key_v2 = Keys::contract(&ws_a.id.to_string(), &id, 2);
    assert_eq!(&storage.get(&key_v2).await.unwrap()[..], changed.as_bytes());

    // a rejected update changes nothing
    let (s, _) = call(
        &app,
        Method::PUT,
        &path,
        &key_a,
        Some(json!({ "body": "nope" })),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);

    // old versions stay retrievable and unchanged
    let (_, latest) = call(&app, Method::GET, &path, &key_a, None).await;
    assert!(
        latest["version"]["body"]
            .as_str()
            .unwrap()
            .contains("6000.0")
    );
    let (_, old) = call(
        &app,
        Method::GET,
        &format!("{path}?version=1"),
        &key_a,
        None,
    )
    .await;
    assert!(old["version"]["body"].as_str().unwrap().contains("5000.0"));
    assert_ne!(old["version"]["body_hash"], latest["version"]["body_hash"]);
    let (s, _) = call(
        &app,
        Method::GET,
        &format!("{path}?version=9"),
        &key_a,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (_, versions) = call(&app, Method::GET, &format!("{path}/versions"), &key_a, None).await;
    assert_eq!(versions["items"].as_array().unwrap().len(), 2);

    // list shows it
    let (_, list) = call(&app, Method::GET, "/v1/contracts", &key_a, None).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);

    // workspace B can neither see nor touch it
    for (m, p, b) in [
        (Method::GET, path.clone(), None),
        (Method::GET, format!("{path}/versions"), None),
        (Method::PUT, path.clone(), Some(json!({ "body": CONTRACT }))),
        (Method::DELETE, path.clone(), None),
    ] {
        let (s, _) = call(&app, m, &p, &key_b, b).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{p}");
    }
    let (_, list_b) = call(&app, Method::GET, "/v1/contracts", &key_b, None).await;
    assert!(list_b["items"].as_array().unwrap().is_empty());

    // linking an unknown dataset is a 404, not a 500
    let bogus = format!("{path}/datasets/{}", Uuid::new_v4());
    let (s, _) = call(&app, Method::PUT, &bogus, &key_a, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // no key -> 401
    let res = app
        .clone()
        .oneshot(Request::get("/v1/contracts").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // delete -> 204, then gone, and the name is reusable
    let (s, _) = call(&app, Method::DELETE, &path, &key_a, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&app, Method::GET, &path, &key_a, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(
        &app,
        Method::POST,
        "/v1/contracts",
        &key_a,
        Some(json!({ "name": "service_health", "body": CONTRACT })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    // clean up rows and objects
    for key in [key_v1, key_v2] {
        let _ = storage.delete(&key).await;
    }
    workspaces::delete(&pool, ws_a.id).await.unwrap();
    workspaces::delete(&pool, ws_b.id).await.unwrap();
}
