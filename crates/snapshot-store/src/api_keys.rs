use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::workspaces::Workspace;

/// A freshly minted key. `plaintext` shown to user once and not stored
pub struct NewKey {
    pub plaintext: String,
    pub prefix: String,
    pub hash: String,
}

pub fn hash_key(plaintext: &str) -> String {
    Sha256::digest(plaintext.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `snk_` + 64 hex characters
pub fn generate() -> NewKey {
    let plaintext = format!("snk_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());

    // Moving plaintext to last stops compiler errors here
    NewKey {
        prefix: plaintext[..8].to_string(),
        hash: hash_key(&plaintext),
        plaintext,
    }
}

/// Create a workspace and it's first API key in one entire transaction
pub async fn create_workspace_with_key(pool: &PgPool, name: &str) -> Result<(Workspace, String)> {
    if name.trim().is_empty() {
        bail!("Workspace name must not be empty");
    }
    let key = generate();
    let mut tx = pool
        .begin()
        .await
        .context("Starting workspace creation transaction")?;

    let ws = sqlx::query_as!(
        Workspace,
        "INSERT INTO workspaces (name) VALUES ($1) RETURNING id, name, created_at",
        name.trim()
    )
    .fetch_one(&mut *tx)
    .await
    .with_context(|| format!("Creating workspace `{name}` (does it already exist?)"))?;

    sqlx::query!(
        "INSERT INTO api_keys (workspace_id, name, key_prefix, key_hash) VALUES ($1, 'default', $2, $3)", ws.id, key.prefix, key.hash
    )
    .execute(&mut *tx)
    .await
    .context("Creating API key")?;

    // Commit transaction pushing to postgres
    tx.commit()
        .await
        .context("Creating workspace creation transaction")?;

    Ok((ws, key.plaintext))
}

/// Resolve a key to it's workspace. Ensure to record `last_used_at`
/// In case of unknown or revoked keys, return None
pub async fn authenticate(pool: &PgPool, plaintext: &str) -> Result<Option<Uuid>> {
    let hash = hash_key(plaintext);
    sqlx::query_scalar::<_, Uuid>(
        "UPDATE api_keys
         SET last_used_at = now()
         WHERE key_hash = $1
           AND revoked_at IS NULL
         RETURNING workspace_id",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await
    .context("Authenticating API key")
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_keys_are_prefixed_unique_and_hash_matches() {
        let (a, b) = (generate(), generate());
        assert!(a.plaintext.starts_with("snk_"));
        assert_eq!(a.plaintext.len(), 4 + 64);
        assert_ne!(a.plaintext, b.plaintext);
        assert_eq!(a.hash, hash_key(&a.plaintext));
        assert_eq!(a.hash.len(), 64);
        assert!(!a.hash.contains(&a.plaintext));
    }
}
