use core_db::{Collection, Environment, SavedRequest};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml::Error),
    #[error("invalid format: {0}")]
    InvalidFormat(String),
}

/// Portable, Git-friendly workspace bundle (never includes plaintext secrets).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortableBundle {
    pub schema_version: u32,
    pub collection: Collection,
    pub requests: Vec<SavedRequest>,
    #[serde(default)]
    pub environments: Vec<Environment>,
}

impl PortableBundle {
    pub fn new(
        collection: Collection,
        requests: Vec<SavedRequest>,
        environments: Vec<Environment>,
    ) -> Self {
        Self {
            schema_version: 1,
            collection,
            requests,
            environments,
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, ExportError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(raw: &str) -> Result<Self, ExportError> {
        Ok(serde_json::from_str(raw)?)
    }

    pub fn to_yaml(&self) -> Result<String, ExportError> {
        Ok(serde_yaml::to_string(self)?)
    }

    pub fn from_yaml(raw: &str) -> Result<Self, ExportError> {
        Ok(serde_yaml::from_str(raw)?)
    }
}
