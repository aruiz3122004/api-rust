use crate::http::HttpClient;
use crate::types::{ApiRequest, ApiResponse, HttpMethod, NetError, RequestBody};
use crate::ProtocolClient;
use async_trait::async_trait;
use core_db::{Protocol, SecretStore};
use std::sync::Arc;

/// Standard GraphQL schema introspection query.
pub const INTROSPECTION_QUERY: &str = r#"
query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types {
      kind
      name
      description
      fields(includeDeprecated: true) {
        name
        description
      }
    }
  }
}
"#;

/// GraphQL client built on top of `HttpClient`.
#[derive(Clone)]
pub struct GraphQlClient {
    http: HttpClient,
}

impl GraphQlClient {
    pub fn new(secrets: Option<Arc<dyn SecretStore>>) -> Self {
        Self {
            http: HttpClient::new(secrets),
        }
    }

    /// Execute an introspection query against a GraphQL endpoint to fetch its schema.
    pub async fn introspect(&self, mut request: ApiRequest) -> Result<ApiResponse, NetError> {
        request.protocol = Protocol::Graphql;
        request.method = HttpMethod::Post;
        request.body = RequestBody::Graphql {
            query: INTROSPECTION_QUERY.to_string(),
            variables: None,
            operation_name: Some("IntrospectionQuery".to_string()),
        };
        self.execute(request).await
    }
}

#[async_trait]
impl ProtocolClient for GraphQlClient {
    async fn execute(&self, mut request: ApiRequest) -> Result<ApiResponse, NetError> {
        request.protocol = Protocol::Graphql;
        request.method = HttpMethod::Post;

        // If the user passed a raw or JSON body, wrap it cleanly if needed
        if let RequestBody::Raw { content, .. } = &request.body {
            request.body = RequestBody::Graphql {
                query: content.clone(),
                variables: None,
                operation_name: None,
            };
        }

        self.http.execute_http(request).await
    }

    fn protocol(&self) -> Protocol {
        Protocol::Graphql
    }
}
