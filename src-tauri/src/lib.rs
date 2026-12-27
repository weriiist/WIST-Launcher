use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::Sha1;
use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Semaphore;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

const DISCORD_APP_ID: &str = "1586301799336382537";

#[derive(Clone, Debug)]
struct DiscordStatus {
    details: String,
    state: String,
    start_ts: i64,
}

static DISCORD_STATE: OnceLock<Mutex<DiscordStatus>> = OnceLock::new();

fn current_unix_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn update_discord_presence(details: &str, state: &str) {
    if let Some(lock) = DISCORD_STATE.get() {
        if let Ok(mut st) = lock.lock() {
            st.details = details.to_string();
            st.state = state.to_string();
            st.start_ts = current_unix_ts();
        }
    }
}

fn start_discord_worker() {
    let init = DiscordStatus {
        details: "В меню WIST Launcher v0.4.0".to_string(),
        state: "Выбирает сборку Fabric".to_string(),
        start_ts: current_unix_ts(),
    };
    let _ = DISCORD_STATE.set(Mutex::new(init));

    std::thread::spawn(|| {
        let mut client: Option<DiscordIpcClient> = None;
        let mut last_sent = String::new();

        loop {
            let snapshot = DISCORD_STATE
                .get()
                .and_then(|m| m.lock().ok().map(|s| s.clone()));

            if let Some(st) = snapshot {
                if client.is_none() {
                    if let Ok(mut c) = DiscordIpcClient::new(DISCORD_APP_ID) {
                        if c.connect().is_ok() {
                            client = Some(c);
                            last_sent.clear();
                        }
                    }
                }

                if let Some(ref mut c) = client {
                    let sig = format!("{}|{}", st.details, st.state);
                    if sig != last_sent {
                        let payload = activity::Activity::new()
                            .details(&st.details)
                            .state(&st.state)
                            .timestamps(activity::Timestamps::new().start(st.start_ts))
                            .assets(
                                activity::Assets::new()
                                    .large_image("wist_logo")
                                    .large_text("WIST Launcher • Ultra-Optimized"),
                            );
                        if c.set_activity(payload).is_ok() {
                            last_sent = sig;
                        } else {
                            let _ = c.close();
                            client = None;
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Account {
    pub username: String,
    pub uuid: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LauncherConfig {
    pub accounts: Vec<Account>,
    pub active_username: String,
    pub selected_version: String,
    pub ram_mb: u32,
    pub java_path: String,
    #[serde(default = "default_true")]
    pub auto_java: bool,
    #[serde(default = "default_true")]
    pub high_priority: bool,
    #[serde(default)]
    pub close_on_launch: bool,
    #[serde(default)]
    pub last_server: String,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ModrinthHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct LaunchProfileCache {
    #[serde(default)]
    cache_rev: u8,
    #[serde(default)]
    game_version: String,
    main_class: String,
    asset_index_id: String,
    classpath: Vec<String>,
    #[serde(default)]
    extra_jvm_args: Vec<String>,
    #[serde(default)]
    classpath_sig: String,
}

const CURRENT_CACHE_REV: u8 = 7;

#[derive(Serialize, Clone)]
struct ProgressPayload {
    stage: String,
    percent: u8,
}

fn get_base_dir() -> PathBuf {
    let mut dir = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    dir.push("WIST-Launcher");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn generate_offline_uuid(username: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{}", username).as_bytes());
    let mut bytes = hasher.finalize();
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

fn detect_java_internal() -> String {
    if let Ok(java_home) = std::env::var("JAVA_HOME") {
        let javaw = Path::new(&java_home).join("bin").join("javaw.exe");
        if javaw.exists() {
            return javaw.to_string_lossy().to_string();
        }
    }
    let candidates = [
        r"C:\Program Files\Zulu",
        r"C:\Program Files\Eclipse Adoptium",
        r"C:\Program Files\Java",
        r"C:\Program Files\BellSoft",
        r"C:\Program Files\Microsoft",
        r"C:\Program Files (x86)\Java",
    ];
    for base in candidates {
        if let Ok(entries) = fs::read_dir(base) {
            for entry in entries.flatten() {
                let javaw = entry.path().join("bin").join("javaw.exe");
                if javaw.exists() {
                    return javaw.to_string_lossy().to_string();
                }
            }
        }
    }
    String::new()
}

fn find_javaw_recursive(dir: &Path) -> Option<PathBuf> {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some("javaw.exe") {
                let path_lower = p.to_string_lossy().to_lowercase();
                if !path_lower.contains("crac") {
                    return Some(p);
                }
            } else if p.is_dir() {
                if let Some(found) = find_javaw_recursive(&p) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn required_java_major(game_version: &str) -> u8 {
    if game_version == "1.16.5" {
        17
    } else if game_version.starts_with("26.") {
        25
    } else {
        21
    }
}

async fn ensure_zulu_java(
    client: &reqwest::Client,
    game_version: &str,
    emit: &impl Fn(&str, u8),
) -> Result<String, String> {
    let major = required_java_major(game_version);
    let runtime_dir = get_base_dir().join("runtime").join(format!("zulu-{}", major));
    let version_marker = runtime_dir.join(".version");

    if let Ok(entries) = fs::read_dir(&runtime_dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().to_lowercase().contains("crac") {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    let marker_ok = fs::read_to_string(&version_marker)
        .map(|s| s.trim() == major.to_string())
        .unwrap_or(false);

    if marker_ok {
        if let Some(existing) = find_javaw_recursive(&runtime_dir) {
            return Ok(existing.to_string_lossy().to_string());
        }
    }

    emit(
        &format!("Автозагрузка быстрой Java Azul Zulu {}...", major),
        3,
    );
    let _ = fs::remove_dir_all(&runtime_dir);
    fs::create_dir_all(&runtime_dir).map_err(|e| e.to_string())?;

    let azul_host = ["api", "azul", "com"].join(".");
    let api_url = format!(
        "https://{}/metadata/v1/zulu/packages/?java_version={}&os=windows&arch=x86&hw_bitness=64&ext=zip&bundle_type=jre&javafx_bundled=false&crac_supported=false&release_status=ga&availability_types=CA&page_size=5",
        azul_host, major
    );

    let pkgs: Value = client
        .get(&api_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка запроса Azul API: {}", e))?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let download_url = pkgs
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|item| {
                    let name = item["name"].as_str().unwrap_or("").to_lowercase();
                    !name.contains("crac") && name.contains("win_x64")
                })
                .or_else(|| arr.first())
        })
        .and_then(|item| item["download_url"].as_str())
        .ok_or_else(|| format!("Не найдена стабильная сборка Azul Zulu {}", major))?;

    let resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка скачивания Azul Zulu: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {} при загрузке Azul Zulu", resp.status()));
    }

    let zip_bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    emit(&format!("Распаковка Azul Zulu {}...", major), 4);

    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let outpath = match file.enclosed_name() {
            Some(path) => runtime_dir.join(path),
            None => continue,
        };
        if file.name().ends_with('/') {
            fs::create_dir_all(&outpath)
                .map_err(|e| format!("Не удалось создать папку Java {}: {}", outpath.display(), e))?;
        } else {
            if let Some(parent) = outpath.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Не удалось создать папку Java {}: {}", parent.display(), e))?;
            }
            let mut outfile = fs::File::create(&outpath)
                .map_err(|e| format!("Не удалось создать файл Java {}: {}", outpath.display(), e))?;
            std::io::copy(&mut file, &mut outfile)
                .map_err(|e| format!("Не удалось распаковать Java {}: {}", outpath.display(), e))?;
        }
    }

    let found = find_javaw_recursive(&runtime_dir)
        .map(|p| p.to_string_lossy().to_string())
        .ok_or_else(|| "javaw.exe не найден после распаковки Azul Zulu".to_string())?;
    fs::write(&version_marker, major.to_string())
        .map_err(|e| format!("Не удалось сохранить маркер версии Java: {}", e))?;
    Ok(found)
}

#[tauri::command]
fn load_config() -> LauncherConfig {
    let cfg_path = get_base_dir().join("config.json");
    let cfg = if let Ok(data) = fs::read_to_string(&cfg_path) {
        serde_json::from_str::<LauncherConfig>(&data).unwrap_or_else(|_| {
            let default_user = "WIST_Player".to_string();
            LauncherConfig {
                accounts: vec![Account {
                    username: default_user.clone(),
                    uuid: generate_offline_uuid(&default_user),
                }],
                active_username: default_user,
                selected_version: "1.21.4".to_string(),
                ram_mb: 4096,
                java_path: detect_java_internal(),
                auto_java: true,
                high_priority: true,
                close_on_launch: false,
                last_server: String::new(),
            }
        })
    } else {
        let default_user = "WIST_Player".to_string();
        LauncherConfig {
            accounts: vec![Account {
                username: default_user.clone(),
                uuid: generate_offline_uuid(&default_user),
            }],
            active_username: default_user,
            selected_version: "1.21.4".to_string(),
            ram_mb: 4096,
            java_path: detect_java_internal(),
            auto_java: true,
            high_priority: true,
            close_on_launch: false,
            last_server: String::new(),
        }
    };
    let _ = save_config(cfg.clone());

    // Java is prepared by launch_minecraft only. This avoids two installers writing
    // to the same runtime directory when the user presses Play during preload.

    cfg
}

#[tauri::command]
fn save_config(config: LauncherConfig) -> Result<(), String> {
    let cfg_path = get_base_dir().join("config.json");
    let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    fs::write(cfg_path, json).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_offline_account(username: String) -> Account {
    let clean = username.trim().to_string();
    Account {
        uuid: generate_offline_uuid(&clean),
        username: clean,
    }
}

#[tauri::command]
fn auto_detect_java() -> String {
    detect_java_internal()
}

#[tauri::command]
fn open_mods_folder(game_version: String) -> Result<(), String> {
    let dir = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("mods");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn open_instance_folder(game_version: String) -> Result<(), String> {
    let dir = get_base_dir().join("instances").join(&game_version);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn get_last_visited_server(game_version: String, fallback: String) -> String {
    let servers_dat = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("servers.dat");
    if let Ok(bytes) = fs::read(&servers_dat) {
        let needle = b"\x08\x00\x02ip";
        let mut last_found: Option<String> = None;
        let mut idx = 0;
        while idx + needle.len() + 2 <= bytes.len() {
            if &bytes[idx..idx + needle.len()] == needle {
                let len_pos = idx + needle.len();
                let str_len = u16::from_be_bytes([bytes[len_pos], bytes[len_pos + 1]]) as usize;
                let str_start = len_pos + 2;
                if str_start + str_len <= bytes.len() {
                    if let Ok(ip_str) = std::str::from_utf8(&bytes[str_start..str_start + str_len]) {
                        let clean = ip_str.trim();
                        if !clean.is_empty() {
                            last_found = Some(clean.to_string());
                        }
                    }
                }
                idx = str_start + str_len;
            } else {
                idx += 1;
            }
        }
        if let Some(ip) = last_found {
            return ip;
        }
    }
    fallback
}

#[tauri::command]
fn clear_version_cache(game_version: String) -> Result<(), String> {
    let cache_file = get_base_dir()
        .join("versions")
        .join(&game_version)
        .join("launch_cache.json");
    if cache_file.exists() {
        fs::remove_file(cache_file).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn search_modrinth_mods(query: String, game_version: String) -> Result<Vec<ModrinthHit>, String> {
    let client = reqwest::Client::builder()
        .user_agent("WIST-Launcher/0.4.0")
        .build()
        .map_err(|e| e.to_string())?;

    let facets = format!(
        "[[\"categories:fabric\"],[\"versions:{}\"],[\"project_type:mod\"]]",
        game_version
    );
    let modrinth_host = ["api", "modrinth", "com"].join(".");
    let url = format!("https://{}/v2/search", modrinth_host);

    let resp: Value = client
        .get(&url)
        .query(&[
            ("query", query.trim()),
            ("facets", facets.as_str()),
            ("limit", "20"),
            ("index", "downloads"),
        ])
        .send()
        .await
        .map_err(|e| format!("Ошибка поиска Modrinth: {}", e))?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let mut results = Vec::new();
    if let Some(hits) = resp["hits"].as_array() {
        for h in hits {
            results.push(ModrinthHit {
                project_id: h["project_id"].as_str().unwrap_or("").to_string(),
                slug: h["slug"].as_str().unwrap_or("").to_string(),
                title: h["title"].as_str().unwrap_or("Unknown").to_string(),
                description: h["description"].as_str().unwrap_or("").to_string(),
                icon_url: h["icon_url"].as_str().map(|s| s.to_string()),
                downloads: h["downloads"].as_u64().unwrap_or(0),
            });
        }
    }
    Ok(results)
}

#[tauri::command]
async fn install_modrinth_mod(project_id: String, game_version: String) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .user_agent("WIST-Launcher/0.4.0")
        .build()
        .map_err(|e| e.to_string())?;

    let modrinth_host = ["api", "modrinth", "com"].join(".");
    let url = format!("https://{}/v2/project/{}/version", modrinth_host, project_id);

    let loaders_param = "[\"fabric\"]";
    let versions_param = format!("[\"{}\"]", game_version);

    let versions: Value = client
        .get(&url)
        .query(&[
            ("loaders", loaders_param),
            ("game_versions", versions_param.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("Ошибка получения версий мода: {}", e))?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let first_ver = versions
        .as_array()
        .and_then(|arr| arr.first())
        .ok_or_else(|| format!("Нет совместимой версии мода под Fabric {}", game_version))?;

    let files = first_ver["files"]
        .as_array()
        .ok_or("У мода не найдены файлы для скачивания")?;

    let primary_file = files
        .iter()
        .find(|f| f["primary"].as_bool() == Some(true))
        .or_else(|| files.first())
        .ok_or("Файл .jar не найден")?;

    let file_url = primary_file["url"]
        .as_str()
        .ok_or("Пустая ссылка на скачивание")?;
    let filename = primary_file["filename"]
        .as_str()
        .unwrap_or("mod.jar")
        .to_string();

    let mods_dir = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("mods");
    fs::create_dir_all(&mods_dir).map_err(|e| e.to_string())?;

    let target_path = mods_dir.join(&filename);
    let resp = client
        .get(file_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка скачивания {}: {}", filename, e))?;

    if !resp.status().is_success() {
        return Err(format!(
            "HTTP {} при скачивании {}",
            resp.status(),
            filename
        ));
    }

    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() < 64 {
        return Err(format!("Файл {} слишком мал, вероятно ошибка", filename));
    }
    fs::write(&target_path, &bytes).map_err(|e| e.to_string())?;

    Ok(filename)
}

#[tauri::command]
fn list_installed_mods(game_version: String) -> Vec<String> {
    let mods_dir = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("mods");
    let mut list = Vec::new();
    if let Ok(entries) = fs::read_dir(mods_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.ends_with(".jar") {
                    list.push(name.to_string());
                }
            }
        }
    }
    list.sort();
    list
}

#[tauri::command]
fn delete_installed_mod(game_version: String, filename: String) -> Result<(), String> {
    if filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || !filename.ends_with(".jar")
    {
        return Err("Недопустимое имя файла".to_string());
    }
    let target = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("mods")
        .join(&filename);
    if target.exists() {
        fs::remove_file(target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn download_if_missing_sha1(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    expected_sha1: Option<&str>,
) -> Result<(), String> {
    if path.exists() {
        if let Some(expected) = expected_sha1 {
            if let Ok(bytes) = fs::read(path) {
                let mut hasher = Sha1::new();
                hasher.update(&bytes);
                let actual = format!("{:x}", hasher.finalize());
                if actual.eq_ignore_ascii_case(expected) {
                    return Ok(());
                }
            }
            let _ = fs::remove_file(path);
        } else if fs::metadata(path).map(|m| m.len() > 0).unwrap_or(false) {
            return Ok(());
        } else {
            let _ = fs::remove_file(path);
        }
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать папку {}: {}", parent.display(), e))?;
    }

    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Ошибка сети {}: {}", url, e))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {} при загрузке {}", response.status(), url));
    }

    let bytes = response.bytes().await.map_err(|e| format!("Ошибка чтения загрузки {}: {}", url, e))?;
    if bytes.is_empty() {
        return Err(format!("Сервер вернул пустой файл: {}", url));
    }

    if let Some(expected) = expected_sha1 {
        let mut hasher = Sha1::new();
        hasher.update(&bytes);
        let actual = format!("{:x}", hasher.finalize());
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!("SHA-1 не совпадает для {}: ожидался {}, получен {}", path.display(), expected, actual));
        }
    }

    // Write beside the destination, then rename: interrupted downloads never
    // leave a truncated file that the next launch could mistake for a complete one.
    let file_name = path.file_name()
        .ok_or_else(|| format!("Некорректный путь для загрузки: {}", path.display()))?;
    let mut temp_name = file_name.to_os_string();
    temp_name.push(".part");
    let temp_path = path.with_file_name(temp_name);
    let _ = fs::remove_file(&temp_path);
    fs::write(&temp_path, &bytes)
        .map_err(|e| format!("Не удалось записать временный файл {}: {}", temp_path.display(), e))?;

    if path.exists() {
        fs::remove_file(path).map_err(|e| format!("Не удалось заменить {}: {}", path.display(), e))?;
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("Не удалось завершить загрузку {}: {}", path.display(), error));
    }
    Ok(())
}

fn maven_to_path(coords: &str) -> Option<String> {
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let (classifier, ext) = if let Some(c) = parts.get(3) {
        if let Some((cl, ex)) = c.split_once('@') {
            (format!("-{}", cl), ex.to_string())
        } else {
            (format!("-{}", c), "jar".to_string())
        }
    } else {
        (String::new(), "jar".to_string())
    };
    Some(format!(
        "{}/{}/{}/{}-{}{}.{}",
        group, artifact, version, artifact, version, classifier, ext
    ))
}

fn is_windows_x64_artifact(path_str: &str) -> bool {
    let lower = path_str.to_lowercase();
    if lower.contains("arm64") || lower.contains("aarch64") {
        return false;
    }
    if lower.contains("natives-linux") || lower.contains("natives-macos") || lower.contains("natives-osx") {
        return false;
    }
    if lower.contains("natives-windows-x86") && !lower.contains("x86_64") {
        return false;
    }
    true
}

fn classpath_signature(paths: &[String]) -> String {
    let mut hasher = Md5::new();
    for p in paths {
        hasher.update(p.as_bytes());
        if let Ok(meta) = fs::metadata(p) {
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                    hasher.update(dur.as_secs().to_le_bytes());
                }
            }
            hasher.update(meta.len().to_le_bytes());
        }
    }
    format!("{:x}", hasher.finalize())
}

fn is_valid_server(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == ':' || c == '-' || c == '_')
}

async fn fetch_json_cached(
    client: &reqwest::Client,
    url: &str,
    cache_path: &Path,
    ttl_secs: u64,
) -> Result<Value, String> {
    let fresh = fs::metadata(cache_path)
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().unwrap_or_default().as_secs() < ttl_secs)
        .unwrap_or(false);
    if fresh {
        if let Ok(data) = fs::read_to_string(cache_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&data) {
                return Ok(v);
            }
        }
    }
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Ошибка сети {}: {}", url, e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} при загрузке {}", resp.status(), url));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    if let Some(parent) = cache_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(s) = serde_json::to_string(&v) {
        let _ = fs::write(cache_path, s);
    }
    Ok(v)
}
#[tauri::command]
async fn launch_minecraft(
    app: AppHandle,
    mut config: LauncherConfig,
    server_address: Option<String>,
) -> Result<String, String> {
    let game_version = config.selected_version.clone();
    let base_dir = get_base_dir();
    let libs_dir = base_dir.join("libraries");
    let assets_dir = base_dir.join("assets");
    let versions_dir = base_dir.join("versions").join(&game_version);
    let instance_dir = base_dir.join("instances").join(&game_version);
    let natives_dir = versions_dir.join("natives");
    let core_dir = base_dir.join("core");
    let cache_file = versions_dir.join("launch_cache.json");
    let logs_dir = instance_dir.join("logs");
    let meta_cache_dir = base_dir.join("cache");

    fs::create_dir_all(&libs_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(assets_dir.join("indexes")).map_err(|e| e.to_string())?;
    fs::create_dir_all(assets_dir.join("objects")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&versions_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(instance_dir.join("mods")).map_err(|e| e.to_string())?;
    fs::create_dir_all(instance_dir.join("resourcepacks")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&natives_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&core_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&logs_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&meta_cache_dir).map_err(|e| e.to_string())?;

    let emit_lock = Arc::new(Mutex::new(std::time::Instant::now()));
    let emit = |stage: &str, percent: u8| {
        let mut last = emit_lock.lock().unwrap();
        if percent < 100 && last.elapsed() < Duration::from_millis(120) {
            return;
        }
        *last = std::time::Instant::now();
        drop(last);
        let _ = app.emit(
            "launch-progress",
            ProgressPayload {
                stage: stage.to_string(),
                percent,
            },
        );
    };

    let client = reqwest::Client::builder()
        .user_agent("WIST-Launcher/0.4.0")
        .build()
        .map_err(|e| e.to_string())?;

    let mut cached_ok: Option<LaunchProfileCache> = None;
    if let Ok(cached_str) = fs::read_to_string(&cache_file) {
        if let Ok(parsed) = serde_json::from_str::<LaunchProfileCache>(&cached_str) {
            let sig = classpath_signature(&parsed.classpath);
            if parsed.cache_rev == CURRENT_CACHE_REV
                && parsed.game_version == game_version
                && parsed.classpath_sig == sig
                && parsed.classpath.iter().all(|p| Path::new(p).exists())
            {
                cached_ok = Some(parsed);
            }
        }
    }

    let java_bin = if config.auto_java || config.java_path.trim().is_empty() {
        ensure_zulu_java(&client, &game_version, &emit).await?
    } else {
        config.java_path.clone()
    };

    let profile_cache = match cached_ok {
        Some(c) => {
            emit("Мгновенный старт из кэша WIST...", 95);
            c
        }
        None => {
            build_and_cache_profile(
                &client,
                &game_version,
                &versions_dir,
                &libs_dir,
                &natives_dir,
                &assets_dir,
                &cache_file,
                &meta_cache_dir,
                &emit,
            )
            .await?
        }
    };

    emit("Запуск Minecraft с ультра-оптимизацией...", 98);

    let active_acc = config
        .accounts
        .iter()
        .find(|a| a.username == config.active_username)
        .cloned()
        .unwrap_or_else(|| Account {
            username: config.active_username.clone(),
            uuid: generate_offline_uuid(&config.active_username),
        });

    let cp_joined = profile_cache.classpath.join(";");
    let mut cmd = Command::new(&java_bin);
    cmd.current_dir(&instance_dir)
        .env("CLASSPATH", &cp_joined)
        .arg(format!("-Xmx{}M", config.ram_mb))
        .arg(format!("-Xms{}M", (config.ram_mb * 3 / 4).max(512)))
        .arg("-XX:+UseG1GC")
        .arg("-XX:MaxGCPauseMillis=20")
        .arg("-XX:+ParallelRefProcEnabled")
        .arg("-XX:+UseStringDeduplication")
        .arg("-XX:+DisableExplicitGC")
        .arg("-XX:+UnlockExperimentalVMOptions")
        .arg("-XX:G1NewSizePercent=30")
        .arg("-XX:G1MaxNewSizePercent=40")
        .arg("-XX:G1HeapRegionSize=8M")
        .arg("-XX:G1ReservePercent=20")
        .arg("-XX:G1HeapWastePercent=5")
        .arg("-XX:G1MixedGCCountTarget=4")
        .arg("-XX:InitiatingHeapOccupancyPercent=15")
        .arg("-XX:G1MixedGCLiveThresholdPercent=90")
        .arg("-XX:G1RSetUpdatingPauseTimePercent=5")
        .arg("-XX:SurvivorRatio=32")
        .arg("-XX:+PerfDisableSharedMem")
        .arg("-XX:MaxTenuringThreshold=1")
        .arg("-XX:MaxDirectMemorySize=1024M")
        .arg("-Dorg.lwjgl.util.NoChecks=true")
        .arg("-Djava.net.preferIPv4Stack=true")
        .arg("-Djava.net.preferIPv4Addresses=true")
        .arg("-Dnetworkaddress.cache.ttl=30")
        .arg("-Dlog4j2.formatMsgNoLookups=true")
        .arg(format!("-Djava.library.path={}", natives_dir.to_string_lossy()))
        .arg("-Dminecraft.launcher.brand=WIST-Launcher")
        .arg("-Dminecraft.launcher.version=0.4.0");

    let wist_core_jar = core_dir.join(format!("wist-core-{}.jar", game_version));
    let wist_core_universal = core_dir.join("wist-core.jar");
    if wist_core_jar.exists() {
        cmd.arg(format!("-Dfabric.addMods={}", wist_core_jar.to_string_lossy()));
    } else if wist_core_universal.exists() {
        cmd.arg(format!("-Dfabric.addMods={}", wist_core_universal.to_string_lossy()));
    }

    for extra in &profile_cache.extra_jvm_args {
        let trimmed = extra.trim();
        if trimmed.starts_with("-DFabricMcEmu=") {
            cmd.arg("-DFabricMcEmu=net.minecraft.client.main.Main");
        }
    }

    cmd.arg(&profile_cache.main_class)
        .arg("--username")
        .arg(&active_acc.username)
        .arg("--version")
        .arg(format!("WIST-Fabric-{}", game_version))
        .arg("--gameDir")
        .arg(instance_dir.to_string_lossy().to_string())
        .arg("--assetsDir")
        .arg(assets_dir.to_string_lossy().to_string())
        .arg("--assetIndex")
        .arg(&profile_cache.asset_index_id)
        .arg("--uuid")
        .arg(&active_acc.uuid)
        .arg("--accessToken")
        .arg("0")
        .arg("--userType")
        .arg("legacy");

    let stderr_file = fs::File::create(logs_dir.join("jvm-stderr.log")).ok();
    cmd.stderr(stderr_file.map(Stdio::from).unwrap_or(Stdio::null()));

    let mut discord_detail = format!("Играет в Minecraft {} (Fabric)", game_version);
    if let Some(ref srv) = server_address {
        let trimmed = srv.trim();
        if !trimmed.is_empty() && is_valid_server(trimmed) {
            config.last_server = trimmed.to_string();
            let _ = save_config(config.clone());
            discord_detail = format!("На сервере {} ({})", trimmed, game_version);
            if game_version == "1.16.5" {
                let parts: Vec<&str> = trimmed.split(':').collect();
                cmd.arg("--server").arg(parts[0]);
                if parts.len() > 1 {
                    cmd.arg("--port").arg(parts[1]);
                }
            } else {
                cmd.arg("--quickPlayMultiplayer").arg(trimmed);
            }
        }
    }

    #[cfg(target_os = "windows")]
    if config.high_priority {
        cmd.creation_flags(0x00008000);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Не удалось запустить Java ({}). Ошибка: {}", java_bin, e))?;

    tokio::time::sleep(Duration::from_millis(3000)).await;
    if let Ok(Some(status)) = child.try_wait() {
        let err_path = logs_dir.join("jvm-stderr.log");
        let err_out = fs::read_to_string(&err_path).unwrap_or_default();
        let first_line = err_out
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("JVM завершилась сразу после запуска");
        return Err(format!("Ошибка JVM ({}): {}", status, first_line));
    }

    emit("Игра запущена!", 100);
    let _ = app.emit("game-state", true);
    update_discord_presence(
        &discord_detail,
        &format!("Ник: {} • WIST Engine", active_acc.username),
    );

    if config.close_on_launch {
        app.exit(0);
    } else if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }

    let app_clone = app.clone();
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = app_clone.emit("game-state", false);
        update_discord_presence("В меню WIST Launcher v0.4.0", "Выбирает сборку Fabric");
        if let Some(win) = app_clone.get_webview_window("main") {
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    });

    Ok("Minecraft запущен!".to_string())
}

#[allow(clippy::too_many_arguments)]
async fn build_and_cache_profile(
    client: &reqwest::Client,
    game_version: &str,
    versions_dir: &Path,
    libs_dir: &Path,
    natives_dir: &Path,
    assets_dir: &Path,
    cache_file: &Path,
    meta_cache_dir: &Path,
    emit: &impl Fn(&str, u8),
) -> Result<LaunchProfileCache, String> {
    emit(&format!("Поиск манифеста Minecraft {}...", game_version), 8);
    let mojang_host = ["piston-meta", "mojang", "com"].join(".");
    let manifest_url = format!("https://{}/mc/game/version_manifest_v2.json", mojang_host);
    let manifest = fetch_json_cached(
        client,
        &manifest_url,
        &meta_cache_dir.join("manifest.json"),
        3600,
    )
    .await?;

    let version_url = manifest["versions"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|v| v["id"].as_str() == Some(game_version))
                .and_then(|v| v["url"].as_str())
        })
        .ok_or_else(|| format!("Версия {} ещё не вышла на серверах Mojang", game_version))?
        .to_string();

    let version_json = fetch_json_cached(
        client,
        &version_url,
        &meta_cache_dir.join(format!("version-{}.json", game_version)),
        3600,
    )
    .await?;

    emit(&format!("Получение профиля Fabric {}...", game_version), 14);
    let fabric_host = ["meta", "fabricmc", "net"].join(".");
    let fabric_api_base = format!("https://{}/v2/versions/loader/", fabric_host);
    let fabric_loaders = fetch_json_cached(
        client,
        &format!("{}{}", fabric_api_base, game_version),
        &meta_cache_dir.join(format!("fabric-loaders-{}.json", game_version)),
        3600,
    )
    .await?;

    let loader_version = fabric_loaders
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|item| item["loader"]["version"].as_str())
        .ok_or_else(|| format!("Загрузчик Fabric пока недоступен для {}", game_version))?
        .to_string();

    let fabric_profile_url = format!(
        "{}{}/{}/profile/json",
        fabric_api_base, game_version, loader_version
    );
    let fabric_profile = fetch_json_cached(
        client,
        &fabric_profile_url,
        &meta_cache_dir.join(format!("fabric-profile-{}-{}.json", game_version, loader_version)),
        86400,
    )
    .await?;

    emit("Загрузка ядра client.jar...", 22);
    let client_url = version_json["downloads"]["client"]["url"]
        .as_str()
        .ok_or("Не найдена ссылка на client.jar")?;
    let client_sha1 = version_json["downloads"]["client"]["sha1"].as_str();
    let client_jar = versions_dir.join(format!("{}.jar", game_version));
    download_if_missing_sha1(client, client_url, &client_jar, client_sha1).await?;

    let mut classpath: Vec<String> = Vec::new();
    let mut seen_libs: HashSet<String> = HashSet::new();
    let maven_host = ["maven", "fabricmc", "net"].join(".");
    let default_maven = format!("https://{}/", maven_host);

    emit("Загрузка библиотек Fabric...", 32);
    let sem = Arc::new(Semaphore::new(16));
    let mut lib_tasks = Vec::new();

    if let Some(f_libs) = fabric_profile["libraries"].as_array() {
        for lib in f_libs {
            if let Some(name) = lib["name"].as_str() {
                if let Some(rel) = maven_to_path(name) {
                    let base_url = lib["url"].as_str().unwrap_or(&default_maven);
                    let url = format!("{}{}", base_url, rel);
                    let target = libs_dir.join(&rel);
                    if seen_libs.insert(rel.clone()) {
                        classpath.push(target.to_string_lossy().to_string());
                    }
                    {
                        let permit = sem.clone().acquire_owned().await.map_err(|e| e.to_string())?;
                        let cli = client.clone();
                        let target_c = target.clone();
                        lib_tasks.push(tokio::spawn(async move {
                            let res = download_if_missing_sha1(&cli, &url, &target_c, None).await;
                            drop(permit);
                            res
                        }));
                    }
                }
            }
        }
    }

    emit("Загрузка библиотек Mojang и natives...", 46);
    let natives_marker = natives_dir.join(".extracted");
    let natives_already = natives_marker.exists()
        && fs::read_dir(natives_dir)
            .map(|entries| entries.flatten().any(|entry| {
                entry.path().extension().and_then(|ext| ext.to_str())
                    .map(|ext| ext.eq_ignore_ascii_case("dll")).unwrap_or(false)
            }))
            .unwrap_or(false);
    let mut native_archives: Vec<PathBuf> = Vec::new();

    if let Some(m_libs) = version_json["libraries"].as_array() {
        for lib in m_libs {
            let mut allowed = true;
            if let Some(rules) = lib["rules"].as_array() {
                allowed = false;
                for rule in rules {
                    let action = rule["action"].as_str().unwrap_or("allow");
                    let os_name = rule["os"]["name"].as_str();
                    if os_name.is_none() || os_name == Some("windows") {
                        allowed = action == "allow";
                    }
                }
            }
            if !allowed {
                continue;
            }

            if let Some(artifact) = lib["downloads"]["artifact"].as_object() {
                if let (Some(path_str), Some(url)) = (
                    artifact.get("path").and_then(|v| v.as_str()),
                    artifact.get("url").and_then(|v| v.as_str()),
                ) {
                    let sha1 = artifact.get("sha1").and_then(|v| v.as_str());
                    if !is_windows_x64_artifact(path_str) {
                        continue;
                    }
                    let target = libs_dir.join(path_str);
                    if seen_libs.insert(path_str.to_string()) {
                        classpath.push(target.to_string_lossy().to_string());
                    }
                    {
                        let permit = sem.clone().acquire_owned().await.map_err(|e| e.to_string())?;
                        let cli = client.clone();
                        let url_c = url.to_string();
                        let target_c = target.clone();
                        let sha1_c = sha1.map(|s| s.to_string());
                        lib_tasks.push(tokio::spawn(async move {
                            let res = download_if_missing_sha1(
                                &cli,
                                &url_c,
                                &target_c,
                                sha1_c.as_deref(),
                            )
                            .await;
                            drop(permit);
                            res
                        }));
                    }
                    if path_str.contains("natives-windows") && !natives_already {
                        native_archives.push(target.clone());
                    }
                }
            }

            if let Some(classifiers) = lib["downloads"]["classifiers"].as_object() {
                let native_key = lib["natives"]["windows"]
                    .as_str()
                    .map(|s| s.replace("${arch}", "64"))
                    .unwrap_or_else(|| "natives-windows".to_string());

                if let Some(native_obj) = classifiers.get(&native_key).and_then(|v| v.as_object()) {
                    if let (Some(path_str), Some(url)) = (
                        native_obj.get("path").and_then(|v| v.as_str()),
                        native_obj.get("url").and_then(|v| v.as_str()),
                    ) {
                        let target = libs_dir.join(path_str);
                        let classifier_sha1 = native_obj.get("sha1").and_then(|v| v.as_str()).map(str::to_string);
                        let permit = sem.clone().acquire_owned().await.map_err(|e| e.to_string())?;
                        let cli = client.clone();
                        let url_c = url.to_string();
                        let target_c = target.clone();
                        lib_tasks.push(tokio::spawn(async move {
                            let res = download_if_missing_sha1(&cli, &url_c, &target_c, classifier_sha1.as_deref()).await;
                            drop(permit);
                            res
                        }));
                        if !natives_already {
                            native_archives.push(target.clone());
                        }
                    }
                }
            }
        }
    }

    // Every library must finish successfully before native archives are opened.
    for task in lib_tasks {
        task.await
            .map_err(|e| format!("Задача загрузки библиотеки аварийно завершилась: {}", e))??;
    }

    if !natives_already {
        let mut extracted_any = false;
        for archive_path in &native_archives {
            let zip_bytes = fs::read(&archive_path)
                .map_err(|e| format!("Не удалось прочитать natives-архив {}: {}", archive_path.display(), e))?;
            let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
                .map_err(|e| format!("Повреждён natives-архив {}: {}", archive_path.display(), e))?;
            for index in 0..archive.len() {
                let mut file = archive.by_index(index)
                    .map_err(|e| format!("Ошибка чтения natives-архива {}: {}", archive_path.display(), e))?;
                let entry_name = file.name().to_string();
                if !entry_name.to_lowercase().ends_with(".dll") {
                    continue;
                }
                let filename = Path::new(&entry_name).file_name()
                    .ok_or_else(|| format!("Некорректное имя DLL в {}", archive_path.display()))?;
                let output_path = natives_dir.join(filename);
                let mut output = fs::File::create(&output_path)
                    .map_err(|e| format!("Не удалось создать {}: {}", output_path.display(), e))?;
                std::io::copy(&mut file, &mut output)
                    .map_err(|e| format!("Не удалось распаковать {}: {}", output_path.display(), e))?;
                extracted_any = true;
            }
        }
        if !extracted_any && !native_archives.is_empty() {
            return Err("Архивы natives загружены, но DLL не удалось извлечь".to_string());
        }
        if extracted_any {
            fs::write(&natives_marker, "ok")
                .map_err(|e| format!("Не удалось сохранить маркер natives: {}", e))?;
        }
    }

    classpath.push(client_jar.to_string_lossy().to_string());

    emit("16-поточная загрузка звуков и ассетов...", 65);
    let asset_index_id = version_json["assetIndex"]["id"]
        .as_str()
        .unwrap_or("1.16")
        .to_string();
    let asset_index_url = version_json["assetIndex"]["url"]
        .as_str()
        .ok_or("Не найден assetIndex")?;
    let index_file = assets_dir
        .join("indexes")
        .join(format!("{}.json", asset_index_id));
    let asset_index_sha1 = version_json["assetIndex"]["sha1"].as_str();
    download_if_missing_sha1(client, asset_index_url, &index_file, asset_index_sha1).await?;

    let index_content: Value =
        serde_json::from_str(&fs::read_to_string(&index_file).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;

    let res_host = ["resources", "download", "minecraft", "net"].join(".");
    let resources_base = format!("https://{}/", res_host);

    if let Some(objects) = index_content["objects"].as_object() {
        let sem = Arc::new(Semaphore::new(16));
        let mut tasks = Vec::new();

        for (_name, obj) in objects {
            if let Some(hash) = obj["hash"].as_str() {
                if hash.len() >= 2 {
                    let prefix = hash[0..2].to_string();
                    let hash_str = hash.to_string();
                    let obj_path = assets_dir.join("objects").join(&prefix).join(&hash_str);
                    let permit = sem.clone().acquire_owned().await.map_err(|e| e.to_string())?;
                    let cli = client.clone();
                    let url = format!("{}{}/{}", resources_base, prefix, hash_str);
                    let hash_c = hash_str.clone();
                    tasks.push(tokio::spawn(async move {
                        let res = download_if_missing_sha1(&cli, &url, &obj_path, Some(&hash_c)).await;
                        drop(permit);
                        res
                    }));
                }
            }
        }

        let total = tasks.len().max(1);
        for (done, task) in tasks.into_iter().enumerate() {
            task.await
                .map_err(|e| format!("Задача загрузки ассета аварийно завершилась: {}", e))??;
            if done % 150 == 0 {
                let pct = 65 + ((done * 30) / total) as u8;
                emit(&format!("Загрузка ассетов ({}/{})...", done, total), pct);
            }
        }
    }

    let mut extra_jvm_args = Vec::new();
    if let Some(f_jvm) = fabric_profile["arguments"]["jvm"].as_array() {
        for item in f_jvm {
            if let Some(s) = item.as_str() {
                extra_jvm_args.push(s.to_string());
            } else if let Some(val) = item["value"].as_str() {
                extra_jvm_args.push(val.to_string());
            }
        }
    }

    let main_class = fabric_profile["mainClass"]
        .as_str()
        .unwrap_or("net.fabricmc.loader.impl.launch.knot.KnotClient")
        .to_string();

    let cache = LaunchProfileCache {
        cache_rev: CURRENT_CACHE_REV,
        game_version: game_version.to_string(),
        main_class,
        asset_index_id,
        classpath_sig: classpath_signature(&classpath),
        classpath,
        extra_jvm_args,
    };
    if let Ok(json_str) = serde_json::to_string_pretty(&cache) {
        let _ = fs::write(cache_file, json_str);
    }
    Ok(cache)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    start_discord_worker();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            load_config,
            save_config,
            create_offline_account,
            auto_detect_java,
            open_mods_folder,
            open_instance_folder,
            get_last_visited_server,
            clear_version_cache,
            search_modrinth_mods,
            install_modrinth_mod,
            list_installed_mods,
            delete_installed_mod,
            launch_minecraft
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}