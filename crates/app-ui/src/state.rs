use chrono::Utc;
use core_db::{
    ApiKeyLocation, AuthConfig, Collection, Database, Environment, HistoryEntry, HistoryFilter,
    HistoryPage, KeyValue, OsKeyringStore, Protocol, SavedRequest, SecretStore, UrlSuggestion,
};
use core_export::SnippetLanguage;
use core_net::{
    apply_extractors, evaluate_assertions, run_collection, ApiRequest, ApiResponse, AssertionOp,
    AssertionResult, AssertionRule, CollectionRunReport, HttpMethod, MultiProtocolClient,
    RequestBody, RunnerStep, SseEvent, VariableExtractor, WebSocketSession, WsDirection,
    WsLogMessage,
};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestTab {
    Params,
    Headers,
    Auth,
    Body,
    Tests,
    Env,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseTab {
    Body,
    Headers,
    Cookies,
    Timeline,
    Tests,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    None,
    Json,
    FormUrlEncoded,
    FormData,
    Raw,
    Graphql,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthKind {
    None,
    Bearer,
    Basic,
    ApiKey,
    OAuth2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveField {
    Url,
    Body,
    AuthPrimary,
    AuthSecondary,
    HistorySearch,
    ResponseSearch,
    ProxyUrl,
    WsMessage,
    EnvKey(usize),
    EnvValue(usize),
    ParamKey(usize),
    ParamValue(usize),
    HeaderKey(usize),
    HeaderValue(usize),
    AssertionTarget(usize),
    AssertionExpected(usize),
    ExtractorPath(usize),
    ExtractorVar(usize),
}

/// Text input with real cursor + selection anchor for mouse drag highlighting & clipboard copy/cut/paste.
#[derive(Debug, Clone)]
pub struct UrlInputState {
    pub text: String,
    pub cursor: usize,
    pub anchor: Option<usize>,
    pub is_dragging: bool,
}

impl UrlInputState {
    pub fn new(initial: impl Into<String>) -> Self {
        let text = initial.into();
        let len = text.chars().count();
        Self {
            text,
            cursor: len,
            anchor: None,
            is_dragging: false,
        }
    }

    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn set_text(&mut self, value: String) {
        self.cursor = value.chars().count();
        self.anchor = None;
        self.text = value;
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else {
            Some((anchor.min(self.cursor), anchor.max(self.cursor)))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        let s: String = self.text.chars().skip(start).take(end - start).collect();
        Some(s)
    }

    pub fn select_all(&mut self) {
        let len = self.char_len();
        if len > 0 {
            self.anchor = Some(0);
            self.cursor = len;
        }
    }

    fn char_to_byte_idx(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.text.len())
    }

    pub fn replace_selection(&mut self, insert: &str) {
        if let Some((start, end)) = self.selection_range() {
            let b_start = self.char_to_byte_idx(start);
            let b_end = self.char_to_byte_idx(end);
            self.text.replace_range(b_start..b_end, insert);
            self.cursor = start + insert.chars().count();
            self.anchor = None;
        } else {
            let b_pos = self.char_to_byte_idx(self.cursor);
            self.text.insert_str(b_pos, insert);
            self.cursor += insert.chars().count();
        }
    }

    pub fn backspace(&mut self) {
        if self.selection_range().is_some() {
            self.replace_selection("");
        } else if self.cursor > 0 {
            let b_start = self.char_to_byte_idx(self.cursor - 1);
            let b_end = self.char_to_byte_idx(self.cursor);
            self.text.replace_range(b_start..b_end, "");
            self.cursor -= 1;
        }
    }

    pub fn delete(&mut self) {
        if self.selection_range().is_some() {
            self.replace_selection("");
        } else if self.cursor < self.char_len() {
            let b_start = self.char_to_byte_idx(self.cursor);
            let b_end = self.char_to_byte_idx(self.cursor + 1);
            self.text.replace_range(b_start..b_end, "");
        }
    }

    pub fn move_left(&mut self, extend_selection: bool) {
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
            self.cursor = self.cursor.saturating_sub(1);
        } else if let Some((start, _)) = self.selection_range() {
            self.cursor = start;
            self.anchor = None;
        } else {
            self.cursor = self.cursor.saturating_sub(1);
        }
    }

    pub fn move_right(&mut self, extend_selection: bool) {
        let len = self.char_len();
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
            self.cursor = (self.cursor + 1).min(len);
        } else if let Some((_, end)) = self.selection_range() {
            self.cursor = end;
            self.anchor = None;
        } else {
            self.cursor = (self.cursor + 1).min(len);
        }
    }

    pub fn move_home(&mut self, extend_selection: bool) {
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = 0;
    }

    pub fn move_end(&mut self, extend_selection: bool) {
        if extend_selection {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = self.char_len();
    }

    pub fn set_cursor_from_click(&mut self, idx: usize, shift: bool) {
        let clamped = idx.min(self.char_len());
        if shift {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
            self.cursor = clamped;
        } else {
            self.cursor = clamped;
            self.anchor = Some(clamped);
            self.is_dragging = true;
        }
    }

    pub fn update_drag(&mut self, idx: usize) {
        if self.is_dragging {
            self.cursor = idx.min(self.char_len());
        }
    }

    pub fn end_drag(&mut self) {
        self.is_dragging = false;
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn split_for_render(&self) -> (String, String, String) {
        if let Some((start, end)) = self.selection_range() {
            let b_start = self.char_to_byte_idx(start);
            let b_end = self.char_to_byte_idx(end);
            (
                self.text[..b_start].to_string(),
                self.text[b_start..b_end].to_string(),
                self.text[b_end..].to_string(),
            )
        } else {
            (self.text.clone(), String::new(), String::new())
        }
    }
}

/// Independent state for each open request tab (Postman/Bruno multi-tab workflow).
pub struct RequestSession {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub method: HttpMethod,
    pub url_input: UrlInputState,
    pub request_tab: RequestTab,
    pub params: Vec<KeyValue>,
    pub headers: Vec<KeyValue>,
    pub auth_kind: AuthKind,
    pub auth_primary: String,
    pub auth_secondary: String,
    pub body_kind: BodyKind,
    pub body_text: String,

    // Assertions & Variable Extractors
    pub assertions: Vec<AssertionRule>,
    pub extractors: Vec<VariableExtractor>,
    pub assertion_results: Vec<AssertionResult>,

    // Response State
    pub is_loading: bool,
    pub response: Option<ApiResponse>,
    pub last_error: Option<String>,
    pub response_expanded: bool,
    pub response_tab: ResponseTab,
    pub response_search: String,
    pub response_minified: bool,
    pub response_scroll_offset: usize,
    pub snippet_lang: SnippetLanguage,

    // Live WebSocket / SSE Streaming State
    pub ws_session: Option<WebSocketSession>,
    pub sse_rx: Option<flume::Receiver<SseEvent>>,
    pub live_messages: Vec<WsLogMessage>,
    pub ws_draft: String,
}

impl RequestSession {
    pub fn new(initial_url: &str) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: "Nueva petición".to_string(),
            protocol: Protocol::Http,
            method: HttpMethod::Get,
            url_input: UrlInputState::new(initial_url),
            request_tab: RequestTab::Params,
            params: vec![KeyValue::new("", "")],
            headers: vec![KeyValue::new("Accept", "application/json")],
            auth_kind: AuthKind::None,
            auth_primary: String::new(),
            auth_secondary: String::new(),
            body_kind: BodyKind::None,
            body_text: String::new(),
            assertions: vec![AssertionRule {
                target: "status".into(),
                op: AssertionOp::Equals,
                expected: "200".into(),
            }],
            extractors: Vec::new(),
            assertion_results: Vec::new(),
            is_loading: false,
            response: None,
            last_error: None,
            response_expanded: false,
            response_tab: ResponseTab::Body,
            response_search: String::new(),
            response_minified: false,
            response_scroll_offset: 0,
            snippet_lang: SnippetLanguage::Curl,
            ws_session: None,
            sse_rx: None,
            live_messages: Vec::new(),
            ws_draft: String::new(),
        }
    }

    pub fn short_label(&self) -> String {
        let raw = self.url_input.text.trim();
        if raw.is_empty() {
            return self.name.clone();
        }
        let stripped = raw
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        if stripped.chars().count() > 22 {
            let truncated: String = stripped.chars().take(21).collect();
            format!("{}…", truncated)
        } else {
            stripped.to_string()
        }
    }

    pub fn to_saved_request(&self, collection_id: Option<String>) -> SavedRequest {
        SavedRequest {
            id: self.id.clone(),
            collection_id,
            name: self.short_label(),
            protocol: self.protocol,
            method: self.method.as_str().to_string(),
            url: self.url_input.text.trim().to_string(),
            headers: self.headers.clone(),
            auth_config: AuthConfig::None,
            body: if self.body_text.is_empty() {
                None
            } else {
                Some(self.body_text.as_bytes().to_vec())
            },
            updated_at: Utc::now().timestamp(),
        }
    }
}

pub enum AsyncResult {
    RequestFinished {
        tab_id: String,
        response: Result<ApiResponse, String>,
        executed_url: String,
        protocol: Protocol,
        method: HttpMethod,
    },
    WsConnected {
        tab_id: String,
        result: Result<WebSocketSession, String>,
    },
    SseConnected {
        tab_id: String,
        result: Result<flume::Receiver<SseEvent>, String>,
    },
    CollectionRunFinished(CollectionRunReport),
    UpdateAvailable(String),
}

#[derive(Debug, Clone)]
pub struct UndoToast {
    pub message: String,
    pub deleted_entries: Vec<HistoryEntry>,
    pub created_at: Instant,
    pub duration: Duration,
}

impl UndoToast {
    pub fn remaining_fraction(&self) -> f32 {
        let elapsed = self.created_at.elapsed().as_secs_f32();
        let total = self.duration.as_secs_f32();
        (1.0 - elapsed / total).clamp(0.0, 1.0)
    }

    pub fn is_expired(&self) -> bool {
        self.created_at.elapsed() >= self.duration
    }
}

#[derive(Debug, Clone)]
pub enum DeleteConfirmation {
    Selected(Vec<String>),
    All,
}

pub struct AppState {
    pub db: Database,
    pub secrets: Arc<dyn SecretStore>,
    pub net: MultiProtocolClient,
    pub rt: Arc<tokio::runtime::Runtime>,
    pub tx_results: flume::Sender<AsyncResult>,
    pub rx_results: flume::Receiver<AsyncResult>,

    // Theme & View Modes
    pub dark_mode: bool,
    pub compact_mode: bool,
    pub show_history_view: bool,
    pub show_sidebar: bool,

    // Dropdowns
    pub protocol_dropdown_open: bool,
    pub method_dropdown_open: bool,

    // Multi-Tab Sessions
    pub tabs: Vec<RequestSession>,
    pub active_tab_idx: usize,
    pub active_field: ActiveField,

    // Collections & Runner
    pub collections: Vec<Collection>,
    pub saved_requests: Vec<SavedRequest>,
    pub active_collection_id: Option<String>,
    pub runner_report: Option<CollectionRunReport>,
    pub is_running_collection: bool,

    // Environments (`{{var}}`)
    pub environments: Vec<Environment>,
    pub active_env_idx: usize,
    pub env_rows: Vec<KeyValue>,

    // Network Settings
    pub accept_invalid_certs: bool,
    pub timeout_secs: u64,
    pub proxy_url: String,

    // FTS5 Autocomplete
    pub suggestions: Vec<UrlSuggestion>,
    pub show_suggestions: bool,

    // History Table State (30 rows/page, search, multi-select, scroll)
    pub history_filter: HistoryFilter,
    pub history_page: HistoryPage,
    pub selected_history_ids: HashSet<String>,
    pub history_scroll_offset: usize,

    // Safe Deletion & Banner
    pub confirm_delete: Option<DeleteConfirmation>,
    pub undo_toast: Option<UndoToast>,
    pub status_banner: Option<String>,
}

impl AppState {
    pub fn new(db: Database, rt: Arc<tokio::runtime::Runtime>) -> Self {
        let secrets: Arc<dyn SecretStore> = Arc::new(OsKeyringStore::default());
        let net = MultiProtocolClient::new(Some(secrets.clone()));
        let (tx_results, rx_results) = flume::unbounded();

        let history_filter = HistoryFilter::with_default_pagination();
        let history_page = db.query_history(&history_filter).unwrap_or(HistoryPage {
            items: Vec::new(),
            total_count: 0,
            page: 0,
            page_size: 30,
        });

        let mut collections = db.list_collections().unwrap_or_default();
        if collections.is_empty() {
            let default_col = Collection {
                id: "col-default".to_string(),
                name: "Mi Colección".to_string(),
                created_at: Utc::now().timestamp(),
            };
            let _ = db.upsert_collection(&default_col);
            collections.push(default_col);
        }
        let active_collection_id = collections.first().map(|c| c.id.clone());
        let saved_requests = db
            .list_requests(active_collection_id.as_deref())
            .unwrap_or_default();

        let mut environments = db.list_environments().unwrap_or_default();
        if environments.is_empty() {
            let mut dev_vars = BTreeMap::new();
            dev_vars.insert("base_url".into(), "https://fotomagic.arc03.online".into());
            let dev_env = Environment {
                id: "env-dev".to_string(),
                name: "Dev".to_string(),
                variables: dev_vars,
            };
            let _ = db.upsert_environment(&dev_env);
            environments.push(dev_env);
        }
        let env_rows = environments
            .first()
            .map(|e| {
                e.variables
                    .iter()
                    .map(|(k, v)| KeyValue::new(k, v))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        Self {
            db,
            secrets,
            net,
            rt,
            tx_results,
            rx_results,
            dark_mode: true,
            compact_mode: true,
            show_history_view: false,
            show_sidebar: false,
            protocol_dropdown_open: false,
            method_dropdown_open: false,
            tabs: vec![RequestSession::new(
                "https://fotomagic.arc03.online/api/health",
            )],
            active_tab_idx: 0,
            active_field: ActiveField::Url,
            collections,
            saved_requests,
            active_collection_id,
            runner_report: None,
            is_running_collection: false,
            environments,
            active_env_idx: 0,
            env_rows,
            accept_invalid_certs: true,
            timeout_secs: 30,
            proxy_url: String::new(),
            suggestions: Vec::new(),
            show_suggestions: false,
            history_filter,
            history_page,
            selected_history_ids: HashSet::new(),
            history_scroll_offset: 0,
            confirm_delete: None,
            undo_toast: None,
            status_banner: None,
        }
    }

    pub fn tab(&self) -> &RequestSession {
        &self.tabs[self.active_tab_idx.min(self.tabs.len().saturating_sub(1))]
    }

    pub fn tab_mut(&mut self) -> &mut RequestSession {
        let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
        &mut self.tabs[idx]
    }

    pub fn add_tab(&mut self) {
        self.tabs.push(RequestSession::new(""));
        self.active_tab_idx = self.tabs.len() - 1;
        self.active_field = ActiveField::Url;
    }

    pub fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab_idx >= self.tabs.len() {
            self.active_tab_idx = self.tabs.len() - 1;
        }
    }

    pub fn close_dropdowns(&mut self) {
        self.protocol_dropdown_open = false;
        self.method_dropdown_open = false;
    }

    pub fn active_env_map(&self) -> BTreeMap<String, String> {
        let mut map = BTreeMap::new();
        for kv in &self.env_rows {
            if kv.enabled && !kv.key.trim().is_empty() {
                map.insert(kv.key.trim().to_string(), kv.value.clone());
            }
        }
        map
    }

    pub fn persist_active_env(&mut self) {
        let vars = self.active_env_map();
        if let Some(env) = self.environments.get_mut(self.active_env_idx) {
            env.variables = vars;
            let _ = self.db.upsert_environment(env);
        }
    }

    pub fn refresh_collections(&mut self) {
        if let Ok(cols) = self.db.list_collections() {
            self.collections = cols;
        }
        if let Ok(reqs) = self.db.list_requests(self.active_collection_id.as_deref()) {
            self.saved_requests = reqs;
        }
    }

    pub fn save_current_request(&mut self) {
        let col_id = self.active_collection_id.clone();
        let saved = self.tab().to_saved_request(col_id);
        if self.db.upsert_request(&saved).is_ok() {
            self.refresh_collections();
            self.status_banner = Some(format!("Guardado: {}", saved.name));
        }
    }

    pub fn load_saved_request(&mut self, req: &SavedRequest) {
        let tab = self.tab_mut();
        tab.id = req.id.clone();
        tab.name = req.name.clone();
        tab.protocol = req.protocol;
        tab.method = HttpMethod::from_str_lossy(&req.method);
        tab.url_input.set_text(req.url.clone());
        tab.headers = if req.headers.is_empty() {
            vec![KeyValue::new("Accept", "application/json")]
        } else {
            req.headers.clone()
        };
        if let Some(ref b) = req.body {
            if let Ok(s) = std::str::from_utf8(b) {
                tab.body_text = s.to_string();
                tab.body_kind = BodyKind::Json;
            }
        } else {
            tab.body_text.clear();
            tab.body_kind = BodyKind::None;
        }
        self.show_history_view = false;
    }

    pub fn delete_saved_request(&mut self, id: &str) {
        if self.db.delete_request(id).is_ok() {
            self.refresh_collections();
        }
    }

    pub fn run_active_collection(&mut self) {
        if self.is_running_collection || self.saved_requests.is_empty() {
            return;
        }
        self.is_running_collection = true;
        self.runner_report = None;

        let steps: Vec<RunnerStep> = self
            .saved_requests
            .iter()
            .cloned()
            .map(|r| RunnerStep {
                request: r,
                assertions: vec![AssertionRule {
                    target: "status".into(),
                    op: AssertionOp::LessThan,
                    expected: "400".into(),
                }],
                extractors: Vec::new(),
            })
            .collect();

        let client = self.net.clone();
        let env = self.active_env_map();
        let timeout = Duration::from_secs(self.timeout_secs.max(1));
        let accept_invalid = self.accept_invalid_certs;
        let proxy = if self.proxy_url.trim().is_empty() {
            None
        } else {
            Some(self.proxy_url.trim().to_string())
        };
        let tx = self.tx_results.clone();

        self.rt.spawn(async move {
            let report =
                run_collection(&client, &steps, env, timeout, accept_invalid, proxy).await;
            let _ = tx.send(AsyncResult::CollectionRunFinished(report));
        });
    }

    /// Smart paste: if user pastes a `curl ...` command, auto-parse into current tab!
    pub fn try_import_curl(&mut self, raw: &str) -> bool {
        let trimmed = raw.trim();
        if !trimmed.starts_with("curl ") && !trimmed.starts_with("curl\t") {
            return false;
        }
        if let Ok(parsed) = core_export::from_curl(trimmed) {
            self.load_saved_request(&parsed);
            self.status_banner = Some("cURL importado automáticamente".into());
            return true;
        }
        false
    }

    pub fn refresh_suggestions(&mut self) {
        let query = self.tab().url_input.text.clone();
        if let Ok(list) = self.db.autocomplete_urls(&query, 6) {
            self.suggestions = list;
            self.show_suggestions =
                !self.suggestions.is_empty() && self.active_field == ActiveField::Url;
        }
    }

    pub fn refresh_history(&mut self) {
        if let Ok(page) = self.db.query_history(&self.history_filter) {
            self.history_page = page;
        }
    }

    pub fn remove_param(&mut self, idx: usize) {
        let tab = self.tab_mut();
        if idx < tab.params.len() {
            tab.params.remove(idx);
        }
        if matches!(
            self.active_field,
            ActiveField::ParamKey(_) | ActiveField::ParamValue(_)
        ) {
            self.active_field = ActiveField::Url;
        }
    }

    pub fn remove_header(&mut self, idx: usize) {
        let tab = self.tab_mut();
        if idx < tab.headers.len() {
            tab.headers.remove(idx);
        }
        if matches!(
            self.active_field,
            ActiveField::HeaderKey(_) | ActiveField::HeaderValue(_)
        ) {
            self.active_field = ActiveField::Url;
        }
    }

    pub fn send_request(&mut self) {
        let protocol = self.tab().protocol;
        let url_raw = self.tab().url_input.text.trim().to_string();
        if self.tab().is_loading || url_raw.is_empty() {
            return;
        }

        self.show_suggestions = false;
        self.close_dropdowns();

        // Live WebSocket connection
        if protocol == Protocol::Ws {
            let tab_id = self.tab().id.clone();
            let env = self.active_env_map();
            let url = core_net::interpolate_vars(&url_raw, &env);
            self.tab_mut().is_loading = true;
            self.tab_mut().last_error = None;
            let client = self.net.clone();
            let tx = self.tx_results.clone();
            self.rt.spawn(async move {
                let res = client
                    .websocket()
                    .connect_live(&url)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncResult::WsConnected {
                    tab_id,
                    result: res,
                });
            });
            return;
        }

        // Live SSE stream
        if protocol == Protocol::Sse {
            let tab_id = self.tab().id.clone();
            let env = self.active_env_map();
            let url = core_net::interpolate_vars(&url_raw, &env);
            let accept_invalid = self.accept_invalid_certs;
            self.tab_mut().is_loading = true;
            self.tab_mut().last_error = None;
            let client = self.net.clone();
            let tx = self.tx_results.clone();
            self.rt.spawn(async move {
                let res = client
                    .sse()
                    .stream_events(&url, accept_invalid)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AsyncResult::SseConnected {
                    tab_id,
                    result: res,
                });
            });
            return;
        }

        let env_variables = self.active_env_map();
        let timeout = Duration::from_secs(self.timeout_secs.max(1));
        let accept_invalid_certs = self.accept_invalid_certs;
        let proxy_url = if self.proxy_url.trim().is_empty() {
            None
        } else {
            Some(self.proxy_url.trim().to_string())
        };

        let (auth_config, inline_secret) = self.build_auth_and_save_secret();

        let tab = self.tab_mut();
        tab.is_loading = true;
        tab.last_error = None;
        tab.response_scroll_offset = 0;

        let tab_id = tab.id.clone();
        let method = tab.method;
        let body = if matches!(method, HttpMethod::Get | HttpMethod::Head) {
            RequestBody::None
        } else {
            match tab.body_kind {
                BodyKind::None => RequestBody::None,
                BodyKind::Json => RequestBody::Json(tab.body_text.clone()),
                BodyKind::FormUrlEncoded => RequestBody::FormUrlEncoded(tab.params.clone()),
                BodyKind::FormData => RequestBody::FormData(tab.params.clone()),
                BodyKind::Raw => RequestBody::Raw {
                    content_type: "text/plain".to_string(),
                    content: tab.body_text.clone(),
                },
                BodyKind::Graphql => RequestBody::Graphql {
                    query: tab.body_text.clone(),
                    variables: None,
                    operation_name: None,
                },
            }
        };

        let request = ApiRequest {
            protocol,
            method,
            url: url_raw.clone(),
            params: tab.params.clone(),
            headers: tab.headers.clone(),
            auth: auth_config,
            inline_secret,
            body,
            env_variables,
            timeout,
            accept_invalid_certs,
            follow_redirects: true,
            proxy_url,
        };

        let client = self.net.clone();
        let tx = self.tx_results.clone();

        self.rt.spawn(async move {
            let res = client.execute(request).await.map_err(|e| {
                let mut msg = e.to_string();
                let mut src = std::error::Error::source(&e);
                while let Some(cause) = src {
                    msg.push_str(&format!("\nCausa: {}", cause));
                    src = cause.source();
                }
                msg
            });
            let _ = tx.send(AsyncResult::RequestFinished {
                tab_id,
                response: res,
                executed_url: url_raw,
                protocol,
                method,
            });
        });
    }

    pub fn send_ws_message(&mut self) {
        let msg = self.tab().ws_draft.trim().to_string();
        if msg.is_empty() {
            return;
        }
        if let Some(ref ws) = self.tab().ws_session {
            let _ = ws.tx_outgoing.send(msg);
            self.tab_mut().ws_draft.clear();
        }
    }

    fn build_auth_and_save_secret(&self) -> (AuthConfig, Option<String>) {
        let tab = self.tab();
        match tab.auth_kind {
            AuthKind::None => (AuthConfig::None, None),
            AuthKind::Bearer => {
                let key_ref = "last_bearer_token".to_string();
                if !tab.auth_primary.is_empty() {
                    let _ = self.secrets.set_secret(&key_ref, &tab.auth_primary);
                }
                (
                    AuthConfig::Bearer {
                        secret_ref: key_ref,
                    },
                    Some(tab.auth_primary.clone()),
                )
            }
            AuthKind::Basic => {
                let key_ref = format!("basic_{}", tab.auth_primary);
                if !tab.auth_secondary.is_empty() {
                    let _ = self.secrets.set_secret(&key_ref, &tab.auth_secondary);
                }
                (
                    AuthConfig::Basic {
                        username: tab.auth_primary.clone(),
                        password_secret_ref: key_ref,
                    },
                    Some(tab.auth_secondary.clone()),
                )
            }
            AuthKind::ApiKey => {
                let header_name = if tab.auth_primary.trim().is_empty() {
                    "X-API-Key".to_string()
                } else {
                    tab.auth_primary.trim().to_string()
                };
                let key_ref = format!("apikey_{}", header_name);
                if !tab.auth_secondary.is_empty() {
                    let _ = self.secrets.set_secret(&key_ref, &tab.auth_secondary);
                }
                (
                    AuthConfig::ApiKey {
                        header_or_query_name: header_name,
                        location: ApiKeyLocation::Header,
                        secret_ref: key_ref,
                    },
                    Some(tab.auth_secondary.clone()),
                )
            }
            AuthKind::OAuth2 => {
                let key_ref = "last_oauth2_token".to_string();
                if !tab.auth_primary.is_empty() {
                    let _ = self.secrets.set_secret(&key_ref, &tab.auth_primary);
                }
                (
                    AuthConfig::OAuth2 {
                        token_url: String::new(),
                        client_id: String::new(),
                        secret_ref: key_ref,
                        scope: None,
                    },
                    Some(tab.auth_primary.clone()),
                )
            }
        }
    }

    pub fn poll_async_results(&mut self) -> bool {
        let mut changed = false;

        // Poll live WebSocket & SSE messages for all open tabs
        for tab in &mut self.tabs {
            if let Some(ref ws) = tab.ws_session {
                while let Ok(msg) = ws.rx_incoming.try_recv() {
                    tab.live_messages.push(msg);
                    if tab.live_messages.len() > 200 {
                        tab.live_messages.remove(0);
                    }
                    changed = true;
                }
            }
            if let Some(ref rx) = tab.sse_rx {
                while let Ok(ev) = rx.try_recv() {
                    let label = ev.event.unwrap_or_else(|| "message".into());
                    tab.live_messages.push(WsLogMessage {
                        timestamp: Utc::now().timestamp_millis(),
                        direction: WsDirection::Received,
                        payload: format!("[{}] {}", label, ev.data),
                    });
                    if tab.live_messages.len() > 200 {
                        tab.live_messages.remove(0);
                    }
                    changed = true;
                }
            }
        }

        while let Ok(msg) = self.rx_results.try_recv() {
            changed = true;
            match msg {
                AsyncResult::RequestFinished {
                    tab_id,
                    response,
                    executed_url,
                    protocol,
                    method,
                } => {
                    let mut extracted_updates: Vec<(String, String)> = Vec::new();
                    let mut env_map = self.active_env_map();

                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.is_loading = false;
                        match response {
                            Ok(resp) => {
                                let entry = HistoryEntry {
                                    id: Uuid::new_v4().to_string(),
                                    protocol,
                                    method: method.as_str().to_string(),
                                    url: executed_url,
                                    status_code: Some(resp.status_code as i32),
                                    duration_ms: Some(resp.timings.total_ms.round() as i64),
                                    timings: Some(resp.timings),
                                    response_size_bytes: Some(resp.size_bytes as i64),
                                    response_headers: resp.headers.clone(),
                                    response_body: Some(resp.body.clone()),
                                    executed_at: Utc::now().timestamp(),
                                };
                                let _ = self.db.insert_history(&entry);

                                tab.assertion_results =
                                    evaluate_assertions(&resp, &tab.assertions);
                                extracted_updates =
                                    apply_extractors(&resp, &tab.extractors, &mut env_map);
                                tab.response = Some(resp);
                            }
                            Err(err) => {
                                tab.last_error = Some(err);
                                tab.response = None;
                                tab.assertion_results.clear();
                            }
                        }
                    }

                    if !extracted_updates.is_empty() {
                        for (k, v) in &extracted_updates {
                            if let Some(row) = self.env_rows.iter_mut().find(|r| r.key == *k) {
                                row.value = v.clone();
                            } else {
                                self.env_rows.push(KeyValue::new(k, v));
                            }
                        }
                        self.persist_active_env();
                        self.status_banner = Some(format!(
                            "{} variable(s) extraída(s) al entorno",
                            extracted_updates.len()
                        ));
                    }
                    self.refresh_history();
                }
                AsyncResult::WsConnected { tab_id, result } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.is_loading = false;
                        match result {
                            Ok(session) => {
                                tab.ws_session = Some(session);
                                tab.response_expanded = true;
                            }
                            Err(e) => tab.last_error = Some(e),
                        }
                    }
                }
                AsyncResult::SseConnected { tab_id, result } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.is_loading = false;
                        match result {
                            Ok(rx) => {
                                tab.sse_rx = Some(rx);
                                tab.live_messages.push(WsLogMessage {
                                    timestamp: Utc::now().timestamp_millis(),
                                    direction: WsDirection::System,
                                    payload: "SSE stream conectado".into(),
                                });
                                tab.response_expanded = true;
                            }
                            Err(e) => tab.last_error = Some(e),
                        }
                    }
                }
                AsyncResult::CollectionRunFinished(report) => {
                    self.is_running_collection = false;
                    self.status_banner = Some(format!(
                        "Runner: {}/{} OK ({:.0} ms)",
                        report.passed_count(),
                        report.steps.len(),
                        report.total_duration_ms
                    ));
                    self.runner_report = Some(report);
                }
                AsyncResult::UpdateAvailable(ver) => {
                    self.status_banner = Some(format!("v{} disponible", ver));
                }
            }
        }

        if let Some(ref toast) = self.undo_toast {
            if toast.is_expired() {
                self.undo_toast = None;
                changed = true;
            }
        }

        changed
    }

    pub fn request_delete_history(&mut self, ids: Vec<String>) {
        if !ids.is_empty() {
            self.confirm_delete = Some(DeleteConfirmation::Selected(ids));
        }
    }

    pub fn request_delete_all_history(&mut self) {
        if self.history_page.total_count > 0 {
            self.confirm_delete = Some(DeleteConfirmation::All);
        }
    }

    /// Toggle selecting ALL history records across ALL pages (ignores pagination).
    pub fn toggle_select_all_history(&mut self) {
        let total = self.history_page.total_count;
        if total == 0 {
            self.selected_history_ids.clear();
            return;
        }
        if self.selected_history_ids.len() >= total {
            self.selected_history_ids.clear();
        } else if let Ok(all_ids) = self.db.list_all_history_ids() {
            self.selected_history_ids = all_ids.into_iter().collect();
        }
    }

    pub fn confirm_delete_action(&mut self) {
        let Some(action) = self.confirm_delete.take() else {
            return;
        };
        let result = match action {
            DeleteConfirmation::Selected(ids) => {
                for id in &ids {
                    self.selected_history_ids.remove(id);
                }
                self.db.delete_history_entries(&ids)
            }
            DeleteConfirmation::All => {
                self.selected_history_ids.clear();
                self.history_filter.page = 0;
                self.db.delete_all_history()
            }
        };

        if let Ok(deleted) = result {
            let count = deleted.len();
            if count > 0 {
                self.undo_toast = Some(UndoToast {
                    message: format!("{} registro(s) eliminados", count),
                    deleted_entries: deleted,
                    created_at: Instant::now(),
                    duration: Duration::from_secs(10),
                });
            }
            self.refresh_history();
        }
    }

    pub fn undo_delete(&mut self) {
        if let Some(toast) = self.undo_toast.take() {
            for entry in &toast.deleted_entries {
                let _ = self.db.insert_history(entry);
            }
            self.refresh_history();
        }
    }

    pub fn non_url_field_mut(&mut self) -> Option<&mut String> {
        let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
        match self.active_field {
            ActiveField::Url => None,
            ActiveField::Body => Some(&mut self.tabs[idx].body_text),
            ActiveField::AuthPrimary => Some(&mut self.tabs[idx].auth_primary),
            ActiveField::AuthSecondary => Some(&mut self.tabs[idx].auth_secondary),
            ActiveField::ResponseSearch => Some(&mut self.tabs[idx].response_search),
            ActiveField::WsMessage => Some(&mut self.tabs[idx].ws_draft),
            ActiveField::ProxyUrl => Some(&mut self.proxy_url),
            ActiveField::HistorySearch => {
                if self.history_filter.search.is_none() {
                    self.history_filter.search = Some(String::new());
                }
                self.history_filter.search.as_mut()
            }
            ActiveField::EnvKey(i) => self.env_rows.get_mut(i).map(|kv| &mut kv.key),
            ActiveField::EnvValue(i) => self.env_rows.get_mut(i).map(|kv| &mut kv.value),
            ActiveField::ParamKey(i) => self.tabs[idx].params.get_mut(i).map(|kv| &mut kv.key),
            ActiveField::ParamValue(i) => self.tabs[idx].params.get_mut(i).map(|kv| &mut kv.value),
            ActiveField::HeaderKey(i) => self.tabs[idx].headers.get_mut(i).map(|kv| &mut kv.key),
            ActiveField::HeaderValue(i) => {
                self.tabs[idx].headers.get_mut(i).map(|kv| &mut kv.value)
            }
            ActiveField::AssertionTarget(i) => self.tabs[idx]
                .assertions
                .get_mut(i)
                .map(|a| &mut a.target),
            ActiveField::AssertionExpected(i) => self.tabs[idx]
                .assertions
                .get_mut(i)
                .map(|a| &mut a.expected),
            ActiveField::ExtractorPath(i) => self.tabs[idx]
                .extractors
                .get_mut(i)
                .map(|e| &mut e.json_path),
            ActiveField::ExtractorVar(i) => {
                self.tabs[idx].extractors.get_mut(i).map(|e| &mut e.env_var)
            }
        }
    }
}
