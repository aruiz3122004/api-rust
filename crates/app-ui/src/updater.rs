use serde::Deserialize;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub release_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
}

/// Optional zero-server update check against public GitHub Releases API (no telemetry).
pub async fn check_github_release(repo_slug: &str) -> Option<UpdateInfo> {
    let url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        repo_slug
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .user_agent(format!("api-rust/{}", CURRENT_VERSION))
        .build()
        .ok()?;

    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let release: GithubRelease = resp.json().await.ok()?;
    let latest = release.tag_name.trim_start_matches('v').to_string();
    if latest != CURRENT_VERSION {
        Some(UpdateInfo {
            latest_version: latest,
            release_url: release.html_url,
        })
    } else {
        None
    }
}
