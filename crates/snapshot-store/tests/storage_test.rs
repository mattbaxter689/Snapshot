use bytes::Bytes;
use datafusion::prelude::{ParquetReadOptions, SessionContext};
use snapshot_store::app_config::AppConfig;
use snapshot_store::storage::{Keys, Storage};

fn storage() -> Storage {
    let cfg = AppConfig::from_env()
        .expect("You need to create the environment variables. See .env.example");
    Storage::new(&cfg).unwrap()
}

#[tokio::test]
async fn put_get_list_delete_roundtrip() {
    let s = storage();
    let id = uuid::Uuid::new_v4().to_string();
    let key = Keys::contract("test-ws", &id, 1);

    s.put(&key, Bytes::from_static(b"[feature_set]\nname = \"x\""))
        .await
        .unwrap();
    assert_eq!(
        &s.get(&key).await.unwrap()[..],
        b"[feature_set]\nname = \"x\""
    );
    assert!(
        s.list(&object_store::path::Path::from(format!(
            "contracts/test-ws/{id}"
        )))
        .await
        .unwrap()
        .iter()
        .any(|k| k.ends_with("v1.toml"))
    );
    let (size, _etag, _modified) = s.fingerprint(&key).await.unwrap();
    assert!(size > 0);

    s.delete(&key).await.unwrap();
    assert!(s.get(&key).await.is_err());
}

#[tokio::test]
async fn datafusion_can_query_parquet_straight_from_s3() {
    let s = storage();
    let key = Keys::dataset(
        "test-ws",
        &uuid::Uuid::new_v4().to_string(),
        "batch_1.parquet",
    );
    s.put(
        &key,
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../sample_data/batch_1.parquet"
        ))
        .unwrap()
        .into(),
    )
    .await
    .unwrap();

    let ctx = SessionContext::new();
    s.register(&ctx).await.unwrap();
    ctx.register_parquet("t", &s.url_for(&key), ParquetReadOptions::default())
        .await
        .unwrap();
    let batches = ctx
        .sql("SELECT count(*) FROM t")
        .await
        .unwrap()
        .collect()
        .await
        .unwrap();
    assert!(batches[0].num_rows() == 1);

    s.delete(&key).await.unwrap();
}
