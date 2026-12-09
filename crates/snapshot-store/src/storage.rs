use std::sync::Arc;

use anyhow::{Context, Result};
use bytes::Bytes;
use datafusion::prelude::SessionContext;
use futures::TryStreamExt;
use object_store::aws::AmazonS3Builder;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use url::Url;

use crate::app_config::AppConfig;

/// One bucket, folders by prefix:
///   contracts/{workspace_id}/{contract_id}/v{version}.toml
///   datasets/{workspace_id}/{dataset_id}/{file_name}
pub struct Keys;

impl Keys {
    pub fn contract(workspace: &str, contract: &str, version: i32) -> Path {
        Path::from(format!("contracts/{workspace}/{contract}/v{version}.toml"))
    }
    pub fn dataset(workspace: &str, dataset: &str, file_name: &str) -> Path {
        Path::from(format!("datasets/{workspace}/{dataset}/{file_name}"))
    }
}

#[derive(Clone)]
pub struct Storage {
    store: Arc<dyn ObjectStore>,
    bucket: String,
}

impl Storage {
    pub fn new(cfg: &AppConfig) -> Result<Self> {
        let s3 = AmazonS3Builder::new()
            .with_endpoint(&cfg.s3_endpoint)
            .with_region(&cfg.s3_region)
            .with_bucket_name(&cfg.s3_bucket)
            .with_access_key_id(&cfg.s3_access_key)
            .with_secret_access_key(&cfg.s3_secret_key)
            .with_allow_http(true) // dev only: SeaweedFS runs without TLS locally
            .with_virtual_hosted_style_request(false) // path-style, required by SeaweedFS
            .build()
            .context("Building S3 client")?;
        Ok(Self {
            store: Arc::new(s3),
            bucket: cfg.s3_bucket.clone(),
        })
    }

    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// `s3://bucket/key`, the form Datafusion reads
    pub fn url_for(&self, key: &Path) -> String {
        format!("s3://{}/{}", self.bucket, key)
    }

    pub async fn put(&self, key: &Path, bytes: Bytes) -> Result<()> {
        self.store
            .put(key, PutPayload::from(bytes))
            .await
            .with_context(|| format!("Writing {key}"))?;
        Ok(())
    }

    pub async fn get(&self, key: &Path) -> Result<Bytes> {
        let res = self
            .store
            .get(key)
            .await
            .with_context(|| format!("Reading {key}"))?;

        Ok(res.bytes().await?)
    }

    pub async fn delete(&self, key: &Path) -> Result<()> {
        self.store
            .delete(key)
            .await
            .with_context(|| format!("Deleting {key}"))
    }

    /// Size, ETag, and modified time: the S3 equivalent of the `FileFingerprint`
    pub async fn fingerprint(&self, key: &Path) -> Result<(u64, Option<String>, i64)> {
        let m = self
            .store
            .head(key)
            .await
            .with_context(|| format!("Inspecting {key}"))?;
        Ok((m.size, m.e_tag, m.last_modified.timestamp_millis()))
    }

    pub async fn list(&self, prefix: &Path) -> Result<Vec<String>> {
        let metas: Vec<_> = self.store.list(Some(prefix)).try_collect().await?;
        Ok(metas.into_iter().map(|m| m.location.to_string()).collect())
    }

    pub async fn ping(&self) -> Result<()> {
        let prefix = Path::from("_ready");
        let mut stream = self.store.list(Some(&prefix));
        stream.try_next().await.context("S3 is not reachable")?;
        Ok(())
    }

    /// Make `s3://<bucket>/...` readable from a DataFusion session
    pub async fn register(&self, ctx: &SessionContext) -> Result<()> {
        let url = Url::parse(&format!("s3://{}", self.bucket))?;
        ctx.register_object_store(&url, self.store.clone());
        Ok(())
    }
}
