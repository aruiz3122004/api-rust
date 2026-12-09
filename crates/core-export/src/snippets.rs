use crate::curl::to_curl;
use core_db::SavedRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetLanguage {
    Curl,
    JavaScriptFetch,
    RustReqwest,
    GoNetHttp,
    PythonRequests,
}

impl SnippetLanguage {
    pub fn label(&self) -> &'static str {
        match self {
            SnippetLanguage::Curl => "cURL",
            SnippetLanguage::JavaScriptFetch => "fetch (JS)",
            SnippetLanguage::RustReqwest => "Rust",
            SnippetLanguage::GoNetHttp => "Go",
            SnippetLanguage::PythonRequests => "Python",
        }
    }

    pub fn all() -> &'static [SnippetLanguage] {
        &[
            SnippetLanguage::Curl,
            SnippetLanguage::JavaScriptFetch,
            SnippetLanguage::RustReqwest,
            SnippetLanguage::GoNetHttp,
            SnippetLanguage::PythonRequests,
        ]
    }
}

/// Generate a ready-to-paste client code snippet for the given request in multiple languages.
pub fn generate_snippet(req: &SavedRequest, lang: SnippetLanguage) -> String {
    match lang {
        SnippetLanguage::Curl => to_curl(req),
        SnippetLanguage::JavaScriptFetch => to_js_fetch(req),
        SnippetLanguage::RustReqwest => to_rust_reqwest(req),
        SnippetLanguage::GoNetHttp => to_go_http(req),
        SnippetLanguage::PythonRequests => to_python_requests(req),
    }
}

fn body_utf8(req: &SavedRequest) -> Option<&str> {
    req.body
        .as_deref()
        .and_then(|b| std::str::from_utf8(b).ok())
        .filter(|s| !s.trim().is_empty())
}

fn to_js_fetch(req: &SavedRequest) -> String {
    let mut out = format!("const response = await fetch(\"{}\", {{\n", req.url);
    out.push_str(&format!("  method: \"{}\",\n", req.method.to_ascii_uppercase()));

    let active_headers: Vec<_> = req
        .headers
        .iter()
        .filter(|h| h.enabled && !h.key.is_empty())
        .collect();
    if !active_headers.is_empty() {
        out.push_str("  headers: {\n");
        for h in active_headers {
            out.push_str(&format!("    \"{}\": \"{}\",\n", h.key, h.value));
        }
        out.push_str("  },\n");
    }

    if let Some(body) = body_utf8(req) {
        out.push_str(&format!("  body: JSON.stringify({}),\n", body));
    }

    out.push_str("});\nconst data = await response.json();\nconsole.log(data);");
    out
}

fn to_rust_reqwest(req: &SavedRequest) -> String {
    let method = req.method.to_ascii_lowercase();
    let mut out = String::from("let client = reqwest::Client::new();\n");
    out.push_str(&format!(
        "let res = client.{}(\"{}\")\n",
        method, req.url
    ));
    for h in req.headers.iter().filter(|h| h.enabled && !h.key.is_empty()) {
        out.push_str(&format!("    .header(\"{}\", \"{}\")\n", h.key, h.value));
    }
    if let Some(body) = body_utf8(req) {
        out.push_str(&format!("    .body(r#\"{}\"#)\n", body));
    }
    out.push_str("    .send()\n    .await?;\nprintln!(\"{}\", res.text().await?);");
    out
}

fn to_go_http(req: &SavedRequest) -> String {
    let mut out = String::new();
    if let Some(body) = body_utf8(req) {
        out.push_str(&format!("payload := strings.NewReader(`{}`)\n", body));
        out.push_str(&format!(
            "req, err := http.NewRequest(\"{}\", \"{}\", payload)\n",
            req.method.to_ascii_uppercase(),
            req.url
        ));
    } else {
        out.push_str(&format!(
            "req, err := http.NewRequest(\"{}\", \"{}\", nil)\n",
            req.method.to_ascii_uppercase(),
            req.url
        ));
    }
    out.push_str("if err != nil { panic(err) }\n");
    for h in req.headers.iter().filter(|h| h.enabled && !h.key.is_empty()) {
        out.push_str(&format!("req.Header.Add(\"{}\", \"{}\")\n", h.key, h.value));
    }
    out.push_str("resp, err := http.DefaultClient.Do(req)\nif err != nil { panic(err) }\ndefer resp.Body.Close()");
    out
}

fn to_python_requests(req: &SavedRequest) -> String {
    let method = req.method.to_ascii_lowercase();
    let mut out = String::from("import requests\n\n");
    let active_headers: Vec<_> = req
        .headers
        .iter()
        .filter(|h| h.enabled && !h.key.is_empty())
        .collect();
    if !active_headers.is_empty() {
        out.push_str("headers = {\n");
        for h in active_headers {
            out.push_str(&format!("    \"{}\": \"{}\",\n", h.key, h.value));
        }
        out.push_str("}\n");
    }
    out.push_str(&format!("response = requests.{}(\n    \"{}\",\n", method, req.url));
    if !req.headers.is_empty() {
        out.push_str("    headers=headers,\n");
    }
    if let Some(body) = body_utf8(req) {
        out.push_str(&format!("    data='''{}''',\n", body));
    }
    out.push_str(")\nprint(response.status_code, response.text)");
    out
}
