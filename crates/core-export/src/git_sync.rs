use crate::native_format::ExportError;
use core_db::{Collection, SavedRequest};
use std::path::Path;

/// Export a collection in Bruno-style Git-First format:
/// `dir/collection.yaml` + one clean `.yaml` file per request (diff-friendly for Git).
pub fn export_git_folder(
    dir: &Path,
    collection: &Collection,
    requests: &[SavedRequest],
) -> Result<usize, ExportError> {
    std::fs::create_dir_all(dir)
        .map_err(|e| ExportError::InvalidFormat(format!("failed to create folder: {}", e)))?;

    let col_yaml = serde_yaml::to_string(collection)?;
    std::fs::write(dir.join("collection.yaml"), col_yaml)
        .map_err(|e| ExportError::InvalidFormat(e.to_string()))?;

    let mut count = 0;
    for (idx, req) in requests.iter().enumerate() {
        let slug: String = req
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let slug = slug.trim_matches('-');
        let filename = if slug.is_empty() {
            format!("{:02}-request.yaml", idx + 1)
        } else {
            format!("{:02}-{}.yaml", idx + 1, slug)
        };
        let req_yaml = serde_yaml::to_string(req)?;
        std::fs::write(dir.join(filename), req_yaml)
            .map_err(|e| ExportError::InvalidFormat(e.to_string()))?;
        count += 1;
    }

    Ok(count)
}

/// Import a Bruno-style Git-First folder containing `collection.yaml` and `*.yaml` request files.
pub fn import_git_folder(dir: &Path) -> Result<(Collection, Vec<SavedRequest>), ExportError> {
    let col_raw = std::fs::read_to_string(dir.join("collection.yaml"))
        .map_err(|e| ExportError::InvalidFormat(format!("missing collection.yaml: {}", e)))?;
    let collection: Collection = serde_yaml::from_str(&col_raw)?;

    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| ExportError::InvalidFormat(e.to_string()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension().and_then(|s| s.to_str()) == Some("yaml")
                && p.file_name().and_then(|s| s.to_str()) != Some("collection.yaml")
        })
        .collect();
    entries.sort();

    let mut requests = Vec::new();
    for path in entries {
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| ExportError::InvalidFormat(e.to_string()))?;
        let mut req: SavedRequest = serde_yaml::from_str(&raw)?;
        req.collection_id = Some(collection.id.clone());
        requests.push(req);
    }

    Ok((collection, requests))
}
