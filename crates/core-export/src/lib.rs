pub mod curl;
pub mod git_sync;
pub mod native_format;
pub mod openapi;
pub mod postman;
pub mod snippets;

pub use curl::{from_curl, to_curl};
pub use git_sync::{export_git_folder, import_git_folder};
pub use native_format::{ExportError, PortableBundle};
pub use openapi::import_openapi;
pub use postman::import_postman_json;
pub use snippets::{generate_snippet, SnippetLanguage};

#[cfg(test)]
mod tests {
    use super::*;
    use core_db::{AuthConfig, Collection, KeyValue, Protocol, SavedRequest};

    #[test]
    fn curl_roundtrip() {
        let req = SavedRequest {
            id: "1".into(),
            collection_id: None,
            name: "Create Item".into(),
            protocol: Protocol::Http,
            method: "POST".into(),
            url: "http://localhost:8080/items".into(),
            headers: vec![KeyValue::new("Content-Type", "application/json")],
            auth_config: AuthConfig::None,
            body: Some(br#"{"name":"rust"}"#.to_vec()),
            updated_at: 0,
        };

        let cmd = to_curl(&req);
        assert!(cmd.contains("curl -X POST"));
        let parsed = from_curl(&cmd).unwrap();
        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.url, req.url);
        assert_eq!(parsed.headers.len(), 1);
        assert_eq!(parsed.body, req.body);
    }

    #[test]
    fn postman_import_works() {
        let json = r#"{
            "info": { "name": "Demo API" },
            "item": [
                {
                    "name": "Get Health",
                    "request": {
                        "method": "GET",
                        "url": "http://localhost:3000/health",
                        "header": [{ "key": "Accept", "value": "application/json" }]
                    }
                }
            ]
        }"#;

        let (col, reqs) = import_postman_json(json).unwrap();
        assert_eq!(col.name, "Demo API");
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].url, "http://localhost:3000/health");
    }

    #[test]
    fn openapi_yaml_import_works() {
        let yaml = r#"
openapi: 3.0.3
info:
  title: Local Service
servers:
  - url: http://localhost:9000
paths:
  /users:
    get:
      summary: List Users
    post:
      summary: Create User
"#;

        let (col, reqs) = import_openapi(yaml).unwrap();
        assert_eq!(col.name, "Local Service");
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].url, "http://localhost:9000/users");
    }

    #[test]
    fn native_yaml_bundle_roundtrip() {
        let bundle = PortableBundle::new(
            Collection {
                id: "c1".into(),
                name: "Core".into(),
                created_at: 100,
            },
            vec![],
            vec![],
        );
        let yaml = bundle.to_yaml().unwrap();
        let restored = PortableBundle::from_yaml(&yaml).unwrap();
        assert_eq!(restored.collection.name, "Core");
    }

    #[test]
    fn generates_snippets_for_all_languages() {
        let req = SavedRequest {
            id: "1".into(),
            collection_id: None,
            name: "Health".into(),
            protocol: Protocol::Http,
            method: "POST".into(),
            url: "https://api.example.com/v1/health".into(),
            headers: vec![KeyValue::new("Accept", "application/json")],
            auth_config: AuthConfig::None,
            body: Some(br#"{"ping":true}"#.to_vec()),
            updated_at: 0,
        };
        assert!(generate_snippet(&req, SnippetLanguage::JavaScriptFetch).contains("await fetch"));
        assert!(generate_snippet(&req, SnippetLanguage::RustReqwest).contains("reqwest::Client"));
        assert!(generate_snippet(&req, SnippetLanguage::GoNetHttp).contains("http.NewRequest"));
        assert!(generate_snippet(&req, SnippetLanguage::PythonRequests).contains("requests.post"));
    }

    #[test]
    fn git_first_folder_roundtrip() {
        let dir = std::env::temp_dir().join(format!("api_rust_git_sync_{}", uuid::Uuid::new_v4()));
        let col = Collection {
            id: "c-git".into(),
            name: "Backend API".into(),
            created_at: 100,
        };
        let req = SavedRequest {
            id: "r-1".into(),
            collection_id: Some("c-git".into()),
            name: "Get Health".into(),
            protocol: Protocol::Http,
            method: "GET".into(),
            url: "http://localhost:8080/health".into(),
            headers: vec![],
            auth_config: AuthConfig::None,
            body: None,
            updated_at: 100,
        };
        let written = export_git_folder(&dir, &col, &[req]).unwrap();
        assert_eq!(written, 1);

        let (loaded_col, loaded_reqs) = import_git_folder(&dir).unwrap();
        assert_eq!(loaded_col.name, "Backend API");
        assert_eq!(loaded_reqs.len(), 1);
        assert_eq!(loaded_reqs[0].url, "http://localhost:8080/health");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
