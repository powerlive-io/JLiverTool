use super::*;
use axum::{http::StatusCode, routing::get, Json, Router};
use serde_json::json;

fn metadata(id: &str, version: &str, index: &str) -> String {
    json!({
        "id": id, "version": version, "index": index,
        "name": "Demo", "author": "Author", "desc": "Example"
    })
    .to_string()
}

fn installed() -> (TempDir, PluginManager, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("demo");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("meta.json"), metadata("demo", "1", "index.html")).unwrap();
    fs::write(path.join("index.html"), "original").unwrap();
    fs::write(path.join("local.txt"), "keep me").unwrap();
    let manager = PluginManager::new();
    manager.load_plugin(path.clone()).unwrap();
    (root, manager, path)
}

fn assert_original(manager: &PluginManager, path: &Path) {
    let plugin = manager.get_plugin("demo").unwrap();
    assert_eq!(plugin.path, path);
    assert_eq!(plugin.meta.version, "1");
    assert_eq!(fs::read_to_string(plugin.index_path()).unwrap(), "original");
    assert_eq!(
        fs::read_to_string(path.join("local.txt")).unwrap(),
        "keep me"
    );
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

// GitHub's version uses a different entry from the installed index.html.
// The last file is nested, so a failure there follows a complete-looking meta/index pair.
async fn stage(
    manager: &PluginManager,
    root: &Path,
    meta: String,
    asset_status: StatusCode,
) -> Result<StagedPlugin> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let api = format!("http://{}", listener.local_addr()?);
    let file = |name: &str| {
        json!({
            "name": name, "type": "file", "path": name,
            "download_url": format!("{api}/{name}")
        })
    };
    let listing = json!([
        file("meta.json"), file("overlay.html"),
        {"name":"assets", "type":"dir", "path":"demo/assets"}
    ]);
    let assets = json!([file("style.css")]);
    let app = Router::new()
        .route(
            "/repos/org/repo/contents/demo",
            get(async move || Json(listing)),
        )
        .route(
            "/repos/org/repo/contents/demo/assets",
            get(async move || Json(assets)),
        )
        .route("/meta.json", get(async move || meta))
        .route("/overlay.html", get(async || "updated"))
        .route("/style.css", get(async move || (asset_status, "body {}")));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let snapshot = manager.plugins.read().unwrap().values().cloned().collect();
    let result = PluginManager::stage_github_plugin(
        "https://github.com/org/repo/tree/feature/branch/demo/",
        root,
        snapshot,
        &api,
        &reqwest::Client::builder().no_proxy().build()?,
    )
    .await;
    server.abort();
    result
}

async fn update(manager: &PluginManager, root: &Path) -> StagedPlugin {
    stage(
        manager,
        root,
        metadata("demo", "2", "overlay.html"),
        StatusCode::OK,
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn local_nested_entry_url_serves_html_with_the_api_before_plugin_scripts() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().to_owned();
    let path = dir.join("demo #1");
    fs::create_dir_all(path.join("pages"))?;
    fs::write(
        path.join("meta.json"),
        metadata("different-id", "1", "./pages/overlay %23.html"),
    )?;
    fs::write(
        path.join("pages/overlay %23.html"),
        r#"<head><script src="plugin.js"></script></head>"#,
    )?;
    let mut manager = PluginManager::new();
    assert_eq!(manager.scan_plugins_dir(&dir)?, ["different-id"]);
    let http = manager.start_http_server(dir).await?;
    assert!(manager.plugin_url("different-id", &path).is_err());
    let ws = manager.start_ws_server().await?;
    use futures::StreamExt;
    let (mut client, _) = tokio_tungstenite::connect_async(manager.ws_url().unwrap()).await?;
    let welcome = client.next().await.unwrap()?.into_text()?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&welcome)?,
        json!({"type": "Welcome", "port": ws})
    );
    let url = manager.plugin_url("different-id", &path)?;
    assert_eq!(
        url.as_str(),
        format!("http://127.0.0.1:{http}/demo%20%231/pages/overlay%20%2523.html?ws_port={ws}")
    );

    let html = reqwest::Client::builder()
        .no_proxy()
        .build()?
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let (before_plugin, _) = html.split_once(r#"<script src="plugin.js">"#).unwrap();
    assert!(before_plugin.contains(include_str!("../jliver-api.js")));
    Ok(())
}

#[tokio::test]
async fn open_tracks_the_declared_entry_across_github_update_refresh_and_removal() {
    let (root, mut manager, path) = installed();
    let dir = root.path().to_owned();
    let http = manager.start_http_server(dir.clone()).await.unwrap();
    let ws = manager.start_ws_server().await.unwrap();
    assert_eq!(
        manager.plugin_url("demo", &path).unwrap().path(),
        "/demo/index.html"
    );
    let staged = update(&manager, &dir).await;
    manager.install_plugin(staged).unwrap();
    assert!(!path.join("index.html").exists());
    let url = manager.plugin_url("demo", &path).unwrap();
    assert_eq!(
        url.as_str(),
        format!("http://127.0.0.1:{http}/demo/overlay.html?ws_port={ws}")
    );
    manager.clear_plugins();
    manager.scan_plugins_dir(&dir).unwrap();
    assert_eq!(manager.plugin_url("demo", &path).unwrap(), url);
    assert!(manager.plugin_url("demo", &dir.join("other")).is_err());
    manager.remove_plugin("demo", &path).unwrap();
    assert!(manager.plugin_url("demo", &path).is_err());
}

#[tokio::test]
async fn failed_nested_file_preserves_live_plugin_and_cleans_workspace() {
    let (root, manager, path) = installed();
    let error = stage(
        &manager,
        root.path(),
        metadata("demo", "2", "overlay.html"),
        StatusCode::NOT_FOUND,
    )
    .await
    .err()
    .unwrap();
    assert!(error.to_string().contains("404"));
    assert_original(&manager, &path);
}

#[tokio::test]
async fn invalid_metadata_or_index_never_reaches_install() {
    let (root, manager, path) = installed();
    for meta in [
        "not json".into(),
        metadata(" ", "2", "overlay.html"),
        metadata("demo", "2", "missing.html"),
        metadata("demo", "2", "assets"),
        metadata("demo", "2", "assets/../overlay.html"),
        metadata("demo", "2", "../../demo/index.html"),
        metadata("demo", "2", path.join("index.html").to_str().unwrap()),
    ] {
        assert!(stage(&manager, root.path(), meta, StatusCode::OK)
            .await
            .is_err());
        assert_original(&manager, &path);
    }
}

#[test]
fn github_names_must_be_single_safe_components() {
    for name in ["", ".", "..", ".. ", "a/b", "/tmp", "..\\demo", "C:demo"] {
        assert!(validate_name(name).is_err(), "{name}");
    }
}

#[tokio::test]
async fn unrelated_destination_or_duplicate_id_is_not_replaced() {
    let (root, mut manager, path) = installed();
    let other = stage(
        &manager,
        root.path(),
        metadata("other", "2", "overlay.html"),
        StatusCode::OK,
    )
    .await
    .unwrap();
    assert!(manager.install_plugin(other).is_err());
    assert_original(&manager, &path);

    manager.clear_plugins();
    let staged = update(&manager, root.path()).await;
    assert!(manager.install_plugin(staged).is_err());
    assert!(path.join("local.txt").is_file());

    let renamed = root.path().join("elsewhere");
    fs::rename(&path, &renamed).unwrap();
    manager.load_plugin(renamed.clone()).unwrap();
    let staged = update(&manager, root.path()).await;
    assert!(manager.install_plugin(staged).is_err());
    assert_original(&manager, &renamed);
}

#[tokio::test]
async fn destination_metadata_is_rechecked_before_swap() {
    let (root, mut manager, path) = installed();
    let staged = update(&manager, root.path()).await;
    fs::write(
        path.join("meta.json"),
        metadata("different", "1", "index.html"),
    )
    .unwrap();
    assert!(manager.install_plugin(staged).is_err());
    assert_eq!(read_meta(&path).unwrap().id, "different");
    assert_original(&manager, &path);
}

#[tokio::test]
async fn promotion_failure_restores_backup() {
    let (root, mut manager, path) = installed();
    let staged = update(&manager, root.path()).await;
    // Fail the second rename, after moving the existing directory aside.
    fs::remove_dir_all(staged.workspace.path().join("new")).unwrap();
    let error = manager.install_plugin(staged).unwrap_err();
    assert!(error.to_string().contains("Failed to install plugin"));
    assert_original(&manager, &path);
}

#[tokio::test]
async fn refresh_and_removal_invalidate_in_flight_reimports() {
    let (root, mut manager, path) = installed();
    let staged = update(&manager, root.path()).await;
    manager.clear_plugins();
    assert_eq!(
        manager.scan_plugins_dir(&root.path().to_owned()).unwrap(),
        ["demo"]
    );
    assert!(manager.install_plugin(staged).is_err());
    assert_original(&manager, &path);

    let staged = update(&manager, root.path()).await;
    manager.remove_plugin("demo", &path).unwrap();
    assert!(manager.install_plugin(staged).is_err());
    assert!(manager.get_plugins().is_empty());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn reimport_repairs_a_missing_directory_but_not_an_unrelated_replacement() {
    let (root, mut manager, path) = installed();
    fs::remove_dir_all(&path).unwrap();
    let staged = update(&manager, root.path()).await;
    fs::create_dir(&path).unwrap();
    assert!(manager.install_plugin(staged).is_err());
    assert!(path.is_dir());

    fs::remove_dir(&path).unwrap();
    let staged = update(&manager, root.path()).await;
    assert_eq!(manager.install_plugin(staged).unwrap(), "demo");
    assert_eq!(manager.get_plugin("demo").unwrap().meta.version, "2");
    assert_eq!(
        fs::read_to_string(path.join("overlay.html")).unwrap(),
        "updated"
    );
}

#[tokio::test]
async fn fresh_install_stays_invisible_until_commit() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = PluginManager::new();
    let staged = update(&manager, root.path()).await;
    assert!(manager
        .scan_plugins_dir(&root.path().to_owned())
        .unwrap()
        .is_empty());
    assert!(!root.path().join("demo").exists());
    assert_eq!(manager.install_plugin(staged).unwrap(), "demo");
    assert_eq!(
        manager.get_plugin("demo").unwrap().path,
        root.path().join("demo")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_destination_cannot_be_replaced_even_with_matching_id() {
    let (root, mut manager, path) = installed();
    let staged = update(&manager, root.path()).await;
    let moved = root.path().join("moved");
    fs::rename(&path, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &path).unwrap();
    assert!(manager.install_plugin(staged).is_err());
    assert!(path.is_symlink());
    assert!(moved.join("local.txt").is_file());
}

#[tokio::test]
async fn first_successful_swap_wins_and_registers_the_final_path() {
    let (root, mut manager, path) = installed();
    let stale = update(&manager, root.path()).await;
    let staged = update(&manager, root.path()).await;
    assert_eq!(manager.install_plugin(staged).unwrap(), "demo");
    assert!(manager.install_plugin(stale).is_err());
    let plugin = manager.get_plugin("demo").unwrap();
    assert_eq!(plugin.path, path);
    assert_eq!(plugin.meta.version, "2");
    assert_eq!(fs::read_to_string(plugin.index_path()).unwrap(), "updated");
    assert!(path.join("assets/style.css").is_file());
    assert!(!path.join("local.txt").exists());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}
