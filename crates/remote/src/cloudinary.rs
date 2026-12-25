// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Cloudinary media manager client behind Arke's `Remotes` layer.
//!
//! Uses Cloudinary's Admin API (HTTP Basic Auth with `api_key:api_secret`) for browsing
//! folders and resources, and signed Upload/Rename/Delete endpoints (SHA-1 signature)
//! via Arke's [`Transport`] (WinHTTP on Windows). Credentials never leave the machine
//! except over HTTPS to `api.cloudinary.com` / `res.cloudinary.com`.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arke_core::{Entry, EntryKind};
use base64::Engine as _;
use parking_lot::Mutex;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use sha1::{Digest as _, Sha1};

use crate::dav::{Body, Progress, Request, Transport};
use crate::error::{RemoteError, RemoteResult};

const API_BASE: &str = "https://api.cloudinary.com/v1_1";

const QUERY_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

const PATH_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Cached metadata for one Cloudinary asset, keyed by `"{cloud_name}:{full_path}"`.
#[derive(Clone, Debug)]
pub struct CachedAsset {
    /// Cloudinary `public_id`.
    pub public_id: String,
    /// Resource type (`image`, `video`, or `raw`).
    pub resource_type: String,
    /// HTTPS delivery URL (`secure_url`).
    pub secure_url: String,
    /// Explorer entry representation.
    pub entry: Entry,
}

/// Cloudinary account usage / quota summary (from `/v1_1/{cloud_name}/usage`).
#[derive(Clone, Debug)]
pub struct CloudinaryUsage {
    /// Bytes equivalent of credits used (1 credit = 1 GB on Cloudinary's 25 GB free tier).
    pub used_bytes: u64,
    /// Bytes equivalent of credits limit (default 25 GB when plan limit is 25 credits).
    pub limit_bytes: u64,
    /// Raw storage bytes reported by Cloudinary.
    pub storage_bytes: u64,
    /// Bandwidth bytes used in the current period.
    pub bandwidth_bytes: u64,
    /// Credits used.
    pub credits_used: f64,
    /// Credits limit.
    pub credits_limit: f64,
}

/// Cloudinary upload preset summary (from `/v1_1/{cloud_name}/upload_presets`).
#[derive(Clone, Debug)]
pub struct UploadPreset {
    /// Preset name.
    pub name: String,
    /// Whether unsigned client uploads are allowed.
    pub unsigned: bool,
    /// Default destination folder (empty if root).
    pub folder: String,
}

/// Shared in-memory cache of listed assets and folder listings so `stat`, `download`,
/// `thumbnail`, `rename`, `delete`, and repeat folder opens are instant.
#[derive(Default)]
pub struct CloudinaryCache {
    assets: Mutex<HashMap<String, CachedAsset>>,
    folders: Mutex<HashMap<String, Entry>>,
    listings: Mutex<HashMap<String, (SystemTime, Vec<Entry>)>>,
    usage: Mutex<HashMap<String, (SystemTime, CloudinaryUsage)>>,
    pinged: Mutex<HashMap<String, SystemTime>>,
}

const LIST_CACHE_TTL: Duration = Duration::from_secs(300);
const USAGE_CACHE_TTL: Duration = Duration::from_secs(600);
const PING_CACHE_TTL: Duration = Duration::from_secs(300);

impl CloudinaryCache {
    fn key(cloud: &str, path: &str) -> String {
        format!("{cloud}:{}", normalize_rel(path))
    }

    /// Looks up a cached asset by cloud name and relative path.
    pub fn get_asset(&self, cloud: &str, path: &str) -> Option<CachedAsset> {
        self.assets.lock().get(&Self::key(cloud, path)).cloned()
    }

    /// Looks up a cached folder by cloud name and relative path.
    pub fn get_folder(&self, cloud: &str, path: &str) -> Option<Entry> {
        self.folders.lock().get(&Self::key(cloud, path)).cloned()
    }

    fn get_listing(&self, cloud: &str, folder: &str) -> Option<Vec<Entry>> {
        let map = self.listings.lock();
        let (when, entries) = map.get(&Self::key(cloud, folder))?;
        if when.elapsed().ok().is_some_and(|e| e < LIST_CACHE_TTL) {
            Some(entries.clone())
        } else {
            None
        }
    }

    fn put_listing(&self, cloud: &str, folder: &str, entries: Vec<Entry>) {
        self.listings
            .lock()
            .insert(Self::key(cloud, folder), (SystemTime::now(), entries));
    }

    fn invalidate_folder(&self, cloud: &str, folder: &str) {
        self.listings.lock().remove(&Self::key(cloud, folder));
    }

    fn put_asset(&self, cloud: &str, path: &str, asset: CachedAsset) {
        self.assets.lock().insert(Self::key(cloud, path), asset);
    }

    fn put_folder(&self, cloud: &str, path: &str, entry: Entry) {
        self.folders.lock().insert(Self::key(cloud, path), entry);
    }

    fn remove(&self, cloud: &str, path: &str) {
        let k = Self::key(cloud, path);
        self.assets.lock().remove(&k);
        self.folders.lock().remove(&k);
        self.invalidate_folder(cloud, &parent_rel(path));
    }
}

/// Cloudinary client bound to one `(cloud_name, api_key, api_secret)` account.
pub struct CloudinaryClient {
    cloud_name: String,
    api_key: String,
    api_secret: String,
    transport: Arc<dyn Transport>,
    cache: Arc<CloudinaryCache>,
}

impl CloudinaryClient {
    /// Creates a new Cloudinary client for the given credentials and transport.
    pub fn new(
        cloud_name: String,
        api_key: String,
        api_secret: String,
        transport: Arc<dyn Transport>,
        cache: Arc<CloudinaryCache>,
    ) -> Self {
        Self {
            cloud_name,
            api_key,
            api_secret,
            transport,
            cache,
        }
    }

    fn require_creds(&self) -> RemoteResult<()> {
        if self.cloud_name.trim().is_empty()
            || self.api_key.trim().is_empty()
            || self.api_secret.trim().is_empty()
        {
            return Err(RemoteError::NeedsLogin);
        }
        Ok(())
    }

    fn basic_auth_header(&self) -> String {
        let raw = format!("{}:{}", self.api_key, self.api_secret);
        let encoded = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
        format!("Basic {encoded}")
    }

    fn sign_params(&self, params: &[(&str, &str)]) -> String {
        let mut sorted: Vec<(&str, &str)> = params.to_vec();
        sorted.sort_by_key(|(k, _)| *k);
        let mut to_sign = String::new();
        for (i, (k, v)) in sorted.iter().enumerate() {
            if i > 0 {
                to_sign.push('&');
            }
            to_sign.push_str(k);
            to_sign.push('=');
            to_sign.push_str(v);
        }
        to_sign.push_str(&self.api_secret);
        let digest = Sha1::digest(to_sign.as_bytes());
        arke_core::format::hex(&digest)
    }

    fn send_json(
        &self,
        method: &'static str,
        url: String,
        auth: bool,
        body: Body<'_>,
        content_type: Option<&str>,
    ) -> RemoteResult<Value> {
        let mut headers = Vec::new();
        if auth {
            headers.push(("Authorization", self.basic_auth_header()));
        }
        if let Some(ct) = content_type {
            headers.push(("Content-Type", ct.to_owned()));
        }
        let mut out = Vec::new();
        let status = self.transport.send(
            Request {
                method,
                url,
                headers,
                body,
                elsewhere: Vec::new(),
            },
            &mut out,
            &mut |_| true,
        )?;
        match status {
            200..=299 => {
                let text = String::from_utf8_lossy(&out);
                if text.trim().is_empty() {
                    return Ok(Value::Null);
                }
                serde_json::from_slice(&out)
                    .map_err(|e| RemoteError::Server(format!("invalid Cloudinary JSON: {e}")))
            }
            401 | 403 => {
                log::warn!("cloudinary auth failed: HTTP {status}");
                Err(RemoteError::LoginFailed)
            }
            404 => Err(RemoteError::NotFound),
            409 => Err(RemoteError::Exists),
            _ => {
                let msg = serde_json::from_slice::<Value>(&out)
                    .ok()
                    .and_then(|v| v.get("error")?.get("message")?.as_str().map(str::to_owned))
                    .unwrap_or_else(|| format!("Cloudinary HTTP {status}"));
                log::warn!("cloudinary API error: HTTP {status}: {msg}");
                Err(RemoteError::Server(msg))
            }
        }
    }

    /// Validates credentials against Cloudinary `/ping`.
    pub fn ping(&self) -> RemoteResult<()> {
        self.require_creds()?;
        let url = format!("{API_BASE}/{}/ping", encode_segment(&self.cloud_name));
        let _ = self.send_json("GET", url, true, Body::Empty, None)?;
        Ok(())
    }

    /// Fetches account storage / credits usage from `/v1_1/{cloud_name}/usage` (cached 5m).
    pub fn usage(&self) -> RemoteResult<CloudinaryUsage> {
        self.require_creds()?;
        if let Some((when, u)) = self.cache.usage.lock().get(&self.cloud_name).cloned()
            && when.elapsed().ok().is_some_and(|e| e < USAGE_CACHE_TTL)
        {
            return Ok(u);
        }
        let url = format!("{API_BASE}/{}/usage", encode_segment(&self.cloud_name));
        let json = self.send_json("GET", url, true, Body::Empty, None)?;
        let credits_used = json
            .get("credits")
            .and_then(|c| c.get("usage"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let credits_limit = json
            .get("credits")
            .and_then(|c| c.get("limit"))
            .and_then(|v| v.as_f64())
            .filter(|&l| l > 0.0)
            .unwrap_or(25.0);
        let storage_bytes = json
            .get("storage")
            .and_then(|s| s.get("usage"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let bandwidth_bytes = json
            .get("bandwidth")
            .and_then(|b| b.get("usage"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        let used_bytes = if credits_used > 0.0 {
            (credits_used * GB) as u64
        } else {
            storage_bytes
        };
        let limit_bytes = (credits_limit * GB) as u64;
        let usage = CloudinaryUsage {
            used_bytes,
            limit_bytes,
            storage_bytes,
            bandwidth_bytes,
            credits_used,
            credits_limit,
        };
        self.cache
            .usage
            .lock()
            .insert(self.cloud_name.clone(), (SystemTime::now(), usage.clone()));
        Ok(usage)
    }

    /// Lists upload presets for this Cloudinary account.
    pub fn list_upload_presets(&self) -> RemoteResult<Vec<UploadPreset>> {
        self.require_creds()?;
        let url = format!(
            "{API_BASE}/{}/upload_presets?max_results=100",
            encode_segment(&self.cloud_name)
        );
        let json = self.send_json("GET", url, true, Body::Empty, None)?;
        let presets = json
            .get("presets")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let name = item.get("name")?.as_str()?.to_owned();
                        let unsigned = item
                            .get("unsigned")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let folder = item
                            .get("settings")
                            .and_then(|s| s.get("folder").or_else(|| s.get("asset_folder")))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_owned();
                        Some(UploadPreset {
                            name,
                            unsigned,
                            folder,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(presets)
    }

    /// Creates a new upload preset on Cloudinary.
    pub fn create_upload_preset(
        &self,
        name: &str,
        unsigned: bool,
        folder: &str,
    ) -> RemoteResult<()> {
        self.require_creds()?;
        let url = format!(
            "{API_BASE}/{}/upload_presets",
            encode_segment(&self.cloud_name)
        );
        let mut form = format!(
            "name={}&unsigned={}",
            utf8_percent_encode(name.trim(), QUERY_SET),
            if unsigned { "true" } else { "false" }
        );
        let folder = folder.trim().trim_matches('/');
        if !folder.is_empty() {
            form.push_str("&folder=");
            form.push_str(&utf8_percent_encode(folder, QUERY_SET).to_string());
            form.push_str("&asset_folder=");
            form.push_str(&utf8_percent_encode(folder, QUERY_SET).to_string());
        }
        log::info!(
            "cloudinary create_upload_preset: cloud={} name={} unsigned={} folder={:?}",
            self.cloud_name,
            name.trim(),
            unsigned,
            folder
        );
        let _ = self.send_json(
            "POST",
            url,
            true,
            Body::Bytes(form.as_bytes()),
            Some("application/x-www-form-urlencoded"),
        )?;
        Ok(())
    }

    /// Deletes an upload preset by `name`.
    pub fn delete_upload_preset(&self, name: &str) -> RemoteResult<()> {
        self.require_creds()?;
        let url = format!(
            "{API_BASE}/{}/upload_presets/{}",
            encode_segment(&self.cloud_name),
            encode_segment(name)
        );
        log::info!(
            "cloudinary delete_upload_preset: cloud={} name={name}",
            self.cloud_name
        );
        let _ = self.send_json("DELETE", url, true, Body::Empty, None)?;
        Ok(())
    }

    /// Lists subfolders and assets in `folder_path` (e.g. `"/"` or `"/anime/posters"`).
    /// Also supports virtual Smart Library paths: `@images`, `@videos`, `@audio`, `@files`.
    pub fn list(&self, folder_path: &str) -> RemoteResult<Vec<Entry>> {
        self.require_creds()?;
        let rel = normalize_rel(folder_path);
        if let Some(cached) = self.cache.get_listing(&self.cloud_name, &rel) {
            return Ok(cached);
        }

        if matches!(rel.as_str(), "@images" | "@videos" | "@audio" | "@files") {
            return self.list_smart_library(&rel);
        }

        let mut entries = Vec::new();
        let mut seen_names = std::collections::HashSet::new();

        let folders_url = if rel.is_empty() {
            format!("{API_BASE}/{}/folders?max_results=500", encode_segment(&self.cloud_name))
        } else {
            format!(
                "{API_BASE}/{}/folders/{}?max_results=500",
                encode_segment(&self.cloud_name),
                encode_path(&rel)
            )
        };
        let by_folder_url = format!(
            "{API_BASE}/{}/resources/by_asset_folder?asset_folder={}&max_results=500",
            encode_segment(&self.cloud_name),
            utf8_percent_encode(&rel, QUERY_SET)
        );

        let (folders_json, by_folder_json) = std::thread::scope(|s| {
            let f_handle = s.spawn(|| self.send_json("GET", folders_url, true, Body::Empty, None));
            let r_handle =
                s.spawn(|| self.send_json("GET", by_folder_url, true, Body::Empty, None));
            (
                f_handle.join().unwrap_or(Err(RemoteError::Lost)),
                r_handle.join().unwrap_or(Err(RemoteError::Lost)),
            )
        });

        // 1. Subfolders
        if let Ok(json) = folders_json
            && let Some(arr) = json.get("folders").and_then(|v| v.as_array())
        {
            for f in arr {
                let Some(name) = f.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                if name.is_empty() || !seen_names.insert(name.to_owned()) {
                    continue;
                }
                let child_rel = join_rel(&rel, name);
                let entry = Entry::new(name, EntryKind::Dir, 0, None, 0);
                self.cache.put_folder(&self.cloud_name, &child_rel, entry.clone());
                entries.push(entry);
            }
        }

        // 2. Resources in this folder (Dynamic Folder mode first, fallback to Fixed Folder prefix).
        let mut resources_loaded = false;
        if let Ok(json) = by_folder_json
            && let Some(arr) = json.get("resources").and_then(|v| v.as_array())
            && !arr.is_empty()
        {
            resources_loaded = true;
            self.collect_resources(&rel, arr, &mut entries, &mut seen_names);
        }

        if !resources_loaded {
            let prefix = if rel.is_empty() {
                String::new()
            } else {
                format!("{rel}/")
            };
            let results: Vec<Vec<Value>> = std::thread::scope(|s| {
                let handles: Vec<_> = ["image", "video", "raw"]
                    .into_iter()
                    .map(|rtype| {
                        let prefix = &prefix;
                        s.spawn(move || self.fetch_type_resources(rtype, prefix))
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap_or_default())
                    .collect()
            });
            for arr in results {
                for item in &arr {
                    let pid = item
                        .get("public_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let rest = pid.strip_prefix(&prefix).unwrap_or(pid);
                    if rest.contains('/') {
                        continue;
                    }
                    self.collect_one_resource(&rel, item, &mut entries, &mut seen_names);
                }
            }
        }

        self.cache.put_listing(&self.cloud_name, &rel, entries.clone());
        Ok(entries)
    }

    fn fetch_type_resources(&self, rtype: &str, prefix: &str) -> Vec<Value> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..4 {
            let mut url = if prefix.is_empty() {
                format!(
                    "{API_BASE}/{}/resources/{rtype}/upload?tags=true&max_results=500",
                    encode_segment(&self.cloud_name)
                )
            } else {
                format!(
                    "{API_BASE}/{}/resources/{rtype}/upload?prefix={}&tags=true&max_results=500",
                    encode_segment(&self.cloud_name),
                    utf8_percent_encode(prefix, QUERY_SET)
                )
            };
            if let Some(c) = &cursor {
                url.push_str("&next_cursor=");
                url.extend(utf8_percent_encode(c, QUERY_SET));
            }
            let Ok(json) = self.send_json("GET", url, true, Body::Empty, None) else {
                break;
            };
            if let Some(arr) = json.get("resources").and_then(|v| v.as_array()) {
                all.extend(arr.iter().cloned());
            }
            cursor = json
                .get("next_cursor")
                .and_then(|v| v.as_str())
                .map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        all
    }

    fn list_smart_library(&self, library: &str) -> RemoteResult<Vec<Entry>> {
        let rtype = match library {
            "@images" => "image",
            "@videos" | "@audio" => "video",
            _ => "raw",
        };
        let arr = self.fetch_type_resources(rtype, "");
        if matches!(library, "@videos" | "@audio") {
            // Single fetch populates both @videos and @audio caches to avoid duplicate API calls.
            let mut video_entries = Vec::new();
            let mut audio_entries = Vec::new();
            let mut seen_v = std::collections::HashSet::new();
            let mut seen_a = std::collections::HashSet::new();
            for item in &arr {
                let fmt = item
                    .get("format")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let width = item.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                let height = item.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
                let is_audio_flag = item.get("is_audio").and_then(|v| v.as_bool()).unwrap_or(false);
                let has_audio_tag = item
                    .get("tags")
                    .and_then(|v| v.as_array())
                    .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some("audio")));
                let square_album_art = width > 0 && width == height && width <= 640;
                let is_audio = is_audio_flag
                    || has_audio_tag
                    || (width == 0 && height == 0)
                    || square_album_art
                    || matches!(
                        fmt.as_str(),
                        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "opus" | "wma"
                    );
                if is_audio {
                    self.collect_one_resource("@audio", item, &mut audio_entries, &mut seen_a);
                } else {
                    self.collect_one_resource("@videos", item, &mut video_entries, &mut seen_v);
                }
            }
            log::info!(
                "cloudinary smart_library: cloud={} total_video_raw={} videos={} audio={}",
                self.cloud_name,
                arr.len(),
                video_entries.len(),
                audio_entries.len()
            );
            self.cache
                .put_listing(&self.cloud_name, "@videos", video_entries.clone());
            self.cache
                .put_listing(&self.cloud_name, "@audio", audio_entries.clone());
            return Ok(if library == "@audio" {
                audio_entries
            } else {
                video_entries
            });
        }
        let mut entries = Vec::new();
        let mut seen_names = std::collections::HashSet::new();
        for item in &arr {
            self.collect_one_resource(library, item, &mut entries, &mut seen_names);
        }
        log::info!(
            "cloudinary smart_library: cloud={} library={library} total_raw={} matched={}",
            self.cloud_name,
            arr.len(),
            entries.len()
        );
        self.cache.put_listing(&self.cloud_name, library, entries.clone());
        Ok(entries)
    }

    fn collect_resources(
        &self,
        rel_folder: &str,
        arr: &[Value],
        entries: &mut Vec<Entry>,
        seen_names: &mut std::collections::HashSet<String>,
    ) {
        for item in arr {
            self.collect_one_resource(rel_folder, item, entries, seen_names);
        }
    }

    fn collect_one_resource(
        &self,
        rel_folder: &str,
        item: &Value,
        entries: &mut Vec<Entry>,
        seen_names: &mut std::collections::HashSet<String>,
    ) {
        let Some(public_id) = item.get("public_id").and_then(|v| v.as_str()) else {
            return;
        };
        let resource_type = item
            .get("resource_type")
            .and_then(|v| v.as_str())
            .unwrap_or("image");
        let format = item.get("format").and_then(|v| v.as_str()).unwrap_or("");
        let bytes = item.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0);
        let secure_url = item
            .get("secure_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        if secure_url.is_empty() {
            return;
        }

        let base_name = item
            .get("display_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| public_id.rsplit('/').next().unwrap_or(public_id));
        let file_name = if !format.is_empty()
            && !base_name
                .to_ascii_lowercase()
                .ends_with(&format!(".{}", format.to_ascii_lowercase()))
        {
            format!("{base_name}.{format}")
        } else {
            base_name.to_owned()
        };

        if !seen_names.insert(file_name.clone()) {
            return;
        }

        let modified = item
            .get("created_at")
            .and_then(|v| v.as_str())
            .and_then(parse_iso_time);

        let entry = Entry::new(file_name.clone(), EntryKind::File, bytes, modified, 0);
        let child_rel = join_rel(rel_folder, &file_name);
        self.cache.put_asset(
            &self.cloud_name,
            &child_rel,
            CachedAsset {
                public_id: public_id.to_owned(),
                resource_type: resource_type.to_owned(),
                secure_url,
                entry: entry.clone(),
            },
        );
        entries.push(entry);
    }

    /// Returns metadata for a folder or asset at `path`.
    pub fn stat(&self, path: &str) -> RemoteResult<Entry> {
        self.require_creds()?;
        let rel = normalize_rel(path);
        if rel.is_empty() {
            let recently_pinged = self
                .cache
                .pinged
                .lock()
                .get(&self.cloud_name)
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|e| e < PING_CACHE_TTL);
            if !recently_pinged {
                self.ping()?;
                self.cache
                    .pinged
                    .lock()
                    .insert(self.cloud_name.clone(), SystemTime::now());
            }
            return Ok(Entry::new(
                self.cloud_name.clone(),
                EntryKind::Dir,
                0,
                None,
                0,
            ));
        }
        if matches!(rel.as_str(), "@images" | "@videos" | "@audio" | "@files") {
            let label = match rel.as_str() {
                "@images" => "Images",
                "@videos" => "Videos",
                "@audio" => "Music",
                _ => "Files",
            };
            return Ok(Entry::new(label, EntryKind::Dir, 0, None, 0));
        }
        if let Some(asset) = self.cache.get_asset(&self.cloud_name, &rel) {
            return Ok(asset.entry);
        }
        if let Some(folder) = self.cache.get_folder(&self.cloud_name, &rel) {
            return Ok(folder);
        }
        let parent = parent_rel(&rel);
        let _ = self.list(&parent)?;
        if let Some(asset) = self.cache.get_asset(&self.cloud_name, &rel) {
            return Ok(asset.entry);
        }
        if let Some(folder) = self.cache.get_folder(&self.cloud_name, &rel) {
            return Ok(folder);
        }
        Err(RemoteError::NotFound)
    }

    /// Creates a folder at `path`.
    pub fn mkdir(&self, path: &str) -> RemoteResult<()> {
        self.require_creds()?;
        let rel = normalize_rel(path);
        if rel.is_empty() {
            return Ok(());
        }
        let url = format!(
            "{API_BASE}/{}/folders/{}",
            encode_segment(&self.cloud_name),
            encode_path(&rel)
        );
        log::info!("cloudinary mkdir: cloud={} path={rel}", self.cloud_name);
        let _ = self.send_json("POST", url, true, Body::Empty, None)?;
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        self.cache.put_folder(
            &self.cloud_name,
            &rel,
            Entry::new(name, EntryKind::Dir, 0, None, 0),
        );
        self.cache.invalidate_folder(&self.cloud_name, &parent_rel(&rel));
        Ok(())
    }

    /// Deletes an asset or empty folder at `path`.
    pub fn delete(&self, path: &str, is_dir: bool) -> RemoteResult<()> {
        self.require_creds()?;
        let rel = normalize_rel(path);
        log::info!(
            "cloudinary delete: cloud={} path={rel} is_dir={is_dir}",
            self.cloud_name
        );
        if is_dir {
            let url = format!(
                "{API_BASE}/{}/folders/{}",
                encode_segment(&self.cloud_name),
                encode_path(&rel)
            );
            let _ = self.send_json("DELETE", url, true, Body::Empty, None)?;
            self.cache.remove(&self.cloud_name, &rel);
            return Ok(());
        }
        let asset = self.resolve_asset(&rel)?;
        let url = format!(
            "{API_BASE}/{}/resources/{}/upload?public_ids[]={}",
            encode_segment(&self.cloud_name),
            encode_segment(&asset.resource_type),
            utf8_percent_encode(&asset.public_id, QUERY_SET)
        );
        let _ = self.send_json("DELETE", url, true, Body::Empty, None)?;
        self.cache.remove(&self.cloud_name, &rel);
        self.cache.invalidate_folder(&self.cloud_name, &parent_rel(&rel));
        for lib in ["@images", "@videos", "@audio", "@files"] {
            self.cache.remove(&self.cloud_name, lib);
        }
        Ok(())
    }

    /// Renames or moves an asset on Cloudinary.
    pub fn rename(&self, from: &str, to: &str, is_dir: bool) -> RemoteResult<()> {
        self.require_creds()?;
        if is_dir {
            return Err(RemoteError::Unsupported);
        }
        let from_rel = normalize_rel(from);
        let to_rel = normalize_rel(to);
        let asset = self.resolve_asset(&from_rel)?;
        let to_public_id = strip_ext(&to_rel).to_owned();
        let ts = now_unix_secs().to_string();
        let sig = self.sign_params(&[
            ("from_public_id", &asset.public_id),
            ("timestamp", &ts),
            ("to_public_id", &to_public_id),
        ]);
        let form = format!(
            "from_public_id={}&to_public_id={}&timestamp={}&api_key={}&signature={}",
            utf8_percent_encode(&asset.public_id, QUERY_SET),
            utf8_percent_encode(&to_public_id, QUERY_SET),
            ts,
            utf8_percent_encode(&self.api_key, QUERY_SET),
            sig
        );
        let url = format!(
            "{API_BASE}/{}/{}/rename",
            encode_segment(&self.cloud_name),
            encode_segment(&asset.resource_type)
        );
        log::info!(
            "cloudinary rename: cloud={} from={from_rel} to={to_rel}",
            self.cloud_name
        );
        let _ = self.send_json(
            "POST",
            url,
            false,
            Body::Bytes(form.as_bytes()),
            Some("application/x-www-form-urlencoded"),
        )?;
        self.cache.remove(&self.cloud_name, &from_rel);
        self.cache
            .invalidate_folder(&self.cloud_name, &parent_rel(&from_rel));
        self.cache
            .invalidate_folder(&self.cloud_name, &parent_rel(&to_rel));
        for lib in ["@images", "@videos", "@audio", "@files"] {
            self.cache.remove(&self.cloud_name, lib);
        }
        Ok(())
    }

    /// Adds a tag (e.g. `"audio"`) to an existing Cloudinary asset and invalidates Smart
    /// Library caches.
    pub fn add_tag(&self, path: &str, tag: &str) -> RemoteResult<()> {
        self.require_creds()?;
        let rel = normalize_rel(path);
        let asset = self.resolve_asset(&rel)?;
        let url = format!(
            "{API_BASE}/{}/resources/{}/tags",
            encode_segment(&self.cloud_name),
            encode_segment(&asset.resource_type)
        );
        let form = format!(
            "command=add&tag={}&public_ids[]={}",
            utf8_percent_encode(tag, QUERY_SET),
            utf8_percent_encode(&asset.public_id, QUERY_SET)
        );
        log::info!(
            "cloudinary add_tag: cloud={} public_id={} tag={tag}",
            self.cloud_name,
            asset.public_id
        );
        let _ = self.send_json(
            "POST",
            url,
            true,
            Body::Bytes(form.as_bytes()),
            Some("application/x-www-form-urlencoded"),
        )?;
        for lib in ["@images", "@videos", "@audio", "@files"] {
            self.cache.remove(&self.cloud_name, lib);
        }
        Ok(())
    }

    /// Downloads an asset from its `secure_url` into `out`.
    pub fn download(&self, path: &str, out: &mut dyn Write, progress: Progress<'_>) -> RemoteResult<()> {
        self.require_creds()?;
        let asset = self.resolve_asset(&normalize_rel(path))?;
        let status = self.transport.send(
            Request {
                method: "GET",
                url: asset.secure_url,
                headers: Vec::new(),
                body: Body::Empty,
                elsewhere: Vec::new(),
            },
            out,
            progress,
        )?;
        if (200..=299).contains(&status) {
            Ok(())
        } else {
            Err(RemoteError::Server(format!("Cloudinary download HTTP {status}")))
        }
    }

    /// Reads up to `len` leading bytes of an asset for previews.
    pub fn read_head(&self, path: &str, len: u64) -> RemoteResult<Vec<u8>> {
        let mut buf = Vec::new();
        let mut limited = LimitedWriter {
            inner: &mut buf,
            limit: len as usize,
        };
        self.download(path, &mut limited, &mut |got| got < len)?;
        Ok(buf)
    }

    /// Resolves the delivery URL (`secure_url`) for `path`, optionally injecting `f_auto,q_auto`.
    pub fn delivery_url(&self, path: &str, optimized: bool) -> RemoteResult<String> {
        self.require_creds()?;
        let asset = self.resolve_asset(&normalize_rel(path))?;
        if optimized && asset.resource_type != "raw" {
            if let Some((head, tail)) = asset.secure_url.split_once("/upload/") {
                return Ok(format!("{head}/upload/f_auto,q_auto/{tail}"));
            }
        }
        Ok(asset.secure_url)
    }

    /// Fetches a lightweight 384px PNG thumbnail from Cloudinary's CDN without downloading
    /// the original full-resolution image or video.
    pub fn thumbnail(&self, path: &str) -> RemoteResult<Option<Vec<u8>>> {
        self.require_creds()?;
        let asset = match self.resolve_asset(&normalize_rel(path)) {
            Ok(a) => a,
            Err(_) => return Ok(None),
        };
        if asset.resource_type == "raw" {
            return Ok(None);
        }
        let Some(thumb_url) = build_thumbnail_url(&asset.secure_url) else {
            return Ok(None);
        };
        let mut out = Vec::new();
        let status = self.transport.send(
            Request {
                method: "GET",
                url: thumb_url,
                headers: Vec::new(),
                body: Body::Empty,
                elsewhere: Vec::new(),
            },
            &mut out,
            &mut |_| true,
        )?;
        if (200..=299).contains(&status) && !out.is_empty() {
            Ok(Some(out))
        } else {
            Ok(None)
        }
    }

    /// Uploads bytes from `reader` to `path` via Cloudinary's signed auto-upload endpoint.
    pub fn upload(
        &self,
        path: &str,
        reader: &mut dyn Read,
        _len: u64,
        progress: Progress<'_>,
    ) -> RemoteResult<()> {
        self.require_creds()?;
        let rel = normalize_rel(path);
        let raw_folder = parent_rel(&rel);
        // Smart Library paths (`@images`, `@videos`, `@audio`, `@files`) are virtual views,
        // so dropping into them uploads to the account root instead of creating `@...` folders.
        let folder = if raw_folder.starts_with('@') {
            String::new()
        } else {
            raw_folder.clone()
        };
        let filename = rel.rsplit('/').next().unwrap_or("upload");
        let public_id = strip_ext(filename);

        let mut file_bytes = Vec::new();
        reader.read_to_end(&mut file_bytes)?;
        if !progress(0) {
            return Err(RemoteError::Cancelled);
        }

        let ext = filename
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_audio_ext = matches!(
            ext.as_str(),
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "opus" | "wma"
        );
        let ts = now_unix_secs().to_string();
        let mut sign_fields: Vec<(&str, &str)> = vec![("public_id", public_id), ("timestamp", &ts)];
        if !folder.is_empty() {
            sign_fields.push(("asset_folder", &folder));
            sign_fields.push(("folder", &folder));
        }
        if is_audio_ext {
            sign_fields.push(("tags", "audio"));
        }
        let sig = self.sign_params(&sign_fields);

        let boundary = format!("----ArkeCloudinaryBoundary{ts}");
        let mut body = Vec::with_capacity(file_bytes.len() + 1024);
        push_form_field(&mut body, &boundary, "api_key", &self.api_key);
        push_form_field(&mut body, &boundary, "timestamp", &ts);
        push_form_field(&mut body, &boundary, "signature", &sig);
        push_form_field(&mut body, &boundary, "public_id", public_id);
        if !folder.is_empty() {
            push_form_field(&mut body, &boundary, "folder", &folder);
            push_form_field(&mut body, &boundary, "asset_folder", &folder);
        }
        if is_audio_ext {
            push_form_field(&mut body, &boundary, "tags", "audio");
        }
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&file_bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let url = format!("{API_BASE}/{}/auto/upload", encode_segment(&self.cloud_name));
        let ct = format!("multipart/form-data; boundary={boundary}");
        log::info!(
            "cloudinary upload start: cloud={} folder={:?} file={filename} bytes={}",
            self.cloud_name,
            folder,
            file_bytes.len()
        );
        let resp = self.send_json("POST", url, false, Body::Bytes(&body), Some(&ct))?;
        let uploaded_id = resp
            .get("public_id")
            .and_then(|v| v.as_str())
            .unwrap_or(public_id);
        let uploaded_type = resp
            .get("resource_type")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let uploaded_url = resp
            .get("secure_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        log::info!(
            "cloudinary upload done: cloud={} public_id={uploaded_id} type={uploaded_type} url={uploaded_url}",
            self.cloud_name
        );
        let _ = progress(file_bytes.len() as u64);
        self.cache.remove(&self.cloud_name, &rel);
        self.cache.invalidate_folder(&self.cloud_name, &parent_rel(&rel));
        for lib in ["@images", "@videos", "@audio", "@files"] {
            self.cache.remove(&self.cloud_name, lib);
        }
        Ok(())
    }

    fn resolve_asset(&self, rel: &str) -> RemoteResult<CachedAsset> {
        if let Some(asset) = self.cache.get_asset(&self.cloud_name, rel) {
            return Ok(asset);
        }
        let parent = parent_rel(rel);
        let _ = self.list(&parent)?;
        self.cache
            .get_asset(&self.cloud_name, rel)
            .ok_or(RemoteError::NotFound)
    }
}

struct LimitedWriter<'a> {
    inner: &'a mut Vec<u8>,
    limit: usize,
}

impl Write for LimitedWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let remaining = self.limit.saturating_sub(self.inner.len());
        if remaining == 0 {
            return Ok(buf.len());
        }
        let take = buf.len().min(remaining);
        self.inner.extend_from_slice(&buf[..take]);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn push_form_field(out: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    out.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        )
        .as_bytes(),
    );
}

fn build_thumbnail_url(secure_url: &str) -> Option<String> {
    let marker = "/upload/";
    let idx = secure_url.find(marker)?;
    let (head, tail) = secure_url.split_at(idx + marker.len());
    Some(format!("{head}w_384,h_384,c_limit,f_png/{tail}"))
}

fn normalize_rel(path: &str) -> String {
    path.trim_matches(['/', '\\']).replace('\\', "/")
}

fn parent_rel(rel: &str) -> String {
    match rel.rsplit_once('/') {
        Some((p, _)) => p.to_owned(),
        None => String::new(),
    }
}

fn join_rel(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn strip_ext(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

fn encode_segment(s: &str) -> String {
    utf8_percent_encode(s, PATH_SET).to_string()
}

fn encode_path(rel: &str) -> String {
    rel.split('/')
        .filter(|s| !s.is_empty())
        .map(encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn parse_iso_time(s: &str) -> Option<SystemTime> {
    let ts: jiff::Timestamp = s.parse().ok()?;
    let secs = ts.as_second();
    if secs >= 0 {
        Some(UNIX_EPOCH + Duration::from_secs(secs.cast_unsigned()))
    } else {
        None
    }
}
