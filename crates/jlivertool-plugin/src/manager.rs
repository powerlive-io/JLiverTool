use anyhow::{ensure, Context, Result};
use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, RwLock};
use tempfile::TempDir;
use tokio::sync::broadcast;

use crate::events::PluginEvent;
use crate::http_server::PluginHttpServer;
use crate::plugin::{Plugin, PluginMeta, PluginState};
use crate::ws_server::PluginWsServer;

#[cfg(test)]
mod tests;

/// GitHub API response for repository contents
#[derive(Debug, serde::Deserialize)]
struct GitHubContent {
    name: String,
    path: String,
    #[serde(rename = "type")]
    content_type: String,
    download_url: Option<String>,
}

/// Dropping an abandoned or failed import removes only its private workspace.
pub struct StagedPlugin {
    workspace: TempDir,
    destination: PathBuf,
    meta: PluginMeta,
    previous: Option<Arc<Plugin>>,
}

fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !name.ends_with(['.', ' '])
            && !name.contains(['/', '\\', ':', '\0'])
            && matches!(
                Path::new(name).components().next(),
                Some(Component::Normal(_))
            ),
        "Invalid plugin path component: {name:?}"
    );
    Ok(())
}

fn read_meta(path: &Path) -> Result<PluginMeta> {
    let meta_path = path.join("meta.json");
    let meta_content = fs::read_to_string(&meta_path)
        .with_context(|| format!("Failed to read meta.json at {:?}", meta_path))?;
    let meta: PluginMeta = serde_json::from_str(&meta_content)
        .with_context(|| format!("Failed to parse meta.json at {:?}", meta_path))?;
    ensure!(!meta.id.trim().is_empty(), "Plugin ID is empty");
    Ok(meta)
}

fn validate_plugin(path: &Path) -> Result<PluginMeta> {
    let meta = read_meta(path)?;
    let index = Path::new(&meta.index);
    ensure!(
        !meta.index.contains(['\\', ':'])
            && index
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
        "Invalid plugin index: {:?}",
        meta.index
    );
    let index_path = path.join(index);
    ensure!(
        index_path.is_file() && index_path.canonicalize()?.starts_with(path.canonicalize()?),
        "Plugin index is not a file inside the plugin: {:?}",
        index_path
    );
    Ok(meta)
}

/// Plugin manager handles plugin lifecycle and event broadcasting
pub struct PluginManager {
    plugins: RwLock<HashMap<String, Arc<Plugin>>>,
    ws_server: Option<PluginWsServer>,
    http_server: Option<PluginHttpServer>,
    plugins_dir: Option<PathBuf>,
}

impl PluginManager {
    pub fn new() -> Self {
        Self {
            plugins: RwLock::new(HashMap::new()),
            ws_server: None,
            http_server: None,
            plugins_dir: None,
        }
    }

    /// Get the WebSocket server (if started)
    pub fn ws_server(&self) -> Option<&PluginWsServer> {
        self.ws_server.as_ref()
    }

    /// Get the WebSocket URL for plugins
    pub fn ws_url(&self) -> Option<String> {
        self.ws_server.as_ref().map(|s| s.ws_url())
    }

    /// Start the WebSocket server for plugin communication
    pub async fn start_ws_server(&mut self) -> Result<u16> {
        self.start_ws_server_on_port(0).await
    }

    /// Start the WebSocket server on a specific port
    /// If port is 0, a random available port will be used
    pub async fn start_ws_server_on_port(&mut self, port: u16) -> Result<u16> {
        let mut server = PluginWsServer::new();
        server.start_on_port(port).await?;
        let actual_port = server.port();
        self.ws_server = Some(server);
        Ok(actual_port)
    }

    /// Stop the WebSocket server
    pub async fn stop_ws_server(&mut self) {
        if let Some(mut server) = self.ws_server.take() {
            server.stop().await;
        }
    }

    /// Start the HTTP server for serving plugin files
    pub async fn start_http_server(&mut self, plugins_dir: PathBuf) -> Result<u16> {
        self.start_http_server_on_port(plugins_dir, 0).await
    }

    /// Start the HTTP server on a specific port
    /// If port is 0, a random available port will be used
    pub async fn start_http_server_on_port(&mut self, plugins_dir: PathBuf, port: u16) -> Result<u16> {
        self.plugins_dir = Some(plugins_dir.clone());
        let mut server = PluginHttpServer::new();
        let actual_port = server.start_on_port(plugins_dir, port).await?;
        self.http_server = Some(server);
        Ok(actual_port)
    }

    /// Stop the HTTP server
    pub async fn stop_http_server(&mut self) {
        if let Some(mut server) = self.http_server.take() {
            server.stop().await;
        }
    }

    /// Get the HTTP server port (if started)
    pub fn http_port(&self) -> Option<u16> {
        self.http_server.as_ref().map(|s| s.port())
    }

    /// Get the plugins directory
    pub fn plugins_dir(&self) -> Option<&PathBuf> {
        self.plugins_dir.as_ref()
    }

    /// Broadcast an event to all connected plugins
    pub fn broadcast_event(&self, event: &PluginEvent) {
        if let Some(ref server) = self.ws_server {
            server.broadcast_event(event.clone());
        }
    }

    /// Get the event sender for broadcasting events from other threads
    /// Returns None if the WebSocket server hasn't been started
    pub fn get_event_sender(&self) -> Option<broadcast::Sender<PluginEvent>> {
        self.ws_server.as_ref().map(|s| s.event_sender())
    }

    pub fn load_plugin(&self, path: PathBuf) -> Result<String> {
        let meta = validate_plugin(&path)?;
        Ok(self.register_plugin(meta, path))
    }

    fn register_plugin(&self, meta: PluginMeta, path: PathBuf) -> String {
        let plugin_id = meta.id.clone();
        let mut plugin = Plugin::new(meta, path);
        plugin.state = PluginState::Loaded;

        self.plugins
            .write()
            .unwrap()
            .insert(plugin_id.clone(), Arc::new(plugin));

        log::info!("Loaded plugin: {}", plugin_id);
        plugin_id
    }

    pub fn unload_plugin(&self, plugin_id: &str) -> Result<()> {
        let mut plugins = self.plugins.write().unwrap();
        if plugins.remove(plugin_id).is_some() {
            log::info!("Unloaded plugin: {}", plugin_id);
            Ok(())
        } else {
            anyhow::bail!("Plugin not found: {}", plugin_id)
        }
    }

    pub fn get_plugins(&self) -> Vec<PluginMeta> {
        self.plugins
            .read()
            .unwrap()
            .values()
            .map(|p| p.meta.clone())
            .collect()
    }

    /// Get all plugins with their paths
    pub fn get_plugins_with_paths(&self) -> Vec<(PluginMeta, PathBuf)> {
        self.plugins
            .read()
            .unwrap()
            .values()
            .map(|p| (p.meta.clone(), p.path.clone()))
            .collect()
    }

    pub fn get_plugin(&self, plugin_id: &str) -> Option<Plugin> {
        self.plugins
            .read()
            .unwrap()
            .get(plugin_id)
            .map(|p| (**p).clone())
    }

    // Resolve the current validated entry at click time, including after a reimport.
    fn plugin_url(&self, plugin_id: &str, plugin_path: &Path) -> Result<reqwest::Url> {
        let plugin = self
            .get_plugin(plugin_id)
            .filter(|plugin| plugin.path == plugin_path)
            .context("Plugin no longer loaded at the selected path")?;
        let http_port = self.http_port().context("Plugin HTTP server not running")?;
        let ws_port = self
            .ws_server()
            .context("Plugin WebSocket server not running")?
            .port();
        ensure!(
            plugin.path.parent() == self.plugins_dir.as_deref(),
            "Plugin is not in the served plugins directory"
        );
        let folder = plugin
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .context("Invalid plugin folder name")?;

        // The HTTP route expects the folder (not the metadata ID) and a nested path.
        let mut url = reqwest::Url::parse(&format!("http://127.0.0.1:{http_port}/"))?;
        url.path_segments_mut()
            .expect("HTTP URLs support path segments")
            .push(folder)
            .extend(plugin.meta.index.split('/').filter(|part| !part.is_empty()));
        url.query_pairs_mut()
            .append_pair("ws_port", &ws_port.to_string());
        Ok(url)
    }

    pub fn open_plugin(&self, plugin_id: &str, plugin_path: &Path) -> Result<()> {
        let url = self.plugin_url(plugin_id, plugin_path)?;
        log::info!("Opening plugin in browser: {url}");
        open::that_detached(url.as_str())?;
        Ok(())
    }

    /// Clear all loaded plugins
    pub fn clear_plugins(&self) {
        self.plugins.write().unwrap().clear();
    }

    /// Remove a plugin by ID and delete its directory
    pub fn remove_plugin(&self, plugin_id: &str, plugin_path: &PathBuf) -> Result<()> {
        let mut plugins = self.plugins.write().unwrap();
        ensure!(
            plugins
                .get(plugin_id)
                .is_some_and(|plugin| plugin.path == *plugin_path),
            "Plugin no longer loaded at {:?}",
            plugin_path
        );

        // Delete the plugin directory
        if plugin_path.exists() && plugin_path.is_dir() {
            fs::remove_dir_all(plugin_path)?;
            log::info!("Removed plugin directory: {:?}", plugin_path);
        }

        plugins.remove(plugin_id);
        Ok(())
    }

    pub fn scan_plugins_dir(&self, plugins_dir: &PathBuf) -> Result<Vec<String>> {
        log::info!("Scanning plugins directory: {:?}", plugins_dir);
        let mut loaded = Vec::new();

        if !plugins_dir.exists() {
            log::info!("Plugins directory does not exist, creating it");
            fs::create_dir_all(plugins_dir)?;
            return Ok(loaded);
        }

        for entry in fs::read_dir(plugins_dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                let meta_path = path.join("meta.json");
                if meta_path.exists() {
                    log::debug!("Found plugin at {:?}", path);
                    match self.load_plugin(path.clone()) {
                        Ok(plugin_id) => {
                            loaded.push(plugin_id);
                        }
                        Err(e) => {
                            log::error!("Failed to load plugin at {:?}: {}", path, e);
                        }
                    }
                }
            }
        }

        log::info!("Loaded {} plugins", loaded.len());
        Ok(loaded)
    }

    /// Snapshot the loaded plugins before spawning the download. The returned
    /// future owns its inputs so the manager can be unlocked before awaiting.
    pub fn download_plugin_from_github(
        &self,
        github_url: String,
        plugins_dir: PathBuf,
    ) -> impl Future<Output = Result<StagedPlugin>> + Send + 'static {
        let snapshot = self.plugins.read().unwrap().values().cloned().collect();
        async move {
            Self::stage_github_plugin(
                &github_url,
                &plugins_dir,
                snapshot,
                "https://api.github.com",
                &reqwest::Client::new(),
            )
            .await
        }
    }

    async fn stage_github_plugin(
        github_url: &str,
        plugins_dir: &Path,
        snapshot: Vec<Arc<Plugin>>,
        api: &str,
        client: &reqwest::Client,
    ) -> Result<StagedPlugin> {
        // Parse GitHub URL
        // Format: https://github.com/owner/repo/tree/branch/path/to/plugin
        let url = github_url
            .trim()
            .split(['?', '#'])
            .next()
            .unwrap()
            .trim_end_matches('/');

        let url_path = url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_start_matches("github.com/");

        let (owner_repo, branch_and_path) = url_path
            .split_once("/tree/")
            .context("Invalid GitHub URL: expected /tree/branch/path")?;
        let (owner, repo) = owner_repo
            .split_once('/')
            .context("Invalid GitHub URL: expected owner/repo")?;
        validate_name(owner)?;
        validate_name(repo)?;
        let contents_url = format!("{api}/repos/{owner}/{repo}/contents");

        // Now we need to figure out where branch ends and path begins
        // Branch names can contain slashes, so we try progressively longer branch names
        // until we find one that works with the GitHub API
        let branch_path_parts: Vec<&str> = branch_and_path.split('/').collect();
        for part in &branch_path_parts {
            validate_name(part)?;
        }

        // Try each possible split point
        for i in 1..=branch_path_parts.len() {
            let branch = branch_path_parts[..i].join("/");
            let path = branch_path_parts[i..].join("/");
            let response = Self::github_contents(client, &contents_url, &branch, &path).await?;
            if response.status() == reqwest::StatusCode::NOT_FOUND {
                continue;
            }

            let name = branch_path_parts[i..].last().copied().unwrap_or(repo);
            let destination = plugins_dir.join(name);
            // Nest both trees one level below a unique sibling so a refresh
            // never sees a temporary meta.json, and renames stay on one volume.
            fs::create_dir_all(plugins_dir)?;
            let workspace = tempfile::Builder::new()
                .prefix(".import-")
                .tempdir_in(plugins_dir)?;
            let staged = workspace.path().join("new");
            fs::create_dir(&staged)?;
            Self::download_github_folder(client, &contents_url, &branch, response, &staged).await?;
            let meta = validate_plugin(&staged)?;
            let previous = snapshot
                .into_iter()
                .find(|plugin| plugin.path == destination);
            return Ok(StagedPlugin {
                workspace,
                destination,
                meta,
                previous,
            });
        }

        anyhow::bail!(
            "Could not find valid branch/path combination. Please check the URL is correct."
        )
    }

    /// Commit without awaiting or releasing the manager lock. An Arc identifies
    /// one load, even when two versions have identical IDs and metadata.
    pub fn install_plugin(&mut self, staged: StagedPlugin) -> Result<String> {
        let StagedPlugin {
            workspace,
            destination,
            meta,
            previous,
        } = staged;
        let plugins = self.plugins.get_mut().unwrap();
        let current = plugins.get(&meta.id);
        if let Some(previous) = &previous {
            ensure!(
                current.is_some_and(|plugin| Arc::ptr_eq(previous, plugin)),
                "Plugin at {:?} changed or has a different ID; retry the import",
                destination
            );
        } else {
            ensure!(
                current.is_none() && !plugins.values().any(|plugin| plugin.path == destination),
                "Plugin ID or directory is already in use: {}",
                meta.id
            );
        }

        // A loaded plugin may have been deleted externally. Only an absent
        // destination (not a missing meta.json or dangling link) is a fresh install.
        let backup = match destination.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
            Ok(entry) => {
                ensure!(
                    previous.is_some()
                        && entry.is_dir()
                        && destination.join("meta.json").symlink_metadata()?.is_file()
                        && read_meta(&destination)?.id == meta.id,
                    "Refusing to replace unrelated directory: {:?}",
                    destination
                );
                let backup = workspace.path().join("old");
                fs::rename(&destination, &backup).context("Failed to back up existing plugin")?;
                Some(backup)
            }
        };

        if let Err(error) = fs::rename(workspace.path().join("new"), &destination) {
            if let Some(backup) = backup {
                if let Err(restore) = fs::rename(&backup, &destination) {
                    // Never let TempDir delete the only remaining copy.
                    let _ = workspace.keep();
                    anyhow::bail!("Install failed ({error}); rollback failed ({restore}); original plugin saved at {:?}", backup);
                }
            }
            return Err(error).context("Failed to install plugin");
        }

        // Validation already succeeded. No fallible disk reads after the swap.
        Ok(self.register_plugin(meta, destination))
    }

    async fn github_contents(
        client: &reqwest::Client,
        contents_url: &str,
        branch: &str,
        path: &str,
    ) -> Result<reqwest::Response> {
        client
            .get(format!("{contents_url}/{path}"))
            .query(&[("ref", branch)])
            .header("User-Agent", "JLiverTool")
            .header("Accept", "application/vnd.github.v3+json")
            .send()
            .await
            .with_context(|| format!("Failed to fetch GitHub contents: {path}"))
    }

    /// Recursively download a folder from GitHub
    async fn download_github_folder(
        client: &reqwest::Client,
        contents_url: &str,
        branch: &str,
        response: reqwest::Response,
        local_dir: &Path,
    ) -> Result<()> {
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            anyhow::bail!("GitHub API error ({}): {}", status, body);
        }

        let contents: Vec<GitHubContent> = response
            .json()
            .await
            .with_context(|| "Failed to parse GitHub API response")?;

        for item in contents {
            validate_name(&item.name)?;
            let local_path = local_dir.join(&item.name);

            if item.content_type == "file" {
                let download_url = item
                    .download_url
                    .with_context(|| format!("Missing download URL: {}", item.path))?;
                let file_response = client
                    .get(&download_url)
                    .header("User-Agent", "JLiverTool")
                    .send()
                    .await
                    .with_context(|| format!("Failed to download file: {}", item.path))?;
                ensure!(
                    file_response.status().is_success(),
                    "Failed to download {}: {}",
                    item.path,
                    file_response.status()
                );
                let bytes = file_response
                    .bytes()
                    .await
                    .with_context(|| format!("Failed to read file content: {}", item.name))?;
                fs::File::create_new(&local_path)?
                    .write_all(&bytes)
                    .with_context(|| format!("Failed to write file: {:?}", local_path))?;
            } else if item.content_type == "dir" {
                fs::create_dir(&local_path)?;
                let response =
                    Self::github_contents(client, contents_url, branch, &item.path).await?;

                // Recursively download subdirectory
                Box::pin(Self::download_github_folder(
                    client,
                    contents_url,
                    branch,
                    response,
                    &local_path,
                ))
                .await?;
            } else {
                anyhow::bail!("Unsupported GitHub entry: {}", item.path);
            }
        }

        Ok(())
    }
}

impl Default for PluginManager {
    fn default() -> Self {
        Self::new()
    }
}
