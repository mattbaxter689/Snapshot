use anyhow::Result;
use sha2::{Digest, Sha256};

use crate::config::feature_config::FeatureSetConfig;

/// Parse and validate contract
pub fn parse(text: &str) -> Result<FeatureSetConfig> {
    FeatureSetConfig::from_toml(text)
}

/// Sha-256 of the exact contract text, as lowercase hex
/// This is what executions record
pub fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {

    use super::*;

    const GOOD: &str = include_str!("../../../sample_data/batch_1.toml");

    #[test]
    fn sample_contract_parses() {
        assert!(parse(GOOD).is_ok());
    }

    #[test]
    fn garbage_and_unknown_fields_are_rejected() {
        assert!(parse("this is not good toml").is_err());
        let extra = format!("{GOOD}\n[surprise]\nx = 1\n");
        assert!(parse(&extra).is_err());
    }

    #[test]
    fn hash_is_stable_and_sensitive_to_any_change() {
        assert_eq!(hash(GOOD), hash(GOOD));
        assert_ne!(hash(GOOD), hash(&format!("{GOOD} ")));
        assert_eq!(hash("").len(), 64);

        // Known SHA-256 of the empty string
        assert_eq!(
            hash(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
