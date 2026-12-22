#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;

const HUB_CAP_BASE: &str = "https://hubcapmanifest.com";
const STEAM_STORE_BASE: &str = "https://store.steampowered.com";
const KEY_SETTING: &str = "hubcap_api_key";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) GreenST/0.1";

// ---------------------------------------------------------------------------
// SQLite (configurações)
// ---------------------------------------------------------------------------

fn db_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("Falha ao obter diretório de configuração: {e}"))?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Falha ao criar diretório de configuração: {e}"))?;
    Ok(dir.join("green-st.sqlite"))
}

fn open_db(app: &AppHandle) -> Result<Connection, String> {
    let conn =
        Connection::open(db_path(app)?).map_err(|e| format!("Falha ao abrir SQLite: {e}"))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS settings (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );",
    )
    .map_err(|e| format!("Falha ao inicializar tabela settings: {e}"))?;
    Ok(conn)
}

fn get_setting(app: &AppHandle, key: &str) -> Result<Option<String>, String> {
    let conn = open_db(app)?;
    let mut stmt = conn
        .prepare("SELECT value FROM settings WHERE key = ?1")
        .map_err(|e| e.to_string())?;
    let mut rows = stmt.query(params![key]).map_err(|e| e.to_string())?;
    if let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let value: String = row.get(0).map_err(|e| e.to_string())?;
        Ok(Some(value))
    } else {
        Ok(None)
    }
}

fn set_setting(app: &AppHandle, key: &str, value: Option<&str>) -> Result<(), String> {
    let conn = open_db(app)?;
    match value {
        Some(v) => conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, v],
            )
            .map_err(|e| format!("Falha ao salvar configuração: {e}"))?,
        None => conn
            .execute("DELETE FROM settings WHERE key = ?1", params![key])
            .map_err(|e| format!("Falha ao remover configuração: {e}"))?,
    };
    Ok(())
}

fn require_api_key(app: &AppHandle) -> Result<String, String> {
    match get_setting(app, KEY_SETTING)? {
        Some(k) if !k.trim().is_empty() => Ok(k),
        _ => Err(
            "Nenhuma API key do HubCap configurada. Abra as configurações e salve sua chave."
                .into(),
        ),
    }
}

fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 12 {
        return "•".repeat(chars.len().max(4));
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

fn download_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .download_dir()
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| format!("Falha ao resolver pasta de download: {e}"))?;
    let dir = base.join("GreenST-Manifests");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Falha ao criar pasta de manifestos: {e}"))?;
    Ok(dir)
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(45))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Falha ao criar cliente HTTP: {e}"))
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push('…');
        out
    }
}

// ---------------------------------------------------------------------------
// Configurações
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    hubcap_key_set: bool,
    hubcap_key_preview: Option<String>,
    db_path: String,
    download_dir: String,
}

fn build_settings_view(app: &AppHandle) -> Result<SettingsView, String> {
    let key = get_setting(app, KEY_SETTING)?;
    Ok(SettingsView {
        hubcap_key_set: key
            .as_deref()
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false),
        hubcap_key_preview: key
            .as_deref()
            .filter(|k| !k.trim().is_empty())
            .map(mask_key),
        db_path: db_path(app)?.to_string_lossy().to_string(),
        download_dir: download_dir(app)?.to_string_lossy().to_string(),
    })
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Result<SettingsView, String> {
    build_settings_view(&app)
}

#[tauri::command]
fn save_hubcap_api_key(app: AppHandle, api_key: String) -> Result<SettingsView, String> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        set_setting(&app, KEY_SETTING, None)?;
    } else {
        set_setting(&app, KEY_SETTING, Some(trimmed))?;
    }
    build_settings_view(&app)
}

// ---------------------------------------------------------------------------
// Steam — busca
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
struct SteamSearchPrice {
    currency: String,
    initial: u64,
    #[serde(rename = "final")]
    final_price: u64,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct SteamPlatforms {
    #[serde(default)]
    windows: bool,
    #[serde(default)]
    mac: bool,
    #[serde(default)]
    linux: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct SteamSearchItem {
    id: u64,
    name: String,
    #[serde(rename = "type", default)]
    item_type: String,
    #[serde(default)]
    price: Option<SteamSearchPrice>,
    #[serde(default)]
    tiny_image: Option<String>,
    #[serde(default)]
    platforms: Option<SteamPlatforms>,
}

#[derive(Debug, Deserialize)]
struct SteamSearchResponse {
    #[serde(default)]
    total: u32,
    #[serde(default)]
    items: Vec<SteamSearchItem>,
}

#[tauri::command]
async fn search_games(query: String) -> Result<Value, String> {
    let term = query.trim();
    if term.is_empty() {
        return Err("Digite o nome de um jogo para buscar.".into());
    }

    let client = http_client()?;
    let resp = client
        .get(format!("{STEAM_STORE_BASE}/api/storesearch/"))
        .query(&[("term", term), ("l", "brazilian"), ("cc", "br")])
        .send()
        .await
        .map_err(|e| format!("Erro ao consultar a Steam: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("Steam retornou HTTP {}.", status.as_u16()));
    }

    let parsed: SteamSearchResponse = resp
        .json()
        .await
        .map_err(|e| format!("Resposta inesperada da Steam: {e}"))?;

    let items: Vec<SteamSearchItem> = parsed
        .items
        .into_iter()
        .filter(|i| i.item_type.is_empty() || i.item_type == "app")
        .collect();

    Ok(json!({
        "total": parsed.total,
        "items": items,
    }))
}

// ---------------------------------------------------------------------------
// Steam — detalhes
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PriceInfo {
    currency: String,
    initial: u64,
    final_price: u64,
    discount_percent: u32,
    final_formatted: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GameDetails {
    appid: u64,
    name: String,
    app_type: String,
    short_description: String,
    about_the_game: String,
    header_image: Option<String>,
    capsule_image: Option<String>,
    developers: Vec<String>,
    publishers: Vec<String>,
    genres: Vec<String>,
    release_date: String,
    coming_soon: bool,
    is_free: bool,
    price: Option<PriceInfo>,
    platforms: Vec<String>,
    store_url: String,
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn str_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
async fn get_game_details(appid: u64) -> Result<GameDetails, String> {
    let client = http_client()?;
    let resp = client
        .get(format!("{STEAM_STORE_BASE}/api/appdetails"))
        .query(&[
            ("appids", appid.to_string()),
            ("cc", "br".to_string()),
            ("l", "brazilian".to_string()),
        ])
        .send()
        .await
        .map_err(|e| format!("Erro ao consultar a Steam: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("Steam retornou HTTP {}.", status.as_u16()));
    }

    let root: Value = resp
        .json()
        .await
        .map_err(|e| format!("Resposta inesperada da Steam: {e}"))?;

    let entry = root
        .get(appid.to_string())
        .ok_or_else(|| "App não encontrado na resposta da Steam.".to_string())?;

    if entry.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(
            "A Steam não retornou detalhes para este app (pode estar indisponível na região)."
                .into(),
        );
    }

    let data = entry
        .get("data")
        .ok_or_else(|| "Resposta da Steam sem campo 'data'.".to_string())?;

    let text = |key: &str| {
        data.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let opt_text = |key: &str| {
        data.get(key)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(String::from)
    };

    let genres = data
        .get("genres")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|g| {
                    g.get("description")
                        .and_then(Value::as_str)
                        .map(String::from)
                })
                .collect()
        })
        .unwrap_or_default();

    let mut platforms = Vec::new();
    if let Some(p) = data.get("platforms") {
        if p.get("windows").and_then(Value::as_bool) == Some(true) {
            platforms.push("Windows".to_string());
        }
        if p.get("mac").and_then(Value::as_bool) == Some(true) {
            platforms.push("macOS".to_string());
        }
        if p.get("linux").and_then(Value::as_bool) == Some(true) {
            platforms.push("Linux".to_string());
        }
    }

    let price = data.get("price_overview").and_then(|p| {
        Some(PriceInfo {
            currency: p.get("currency")?.as_str()?.to_string(),
            initial: p.get("initial")?.as_u64()?,
            final_price: p.get("final")?.as_u64()?,
            discount_percent: p
                .get("discount_percent")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32,
            final_formatted: p.get("final_formatted")?.as_str()?.to_string(),
        })
    });

    let release_date = data
        .get("release_date")
        .and_then(|r| r.get("date"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let coming_soon = data
        .get("release_date")
        .and_then(|r| r.get("coming_soon"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let about = data
        .get("about_the_game")
        .and_then(Value::as_str)
        .unwrap_or("");
    let short = data
        .get("short_description")
        .and_then(Value::as_str)
        .unwrap_or("");

    Ok(GameDetails {
        appid,
        name: text("name"),
        app_type: text("type"),
        short_description: short.to_string(),
        about_the_game: strip_html(about),
        header_image: opt_text("header_image"),
        capsule_image: opt_text("capsule_image"),
        developers: str_array(data.get("developers")),
        publishers: str_array(data.get("publishers")),
        genres,
        release_date,
        coming_soon,
        is_free: data
            .get("is_free")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        price,
        platforms,
        store_url: format!("{STEAM_STORE_BASE}/app/{appid}/"),
    })
}

// ---------------------------------------------------------------------------
// HubCap
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct HeaderPair {
    name: String,
    value: String,
}

fn collect_hubcap_headers(headers: &reqwest::header::HeaderMap) -> Vec<HeaderPair> {
    const WANTED: &[&str] = &[
        "content-type",
        "content-length",
        "content-disposition",
        "x-api-version",
        "x-api-key-expires-in",
        "x-app-id",
        "x-game-name",
        "x-auto-update-enabled",
        "x-update-status",
        "x-update-reason",
        "x-file-size",
    ];
    WANTED
        .iter()
        .filter_map(|name| {
            headers
                .get(*name)
                .and_then(|v| v.to_str().ok())
                .map(|v| HeaderPair {
                    name: (*name).to_string(),
                    value: v.to_string(),
                })
        })
        .collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HubcapStatus {
    appid: u64,
    http_status: u16,
    body: Value,
    headers: Vec<HeaderPair>,
}

#[tauri::command]
async fn hubcap_status(app: AppHandle, appid: u64) -> Result<HubcapStatus, String> {
    let key = require_api_key(&app)?;
    let client = http_client()?;
    let resp = client
        .get(format!("{HUB_CAP_BASE}/api/v1/status/{appid}"))
        .bearer_auth(&key)
        .send()
        .await
        .map_err(|e| format!("Erro ao contatar o HubCap: {e}"))?;

    let status = resp.status();
    let headers = collect_hubcap_headers(resp.headers());
    let text = resp.text().await.unwrap_or_default();

    if !status.is_success() {
        return Err(format!(
            "HubCap retornou HTTP {}: {}",
            status.as_u16(),
            truncate(text.trim(), 300)
        ));
    }

    let body: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    Ok(HubcapStatus {
        appid,
        http_status: status.as_u16(),
        body,
        headers,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressPayload {
    appid: u64,
    downloaded: u64,
    total: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadResult {
    appid: u64,
    http_status: u16,
    file_name: String,
    saved_path: String,
    bytes: u64,
    content_type: Option<String>,
    headers: Vec<HeaderPair>,
}

fn parse_filename(content_disposition: &str) -> Option<String> {
    for part in content_disposition.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("filename=") {
            let name = rest.trim().trim_matches('"').trim();
            // Alguns servidores enviam filename*=UTF-8''nome
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "manifest.zip".to_string()
    } else {
        cleaned
    }
}

#[tauri::command]
async fn download_manifest(app: AppHandle, appid: u64) -> Result<DownloadResult, String> {
    let key = require_api_key(&app)?;
    let client = http_client()?;
    let resp = client
        .get(format!("{HUB_CAP_BASE}/api/v1/manifest/{appid}"))
        .bearer_auth(&key)
        .send()
        .await
        .map_err(|e| format!("Erro ao contatar o HubCap: {e}"))?;

    let status = resp.status();
    let headers_vec = collect_hubcap_headers(resp.headers());
    let content_length = resp.content_length();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);

    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!(
            "HubCap retornou HTTP {}: {}",
            status.as_u16(),
            truncate(text.trim(), 300)
        ));
    }

    let file_name = resp
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_filename)
        .map(|n| sanitize_filename(&n))
        .unwrap_or_else(|| format!("{appid}_manifest.zip"));

    let dir = download_dir(&app)?;
    let final_path = dir.join(&file_name);
    let temp_path = dir.join(format!("{file_name}.part"));

    let mut file = tokio::fs::File::create(&temp_path)
        .await
        .map_err(|e| format!("Falha ao criar arquivo temporário: {e}"))?;

    let mut downloaded: u64 = 0;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Falha durante o download: {e}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Falha ao gravar arquivo: {e}"))?;
        downloaded += chunk.len() as u64;
        let _ = app.emit(
            "manifest-progress",
            ProgressPayload {
                appid,
                downloaded,
                total: content_length,
            },
        );
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&temp_path, &final_path)
        .map_err(|e| format!("Falha ao finalizar o arquivo: {e}"))?;

    Ok(DownloadResult {
        appid,
        http_status: status.as_u16(),
        file_name,
        saved_path: final_path.to_string_lossy().to_string(),
        bytes: downloaded,
        content_type,
        headers: headers_vec,
    })
}

// ---------------------------------------------------------------------------
// Entrypoint
// ---------------------------------------------------------------------------

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_hubcap_api_key,
            search_games,
            get_game_details,
            hubcap_status,
            download_manifest
        ])
        .run(tauri::generate_context!())
        .expect("erro ao executar a aplicação Tauri");
}
