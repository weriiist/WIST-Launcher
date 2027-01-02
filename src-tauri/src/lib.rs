use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::Sha1;
use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Semaphore;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

const DISCORD_APP_ID: &str = "1586301799336382537";
const CURRENT_CACHE_REV: u8 = 9;
const MAX_DOWNLOADS: usize = 12;
const USER_AGENT: &str = "WIST-Launcher/0.4.1";

static LAUNCH_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
struct DiscordStatus {
    details: String,
    state: String,
    start_ts: i64,
}

static DISCORD_STATE: OnceLock<Mutex<DiscordStatus>> = OnceLock::new();

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let mut log_path = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        log_path.push("WIST-Launcher");
        let _ = fs::create_dir_all(&log_path);
        log_path.push("crash-launcher.log");

        let msg = format!(
            "[{}] PANIC: {}\n",
            current_unix_ts(),
            info
        );
        if let Ok(mut f) = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            let _ = f.write_all(msg.as_bytes());
        }
    }));
}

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
    let _ = DISCORD_STATE.set(Mutex::new(DiscordStatus {
        details: "В меню WIST Launcher v0.4.1".to_string(),
        state: "Выбирает сборку Fabric".to_string(),
        start_ts: current_unix_ts(),
    }));

    std::thread::spawn(|| {
        let _ = std::panic::catch_unwind(|| {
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

#[derive(Serialize, Deserialize, Clone, Debug)]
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

fn safe_version(version: &str) -> bool {
    !version.trim().is_empty()
        && version.len() <= 64
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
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
        if javaw.is_file() {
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
                if javaw.is_file() {
                    return javaw.to_string_lossy().to_string();
                }
            }
        }
    }

    String::new()
}

fn find_javaw_recursive(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;

    for entry in entries.flatten() {
        let path = entry.path();

        if path.is_file()
            && path.file_name().and_then(|n| n.to_str()) == Some("javaw.exe")
        {
            if !path.to_string_lossy().to_lowercase().contains("crac") {
                return Some(path);
            }
        } else if path.is_dir() {
            if let Some(found) = find_javaw_recursive(&path) {
                return Some(found);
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

async fn try_download_zulu_major(
    client: &reqwest::Client,
    major: u8,
    runtime_dir: &Path,
    emit: &impl Fn(&str, u8),
) -> Result<String, String> {
    let api_url = format!(
        "https://api.azul.com/metadata/v1/zulu/packages/?java_version={}&os=windows&arch=x86&hw_bitness=64&ext=zip&bundle_type=jre&javafx_bundled=false&crac_supported=false&release_status=ga&availability_types=CA&page_size=5",
        major
    );

    let pkgs: Value = client
        .get(&api_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка запроса Azul API: {}", e))?
        .error_for_status()
        .map_err(|e| format!("Ошибка ответа Azul API: {}", e))?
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
        .ok_or_else(|| format!("Не найдена стабильная сборка Azul Zulu {}", major))?
        .to_string();

    let response = client
        .get(&download_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка скачивания Azul Zulu: {}", e))?
        .error_for_status()
        .map_err(|e| format!("Ошибка ответа при загрузке Java: {}", e))?;

    let zip_bytes = response.bytes().await.map_err(|e| e.to_string())?;
    emit(&format!("Распаковка Azul Zulu {}...", major), 4);

    let target_dir = runtime_dir.to_path_buf();
    let found = tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        let mut archive =
            zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(|e| e.to_string())?;

        for i in 0..archive.len() {
            let mut file = archive.by_index(i).map_err(|e| e.to_string())?;

            let outpath = match file.enclosed_name() {
                Some(path) => target_dir.join(path),
                None => continue,
            };

            if file.name().ends_with('/') {
                fs::create_dir_all(&outpath).map_err(|e| e.to_string())?;
            } else {
                if let Some(parent) = outpath.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }

                let mut output = fs::File::create(&outpath).map_err(|e| e.to_string())?;
                std::io::copy(&mut file, &mut output).map_err(|e| e.to_string())?;
            }
        }

        find_javaw_recursive(&target_dir)
            .ok_or_else(|| "javaw.exe не найден после распаковки Azul Zulu".to_string())
    })
    .await
    .map_err(|e| format!("Ошибка фоновой распаковки Java: {}", e))??;

    Ok(found.to_string_lossy().to_string())
}

async fn ensure_zulu_java(
    client: &reqwest::Client,
    game_version: &str,
    emit: &impl Fn(&str, u8),
) -> Result<String, String> {
    let preferred_major = required_java_major(game_version);
    let majors_to_try: Vec<u8> = if preferred_major == 25 {
        vec![25, 21]
    } else {
        vec![preferred_major]
    };

    for major in &majors_to_try {
        let runtime_dir = get_base_dir()
            .join("runtime")
            .join(format!("zulu-{}", major));

        let version_marker = runtime_dir.join(".version");
        let path_marker = runtime_dir.join(".java-path");

        let marker_ok = fs::read_to_string(&version_marker)
            .map(|s| s.trim() == major.to_string())
            .unwrap_or(false);

        if marker_ok {
            if let Ok(saved_path) = fs::read_to_string(&path_marker) {
                let saved = PathBuf::from(saved_path.trim());
                if saved.is_file() {
                    return Ok(saved.to_string_lossy().to_string());
                }
            }

            if let Some(found) = find_javaw_recursive(&runtime_dir) {
                let _ = fs::write(&path_marker, found.to_string_lossy().as_bytes());
                return Ok(found.to_string_lossy().to_string());
            }
        }
    }

    let mut last_err = String::new();
    for major in majors_to_try {
        let runtime_dir = get_base_dir()
            .join("runtime")
            .join(format!("zulu-{}", major));

        emit(
            &format!("Автозагрузка быстрой Java Azul Zulu {}...", major),
            3,
        );

        // Очищаем только если внутри нет заблокированного запущенного javaw.exe
        if runtime_dir.exists() {
            if fs::remove_dir_all(&runtime_dir).is_err() {
                if let Some(existing) = find_javaw_recursive(&runtime_dir) {
                    return Ok(existing.to_string_lossy().to_string());
                }
                return Err(format!(
                    "Папка {} занята запущенным процессом Java. Закрой игру и попробуй снова.",
                    runtime_dir.display()
                ));
            }
        }

        fs::create_dir_all(&runtime_dir).map_err(|e| e.to_string())?;

        match try_download_zulu_major(client, major, &runtime_dir, emit).await {
            Ok(java_path) => {
                let version_marker = runtime_dir.join(".version");
                let path_marker = runtime_dir.join(".java-path");
                let _ = fs::write(&version_marker, major.to_string());
                let _ = fs::write(&path_marker, java_path.as_bytes());
                return Ok(java_path);
            }
            Err(err) => {
                last_err = err;
            }
        }
    }

    Err(last_err)
}

fn default_config() -> LauncherConfig {
    let username = "WIST_Player".to_string();

    LauncherConfig {
        accounts: vec![Account {
            username: username.clone(),
            uuid: generate_offline_uuid(&username),
        }],
        active_username: username,
        selected_version: "1.21.4".to_string(),
        ram_mb: 4096,
        java_path: detect_java_internal(),
        auto_java: true,
        high_priority: true,
        close_on_launch: false,
        last_server: String::new(),
    }
}

#[tauri::command]
fn load_config() -> LauncherConfig {
    let cfg_path = get_base_dir().join("config.json");

    let mut cfg = fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|data| serde_json::from_str::<LauncherConfig>(&data).ok())
        .unwrap_or_else(default_config);

    if cfg.accounts.is_empty() {
        cfg.accounts = default_config().accounts;
    }

    if cfg.active_username.trim().is_empty() {
        cfg.active_username = cfg.accounts[0].username.clone();
    }

    cfg.ram_mb = cfg.ram_mb.clamp(1024, 32768);

    let _ = save_config(cfg.clone());
    cfg
}

#[tauri::command]
fn save_config(config: LauncherConfig) -> Result<(), String> {
    let cfg_path = get_base_dir().join("config.json");
    let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;

    let temp_path = cfg_path.with_extension(format!("json.{}.part", std::process::id()));
    fs::write(&temp_path, json).map_err(|e| e.to_string())?;

    if cfg_path.exists() {
        fs::remove_file(&cfg_path).map_err(|e| e.to_string())?;
    }

    fs::rename(&temp_path, &cfg_path).map_err(|e| e.to_string())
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
    if !safe_version(&game_version) {
        return Err("Некорректная версия Minecraft".to_string());
    }

    let dir = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("mods");

    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    #[cfg(target_os = "windows")]
    Command::new("explorer")
        .arg(&dir)
        .spawn()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
fn open_instance_folder(game_version: String) -> Result<(), String> {
    if !safe_version(&game_version) {
        return Err("Некорректная версия Minecraft".to_string());
    }

    let dir = get_base_dir().join("instances").join(&game_version);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    #[cfg(target_os = "windows")]
    Command::new("explorer")
        .arg(&dir)
        .spawn()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
fn get_last_visited_server(game_version: String, fallback: String) -> String {
    if !safe_version(&game_version) {
        return fallback;
    }

    let servers_dat = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("servers.dat");

    if let Ok(bytes) = fs::read(&servers_dat) {
        let needle = b"\x08\x00\x02ip";
        let mut last_found = None;
        let mut idx = 0;

        while idx + needle.len() + 2 <= bytes.len() {
            if &bytes[idx..idx + needle.len()] == needle {
                let len_pos = idx + needle.len();
                let str_len =
                    u16::from_be_bytes([bytes[len_pos], bytes[len_pos + 1]]) as usize;
                let start = len_pos + 2;

                if start + str_len <= bytes.len() {
                    if let Ok(value) = std::str::from_utf8(&bytes[start..start + str_len]) {
                        let clean = value.trim();
                        if !clean.is_empty() {
                            last_found = Some(clean.to_string());
                        }
                    }
                }

                idx = start.saturating_add(str_len);
            } else {
                idx += 1;
            }
        }

        if let Some(server) = last_found {
            return server;
        }
    }

    fallback
}

#[tauri::command]
fn clear_version_cache(game_version: String) -> Result<(), String> {
    if !safe_version(&game_version) {
        return Err("Некорректная версия Minecraft".to_string());
    }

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
async fn search_modrinth_mods(
    query: String,
    game_version: String,
) -> Result<Vec<ModrinthHit>, String> {
    if !safe_version(&game_version) {
        return Err("Некорректная версия Minecraft".to_string());
    }

    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())?;

    let facets = format!(
        "[[\"categories:fabric\"],[\"versions:{}\"],[\"project_type:mod\"]]",
        game_version
    );

    let url = "https://api.modrinth.com/v2/search";

    let response: Value = client
        .get(url)
        .query(&[
            ("query", query.trim()),
            ("facets", facets.as_str()),
            ("limit", "20"),
            ("index", "downloads"),
        ])
        .send()
        .await
        .map_err(|e| format!("Ошибка поиска Modrinth: {}", e))?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let mut results = Vec::new();

    if let Some(hits) = response["hits"].as_array() {
        for hit in hits {
            results.push(ModrinthHit {
                project_id: hit["project_id"].as_str().unwrap_or("").to_string(),
                slug: hit["slug"].as_str().unwrap_or("").to_string(),
                title: hit["title"].as_str().unwrap_or("Unknown").to_string(),
                description: hit["description"].as_str().unwrap_or("").to_string(),
                icon_url: hit["icon_url"].as_str().map(str::to_string),
                downloads: hit["downloads"].as_u64().unwrap_or(0),
            });
        }
    }

    Ok(results)
}

#[tauri::command]
async fn install_modrinth_mod(
    project_id: String,
    game_version: String,
) -> Result<String, String> {
    if !safe_version(&game_version)
        || project_id.is_empty()
        || !project_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Некорректный ID мода или версия игры".to_string());
    }

    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())?;

    let url = format!(
        "https://api.modrinth.com/v2/project/{}/version",
        project_id
    );

    let versions: Value = client
        .get(&url)
        .query(&[
            ("loaders", "[\"fabric\"]"),
            ("game_versions", &format!("[\"{}\"]", game_version)),
        ])
        .send()
        .await
        .map_err(|e| format!("Ошибка получения версий мода: {}", e))?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let first = versions
        .as_array()
        .and_then(|arr| arr.first())
        .ok_or_else(|| format!("Нет совместимой версии мода под Fabric {}", game_version))?;

    let files = first["files"]
        .as_array()
        .ok_or("У мода не найдены файлы для скачивания")?;

    let primary = files
        .iter()
        .find(|f| f["primary"].as_bool() == Some(true))
        .or_else(|| files.first())
        .ok_or("Файл .jar не найден")?;

    let file_url = primary["url"]
        .as_str()
        .ok_or("Пустая ссылка на скачивание")?;

    let filename = primary["filename"]
        .as_str()
        .unwrap_or("mod.jar")
        .to_string();

    if filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || !filename.ends_with(".jar")
    {
        return Err("Modrinth вернул некорректное имя файла".to_string());
    }

    let mods_dir = get_base_dir()
        .join("instances")
        .join(&game_version)
        .join("mods");

    fs::create_dir_all(&mods_dir).map_err(|e| e.to_string())?;

    // Удаляем старую версию того же мода, если она уже лежит в папке mods (защита от Duplicate mods found)
    let prefix_key = filename
        .split(|c: char| c == '-' || c == '_' || c == '+')
        .next()
        .unwrap_or("")
        .to_lowercase();

    if prefix_key.len() >= 4 {
        if let Ok(entries) = fs::read_dir(&mods_dir) {
            for entry in entries.flatten() {
                if let Some(existing_name) = entry.file_name().to_str() {
                    if existing_name.ends_with(".jar")
                        && existing_name != filename
                        && existing_name.to_lowercase().starts_with(&prefix_key)
                    {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
        }
    }

    let target = mods_dir.join(&filename);
    let response = client
        .get(file_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка скачивания {}: {}", filename, e))?
        .error_for_status()
        .map_err(|e| e.to_string())?;

    let bytes = response.bytes().await.map_err(|e| e.to_string())?;

    if bytes.len() < 64 {
        return Err(format!("Файл {} слишком мал, вероятно ошибка", filename));
    }

    let temp = target.with_extension("jar.part");
    fs::write(&temp, &bytes).map_err(|e| e.to_string())?;

    if target.exists() {
        fs::remove_file(&target).map_err(|e| e.to_string())?;
    }

    fs::rename(&temp, &target).map_err(|e| e.to_string())?;

    Ok(filename)
}
#[tauri::command]
fn list_installed_mods(game_version: String) -> Vec<String> {
    if !safe_version(&game_version) {
        return Vec::new();
    }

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
    if !safe_version(&game_version)
        || filename.contains('/')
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

fn sha1_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path)
        .map_err(|e| format!("Не удалось открыть {}: {}", path.display(), e))?;

    let mut hasher = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];

    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|e| format!("Ошибка чтения {}: {}", path.display(), e))?;

        if count == 0 {
            break;
        }

        hasher.update(&buffer[..count]);
    }

    Ok(format!("{:x}", hasher.finalize()))
}

async fn download_if_missing_sha1(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    expected_sha1: Option<&str>,
) -> Result<(), String> {
    if path.is_file() {
        let valid_size = fs::metadata(path)
            .map(|m| m.len() > 0)
            .unwrap_or(false);

        if valid_size {
            if let Some(expected) = expected_sha1 {
                let path_clone = path.to_path_buf();
                let sha_ok = tokio::task::spawn_blocking(move || sha1_file(&path_clone))
                    .await
                    .ok()
                    .and_then(|res| res.ok())
                    .map(|actual| actual.eq_ignore_ascii_case(expected))
                    .unwrap_or(false);

                if sha_ok {
                    return Ok(());
                }
            } else {
                return Ok(());
            }
        }

        let _ = fs::remove_file(path);
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Не удалось создать папку {}: {}", parent.display(), e))?;
    }

    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Ошибка сети {}: {}", url, e))?
        .error_for_status()
        .map_err(|e| format!("Ошибка HTTP при загрузке {}: {}", url, e))?;

    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("Ошибка чтения загрузки {}: {}", url, e))?;

    if bytes.is_empty() {
        return Err(format!("Сервер вернул пустой файл: {}", url));
    }

    if let Some(expected) = expected_sha1 {
        let mut hasher = Sha1::new();
        hasher.update(&bytes);
        let actual = format!("{:x}", hasher.finalize());

        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "SHA-1 не совпадает для {}: ожидался {}, получен {}",
                path.display(),
                expected,
                actual
            ));
        }
    }

    let mut temp_name = path
        .file_name()
        .ok_or_else(|| format!("Некорректный путь: {}", path.display()))?
        .to_os_string();

    temp_name.push(format!(".{}.part", std::process::id()));

    let temp_path = path.with_file_name(temp_name);

    fs::write(&temp_path, &bytes)
        .map_err(|e| format!("Не удалось записать {}: {}", temp_path.display(), e))?;

    if path.exists() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }

    fs::rename(&temp_path, path).map_err(|e| {
        let _ = fs::remove_file(&temp_path);
        format!("Не удалось завершить загрузку {}: {}", path.display(), e)
    })?;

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

    let (classifier, extension) = if let Some(value) = parts.get(3) {
        if let Some((classifier, ext)) = value.split_once('@') {
            (format!("-{}", classifier), ext.to_string())
        } else {
            (format!("-{}", value), "jar".to_string())
        }
    } else {
        (String::new(), "jar".to_string())
    };

    Some(format!(
        "{}/{}/{}/{}-{}{}.{}",
        group, artifact, version, artifact, version, classifier, extension
    ))
}

fn is_windows_x64_artifact(path: &str) -> bool {
    let lower = path.to_lowercase();

    if lower.contains("arm64") || lower.contains("aarch64") {
        return false;
    }

    if lower.contains("natives-linux")
        || lower.contains("natives-macos")
        || lower.contains("natives-osx")
    {
        return false;
    }

    if lower.contains("natives-windows-x86") && !lower.contains("x86_64") {
        return false;
    }

    true
}

fn java_argfile_quote(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", escaped)
}

fn cleanup_old_argfiles(instance_dir: &Path) {
    if let Ok(entries) = fs::read_dir(instance_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.starts_with("wist-classpath-") && name.ends_with(".args") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }
}

fn write_classpath_argfile(instance_dir: &Path, classpath: &str) -> Result<PathBuf, String> {
    cleanup_old_argfiles(instance_dir);

    let unique = format!(
        "wist-classpath-{}-{}.args",
        std::process::id(),
        current_unix_ts()
    );
    let path = instance_dir.join(unique);
    let content = format!("-cp\n{}\n", java_argfile_quote(classpath));

    fs::write(&path, content.as_bytes()).map_err(|e| {
        format!("Не удалось создать Java argument file {}: {}", path.display(), e)
    })?;

    Ok(path)
}

fn classpath_signature(paths: &[String]) -> String {
    let mut hasher = Md5::new();

    for value in paths {
        hasher.update(value.as_bytes());

        if let Ok(metadata) = fs::metadata(value) {
            hasher.update(metadata.len().to_le_bytes());

            if let Ok(modified) = metadata.modified() {
                if let Ok(duration) = modified.duration_since(UNIX_EPOCH) {
                    hasher.update(duration.as_secs().to_le_bytes());
                    hasher.update(duration.subsec_nanos().to_le_bytes());
                }
            }
        } else {
            hasher.update(b"MISSING");
        }
    }

    format!("{:x}", hasher.finalize())
}

fn is_valid_server(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == ':' || c == '-' || c == '_')
}

async fn fetch_json_cached(
    client: &reqwest::Client,
    url: &str,
    cache_path: &Path,
    ttl_secs: u64,
) -> Result<Value, String> {
    let cached = fs::read_to_string(cache_path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());

    let fresh = fs::metadata(cache_path)
        .and_then(|m| m.modified())
        .map(|modified| modified.elapsed().unwrap_or_default().as_secs() < ttl_secs)
        .unwrap_or(false);

    if fresh {
        if let Some(value) = cached.clone() {
            return Ok(value);
        }
    }

    let response = client.get(url).send().await;

    let result = match response {
        Ok(response) if response.status().is_success() => {
            response.json::<Value>().await.map_err(|e| e.to_string())
        }
        Ok(response) => Err(format!("HTTP {} при загрузке {}", response.status(), url)),
        Err(error) => Err(format!("Ошибка сети {}: {}", url, error)),
    };

    match result {
        Ok(value) => {
            if let Some(parent) = cache_path.parent() {
                let _ = fs::create_dir_all(parent);
            }

            if let Ok(serialized) = serde_json::to_vec(&value) {
                let temp = cache_path.with_extension(format!("json.{}.part", std::process::id()));
                if fs::write(&temp, serialized).is_ok() {
                    let _ = fs::rename(&temp, cache_path);
                }
            }

            Ok(value)
        }
        Err(error) => {
            if let Some(value) = cached {
                Ok(value)
            } else {
                Err(error)
            }
        }
    }
}

struct LaunchGuard;

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        LAUNCH_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
async fn launch_minecraft(
    app: AppHandle,
    mut config: LauncherConfig,
    server_address: Option<String>,
) -> Result<String, String> {
    if LAUNCH_IN_PROGRESS
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("Запуск уже выполняется, подожди пару секунд...".to_string());
    }
    let _guard = LaunchGuard;

    let game_version = config.selected_version.trim().to_string();

    if !safe_version(&game_version) {
        return Err("Некорректная версия Minecraft".to_string());
    }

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

    for dir in [
        libs_dir.as_path(),
        assets_dir.join("indexes").as_path(),
        assets_dir.join("objects").as_path(),
        versions_dir.as_path(),
        instance_dir.join("mods").as_path(),
        instance_dir.join("resourcepacks").as_path(),
        natives_dir.as_path(),
        core_dir.as_path(),
        logs_dir.as_path(),
        meta_cache_dir.as_path(),
    ] {
        fs::create_dir_all(dir)
            .map_err(|e| format!("Не удалось создать {}: {}", dir.display(), e))?;
    }

    config.ram_mb = config.ram_mb.clamp(1024, 32768);

    let emit_lock = Arc::new(Mutex::new(std::time::Instant::now()));
    let emit = |stage: &str, percent: u8| {
        if let Ok(mut last) = emit_lock.lock() {
            if percent < 100 && last.elapsed() < Duration::from_millis(120) {
                return;
            }

            *last = std::time::Instant::now();
        }

        let _ = app.emit(
            "launch-progress",
            ProgressPayload {
                stage: stage.to_string(),
                percent,
            },
        );
    };

    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .pool_idle_timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| e.to_string())?;

    let java_bin = if config.auto_java || config.java_path.trim().is_empty() {
        ensure_zulu_java(&client, &game_version, &emit).await?
    } else {
        let custom_java = PathBuf::from(config.java_path.trim());

        if !custom_java.is_file() {
            return Err(format!(
                "Указанный Java-файл не найден: {}",
                custom_java.display()
            ));
        }

        custom_java.to_string_lossy().to_string()
    };

    emit("Проверка кэша WIST...", 8);

    let mut cached_profile: Option<LaunchProfileCache> = None;

    if let Ok(text) = fs::read_to_string(&cache_file) {
        if let Ok(profile) = serde_json::from_str::<LaunchProfileCache>(&text) {
            let classpath_ok = !profile.classpath.is_empty()
                && profile.classpath.iter().all(|p| Path::new(p).is_file());

            let signature_ok = profile.classpath_sig == classpath_signature(&profile.classpath);

            let index_path = assets_dir
                .join("indexes")
                .join(format!("{}.json", profile.asset_index_id));

            let natives_ok = natives_dir.join(".extracted").is_file()
                && fs::read_dir(&natives_dir)
                    .map(|entries| {
                        entries.flatten().any(|entry| {
                            entry
                                .path()
                                .extension()
                                .and_then(|ext| ext.to_str())
                                .map(|ext| ext.eq_ignore_ascii_case("dll"))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);

            if profile.cache_rev == CURRENT_CACHE_REV
                && profile.game_version == game_version
                && classpath_ok
                && signature_ok
                && index_path.is_file()
                && natives_ok
            {
                cached_profile = Some(profile);
            }
        }
    }

    let profile = match cached_profile {
        Some(profile) => {
            emit("Кэш WIST проверен — быстрый запуск...", 94);
            profile
        }
        None => {
            emit("Подготовка Minecraft и Fabric...", 10);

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

    let index_path = assets_dir
        .join("indexes")
        .join(format!("{}.json", profile.asset_index_id));

    if !index_path.is_file() {
        return Err("Индекс ресурсов Minecraft отсутствует. Очисти кэш версии и запусти снова.".to_string());
    }

    let index: Value = serde_json::from_slice(
        &fs::read(&index_path).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("Повреждён индекс ресурсов: {}", e))?;

    let mut missing_assets = Vec::new();

    if let Some(objects) = index["objects"].as_object() {
        for object in objects.values() {
            let hash = match object["hash"].as_str() {
                Some(hash) if hash.len() == 40 && hash.is_ascii() => hash,
                _ => continue,
            };

            let prefix = &hash[..2];
            let path = assets_dir.join("objects").join(prefix).join(hash);

            if !path.is_file() {
                missing_assets.push(hash.to_string());
            }
        }
    }

    if !missing_assets.is_empty() {
        emit(
            &format!("Восстановление отсутствующих ресурсов: {}...", missing_assets.len()),
            96,
        );

        let resource_base = "https://resources.download.minecraft.net/";
        let sem = Arc::new(Semaphore::new(MAX_DOWNLOADS));
        let mut tasks = Vec::new();

        for hash in missing_assets {
            let prefix = hash[..2].to_string();
            let target = assets_dir
                .join("objects")
                .join(&prefix)
                .join(&hash);

            let url = format!("{}{}/{}", resource_base, prefix, hash);
            let cli = client.clone();
            let semaphore = sem.clone();
            let expected = hash.clone();

            let permit = semaphore
                .acquire_owned()
                .await
                .map_err(|e| e.to_string())?;

            tasks.push(tokio::spawn(async move {
                let result = download_if_missing_sha1(
                    &cli,
                    &url,
                    &target,
                    Some(&expected),
                )
                .await;

                drop(permit);
                result
            }));
        }

        for task in tasks {
            task.await
                .map_err(|e| format!("Ошибка задачи восстановления ресурсов: {}", e))??;
        }
    }

    emit("Подготовка параметров Java...", 97);

    let active_account = config
        .accounts
        .iter()
        .find(|account| account.username == config.active_username)
        .cloned()
        .unwrap_or_else(|| Account {
            username: config.active_username.clone(),
            uuid: generate_offline_uuid(&config.active_username),
        });

    if active_account.username.trim().is_empty() {
        return Err("Имя игрока не может быть пустым".to_string());
    }

    let classpath = profile.classpath.join(";");
    let classpath_argfile = write_classpath_argfile(&instance_dir, &classpath)?;

    let max_ram = config.ram_mb.clamp(1024, 32768);
    let min_ram = (max_ram / 4).clamp(512, 2048).min(max_ram);

    let mut command = Command::new(&java_bin);

    command
        .current_dir(&instance_dir)
        .arg(format!("@{}", classpath_argfile.to_string_lossy()))
        .arg(format!("-Xmx{}M", max_ram))
        .arg(format!("-Xms{}M", min_ram))
        .arg("-XX:+UseG1GC")
        .arg("-XX:+ParallelRefProcEnabled")
        .arg("-XX:+UseStringDeduplication")
        .arg("-Djava.net.preferIPv4Stack=true")
        .arg("-Djava.net.preferIPv4Addresses=true")
        .arg("-Dnetworkaddress.cache.ttl=30")
        .arg(format!(
            "-Djava.library.path={}",
            natives_dir.to_string_lossy()
        ))
        .arg("-Dminecraft.launcher.brand=WIST-Launcher")
        .arg("-Dminecraft.launcher.version=0.4.1");

    if required_java_major(&game_version) >= 25 {
        command.arg("--enable-native-access=ALL-UNNAMED");
    }

    let wist_core_versioned = core_dir.join(format!("wist-core-{}.jar", game_version));
    let wist_core_universal = core_dir.join("wist-core.jar");

    if wist_core_versioned.is_file() {
        command.arg(format!(
            "-Dfabric.addMods={}",
            wist_core_versioned.to_string_lossy()
        ));
    } else if wist_core_universal.is_file() {
        command.arg(format!(
            "-Dfabric.addMods={}",
            wist_core_universal.to_string_lossy()
        ));
    }

    // Передаём безопасные JVM-аргументы Fabric (включая --add-opens / --add-exports для новых версий)
    for extra in &profile.extra_jvm_args {
        let value = extra.trim();
        if value.is_empty() || value.starts_with("-Xmx") || value.starts_with("-Xms") || value == "-cp" {
            continue;
        }
        if value.starts_with("-DFabricMcEmu=") {
            command.arg("-DFabricMcEmu=net.minecraft.client.main.Main");
        } else if value.starts_with("-D")
            || value.starts_with("--add-opens=")
            || value.starts_with("--add-exports=")
        {
            command.arg(value);
        }
    }

    command
        .arg(&profile.main_class)
        .arg("--username")
        .arg(&active_account.username)
        .arg("--version")
        .arg(format!("WIST-Fabric-{}", game_version))
        .arg("--gameDir")
        .arg(instance_dir.to_string_lossy().to_string())
        .arg("--assetsDir")
        .arg(assets_dir.to_string_lossy().to_string())
        .arg("--assetIndex")
        .arg(&profile.asset_index_id)
        .arg("--uuid")
        .arg(&active_account.uuid)
        .arg("--accessToken")
        .arg("0")
        .arg("--userType")
        .arg("legacy");

    let mut discord_detail = format!("Играет в Minecraft {} (Fabric)", game_version);

    if let Some(server) = server_address {
        let server = server.trim();

        if !server.is_empty() {
            if !is_valid_server(server) {
                return Err("Некорректный адрес сервера".to_string());
            }

            config.last_server = server.to_string();
            let _ = save_config(config.clone());

            discord_detail = format!("На сервере {} ({})", server, game_version);

            if game_version == "1.16.5" {
                let (host, port) = match server.rsplit_once(':') {
                    Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {
                        (host, Some(port))
                    }
                    _ => (server, None),
                };

                command.arg("--server").arg(host);

                if let Some(port) = port {
                    command.arg("--port").arg(port);
                }
            } else {
                command
                    .arg("--quickPlayMultiplayer")
                    .arg(server);
            }
        }
    }

    let stderr_path = logs_dir.join("jvm-stderr.log");
    let stdout_path = logs_dir.join("jvm-stdout.log");

    let stderr_file = fs::File::create(&stderr_path).ok();
    let stdout_file = fs::File::create(&stdout_path).ok();

    command.stderr(
        stderr_file
            .map(Stdio::from)
            .unwrap_or(Stdio::null()),
    );

    command.stdout(
        stdout_file
            .map(Stdio::from)
            .unwrap_or(Stdio::null()),
    );

    #[cfg(target_os = "windows")]
    {
        // CREATE_NEW_PROCESS_GROUP (0x00000200) отвязывает javaw.exe от закрытия окна лаунчера.
        let mut flags: u32 = 0x00000200;
        if config.high_priority {
            flags |= 0x00008000; // ABOVE_NORMAL_PRIORITY_CLASS
        }
        command.creation_flags(flags);
    }

    emit("Запуск игрового процесса...", 98);

    let mut child = command.spawn().map_err(|e| {
        format!(
            "Не удалось запустить Java по пути {}: {}",
            java_bin, e
        )
    })?;

    // Короткая проверка раннего падения JVM без удаления @argfile (HDD может читать файл дольше 900мс)
    tokio::time::sleep(Duration::from_millis(900)).await;

    if let Ok(Some(status)) = child.try_wait() {
        let _ = fs::remove_file(&classpath_argfile);
        let stderr = fs::read_to_string(&stderr_path).unwrap_or_default();
        let details = if stderr.trim().is_empty() {
            "JVM завершилась сразу после запуска. Подробности отсутствуют.".to_string()
        } else {
            stderr
                .lines()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n")
        };

        return Err(format!(
            "Minecraft завершился при запуске. Код: {}\n{}",
            status,
            details
        ));
    }

    emit("Игра запущена!", 100);
    let _ = app.emit("game-state", true);

    update_discord_presence(
        &discord_detail,
        &format!("Ник: {} • WIST Engine", active_account.username),
    );

    if config.close_on_launch {
        let app_exit = app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(350)).await;
            app_exit.exit(0);
        });
        return Ok("Minecraft запущен!".to_string());
    }

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.minimize();
    }

    let app_clone = app.clone();

    std::thread::spawn(move || {
        let exit_status = child.wait();
        let _ = fs::remove_file(&classpath_argfile);

        let _ = app_clone.emit("game-state", false);

        if let Ok(status) = exit_status {
            let _ = app_clone.emit(
                "minecraft-exit",
                serde_json::json!({
                    "success": status.success(),
                    "code": status.code()
                }),
            );
        }

        update_discord_presence(
            "В меню WIST Launcher v0.4.1",
            "Выбирает сборку Fabric",
        );

        if let Some(window) = app_clone.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.set_focus();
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
    emit(
        &format!("Поиск манифеста Minecraft {}...", game_version),
        8,
    );

    let manifest_url =
        "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";

    let manifest = fetch_json_cached(
        client,
        manifest_url,
        &meta_cache_dir.join("manifest.json"),
        3600,
    )
    .await?;

    let version_url = manifest["versions"]
        .as_array()
        .and_then(|versions| {
            versions.iter().find(|version| {
                version["id"].as_str() == Some(game_version)
            })
        })
        .and_then(|version| version["url"].as_str())
        .ok_or_else(|| {
            format!(
                "Версия {} не найдена в манифесте Mojang",
                game_version
            )
        })?
        .to_string();

    let version_json = fetch_json_cached(
        client,
        &version_url,
        &meta_cache_dir.join(format!("version-{}.json", game_version)),
        3600,
    )
    .await?;

    emit(
        &format!("Получение профиля Fabric {}...", game_version),
        14,
    );

    let fabric_api = format!(
        "https://meta.fabricmc.net/v2/versions/loader/{}",
        game_version
    );

    let loaders = fetch_json_cached(
        client,
        &fabric_api,
        &meta_cache_dir.join(format!("fabric-loaders-{}.json", game_version)),
        3600,
    )
    .await?;

    let loader_version = loaders
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|item| item["loader"]["version"].as_str())
        .ok_or_else(|| {
            format!(
                "Загрузчик Fabric пока недоступен для {}",
                game_version
            )
        })?
        .to_string();

    let fabric_profile_url = format!(
        "https://meta.fabricmc.net/v2/versions/loader/{}/{}/profile/json",
        game_version,
        loader_version
    );

    let fabric_profile = fetch_json_cached(
        client,
        &fabric_profile_url,
        &meta_cache_dir.join(format!(
            "fabric-profile-{}-{}.json",
            game_version,
            loader_version
        )),
        86400,
    )
    .await?;

    emit("Загрузка ядра client.jar...", 22);

    let client_download = &version_json["downloads"]["client"];

    let client_url = client_download["url"]
        .as_str()
        .ok_or("Не найдена ссылка на client.jar")?;

    let client_sha1 = client_download["sha1"].as_str();

    let client_jar = versions_dir.join(format!("{}.jar", game_version));

    download_if_missing_sha1(
        client,
        client_url,
        &client_jar,
        client_sha1,
    )
    .await?;

    let mut classpath = Vec::new();
    let mut seen_libraries = HashSet::new();

    let default_maven = "https://maven.fabricmc.net/";

    emit("Загрузка библиотек Fabric...", 32);

    let semaphore = Arc::new(Semaphore::new(MAX_DOWNLOADS));
    let mut library_tasks = Vec::new();

    if let Some(fabric_libraries) = fabric_profile["libraries"].as_array() {
        for library in fabric_libraries {
            let name = match library["name"].as_str() {
                Some(name) => name,
                None => continue,
            };

            let relative = match maven_to_path(name) {
                Some(path) => path,
                None => continue,
            };

            if !seen_libraries.insert(relative.clone()) {
                continue;
            }

            let base_url = library["url"]
                .as_str()
                .unwrap_or(default_maven);

            let url = format!(
                "{}{}",
                base_url.trim_end_matches('/').to_string() + "/",
                relative
            );

            let target = libs_dir.join(&relative);

            classpath.push(target.to_string_lossy().to_string());

            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| e.to_string())?;

            let cli = client.clone();

            library_tasks.push(tokio::spawn(async move {
                let result = download_if_missing_sha1(
                    &cli,
                    &url,
                    &target,
                    None,
                )
                .await;

                drop(permit);
                result
            }));
        }
    }

    emit("Загрузка библиотек Mojang и natives...", 44);

    let mut native_archives = Vec::<PathBuf>::new();

    if let Some(mojang_libraries) = version_json["libraries"].as_array() {
        for library in mojang_libraries {
            let mut allowed = true;

            if let Some(rules) = library["rules"].as_array() {
                if !rules.is_empty() {
                    allowed = false;

                    for rule in rules {
                        let os_name = rule["os"]["name"].as_str();

                        let os_matches = os_name
                            .map(|name| name == "windows")
                            .unwrap_or(true);

                        let arch_matches = rule["os"]["arch"]
                            .as_str()
                            .map(|arch| {
                                arch == "x86_64"
                                    || arch == "amd64"
                                    || arch == "x86"
                            })
                            .unwrap_or(true);

                        if os_matches && arch_matches {
                            allowed = rule["action"].as_str() == Some("allow");
                        }
                    }
                }
            }

            if !allowed {
                continue;
            }

            if let Some(artifact) = library["downloads"]["artifact"].as_object() {
                let path_str = match artifact.get("path").and_then(|v| v.as_str()) {
                    Some(path) => path,
                    None => continue,
                };

                let url = match artifact.get("url").and_then(|v| v.as_str()) {
                    Some(url) => url,
                    None => continue,
                };

                if !is_windows_x64_artifact(path_str) {
                    continue;
                }

                let target = libs_dir.join(path_str);

                if seen_libraries.insert(path_str.to_string()) {
                    classpath.push(target.to_string_lossy().to_string());

                    let sha1 = artifact
                        .get("sha1")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);

                    let cli = client.clone();
                    let url = url.to_string();
                    let target_clone = target.clone();

                    let permit = semaphore
                        .clone()
                        .acquire_owned()
                        .await
                        .map_err(|e| e.to_string())?;

                    library_tasks.push(tokio::spawn(async move {
                        let result = download_if_missing_sha1(
                            &cli,
                            &url,
                            &target_clone,
                            sha1.as_deref(),
                        )
                        .await;

                        drop(permit);
                        result
                    }));
                }

                if path_str.contains("natives-windows") {
                    native_archives.push(target);
                }
            }

            if let Some(classifiers) = library["downloads"]["classifiers"].as_object() {
                let native_key = library["natives"]["windows"]
                    .as_str()
                    .map(|value| value.replace("${arch}", "64"))
                    .unwrap_or_else(|| "natives-windows".to_string());

                if let Some(native) = classifiers.get(&native_key).and_then(|v| v.as_object()) {
                    let path_str = match native.get("path").and_then(|v| v.as_str()) {
                        Some(path) => path,
                        None => continue,
                    };

                    let url = match native.get("url").and_then(|v| v.as_str()) {
                        Some(url) => url,
                        None => continue,
                    };

                    let target = libs_dir.join(path_str);

                    let sha1 = native
                        .get("sha1")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);

                    let cli = client.clone();
                    let url = url.to_string();
                    let target_clone = target.clone();

                    let permit = semaphore
                        .clone()
                        .acquire_owned()
                        .await
                        .map_err(|e| e.to_string())?;

                    library_tasks.push(tokio::spawn(async move {
                        let result = download_if_missing_sha1(
                            &cli,
                            &url,
                            &target_clone,
                            sha1.as_deref(),
                        )
                        .await;

                        drop(permit);
                        result
                    }));

                    native_archives.push(target);
                }
            }
        }
    }

    for task in library_tasks {
        task.await
            .map_err(|e| format!("Задача загрузки библиотеки завершилась с ошибкой: {}", e))??;
    }

    let natives_marker = natives_dir.join(".extracted");

    let natives_valid = natives_marker.is_file()
        && fs::read_dir(natives_dir)
            .map(|entries| {
                entries.flatten().any(|entry| {
                    entry
                        .path()
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .map(|ext| ext.eq_ignore_ascii_case("dll"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);

    if !natives_valid {
        let natives_dir_owned = natives_dir.to_path_buf();
        let natives_marker_owned = natives_marker.clone();
        let archives_owned = native_archives.clone();

        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let _ = fs::remove_file(&natives_marker_owned);

            if let Ok(entries) = fs::read_dir(&natives_dir_owned) {
                for entry in entries.flatten() {
                    if entry
                        .path()
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .map(|ext| ext.eq_ignore_ascii_case("dll"))
                        .unwrap_or(false)
                    {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }

            let mut extracted_any = false;

            for archive_path in &archives_owned {
                if !archive_path.is_file() {
                    continue;
                }

                let bytes = fs::read(archive_path).map_err(|e| {
                    format!(
                        "Не удалось прочитать natives-архив {}: {}",
                        archive_path.display(),
                        e
                    )
                })?;

                let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| {
                    format!(
                        "Повреждён natives-архив {}: {}",
                        archive_path.display(),
                        e
                    )
                })?;

                for index in 0..archive.len() {
                    let mut file = archive.by_index(index).map_err(|e| e.to_string())?;
                    let entry_name = file.name().to_string();

                    if !entry_name.to_lowercase().ends_with(".dll") {
                        continue;
                    }

                    let filename = Path::new(&entry_name)
                        .file_name()
                        .ok_or("Некорректное имя DLL в natives-архиве")?;

                    let output_path = natives_dir_owned.join(filename);

                    let mut output =
                        fs::File::create(&output_path).map_err(|e| e.to_string())?;

                    std::io::copy(&mut file, &mut output).map_err(|e| e.to_string())?;

                    extracted_any = true;
                }
            }

            if !extracted_any && !archives_owned.is_empty() {
                return Err(
                    "Архивы natives загружены, но DLL не удалось извлечь".to_string()
                );
            }

            if extracted_any {
                fs::write(&natives_marker_owned, "ok").map_err(|e| e.to_string())?;
            }

            Ok(())
        })
        .await
        .map_err(|e| format!("Ошибка распаковки natives: {}", e))??;
    }

    classpath.push(client_jar.to_string_lossy().to_string());

    emit("Подготовка индекса ресурсов...", 62);

    let asset_index_id = version_json["assetIndex"]["id"]
        .as_str()
        .ok_or("Не найден ID assetIndex")?
        .to_string();

    let asset_index_url = version_json["assetIndex"]["url"]
        .as_str()
        .ok_or("Не найдена ссылка assetIndex")?;

    let asset_index_sha1 = version_json["assetIndex"]["sha1"].as_str();

    let index_file = assets_dir
        .join("indexes")
        .join(format!("{}.json", asset_index_id));

    download_if_missing_sha1(
        client,
        asset_index_url,
        &index_file,
        asset_index_sha1,
    )
    .await?;

    let index_content: Value = serde_json::from_slice(
        &fs::read(&index_file).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("Некорректный индекс ресурсов: {}", e))?;

    emit("Загрузка ресурсов Minecraft...", 66);

    let resource_base = "https://resources.download.minecraft.net/";

    if let Some(objects) = index_content["objects"].as_object() {
        let semaphore = Arc::new(Semaphore::new(MAX_DOWNLOADS));
        let mut tasks = Vec::new();

        for object in objects.values() {
            let hash = match object["hash"].as_str() {
                Some(hash) if hash.len() == 40 && hash.is_ascii() => hash.to_string(),
                _ => continue,
            };

            let prefix = hash[..2].to_string();

            let target = assets_dir
                .join("objects")
                .join(&prefix)
                .join(&hash);

            if target.is_file()
                && fs::metadata(&target)
                    .map(|m| m.len() > 0)
                    .unwrap_or(false)
            {
                continue;
            }

            let url = format!("{}{}/{}", resource_base, prefix, hash);
            let expected = hash.clone();
            let cli = client.clone();

            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| e.to_string())?;

            tasks.push(tokio::spawn(async move {
                let result = download_if_missing_sha1(
                    &cli,
                    &url,
                    &target,
                    Some(&expected),
                )
                .await;

                drop(permit);
                result
            }));
        }

        let total = tasks.len();

        for (index, task) in tasks.into_iter().enumerate() {
            task.await
                .map_err(|e| format!("Ошибка загрузки ассета: {}", e))??;

            if index % 100 == 0 || index + 1 == total {
                let percent = if total == 0 {
                    94
                } else {
                    66 + (((index + 1) * 27) / total) as u8
                };

                emit(
                    &format!("Загрузка ресурсов ({}/{})...", index + 1, total),
                    percent.min(93),
                );
            }
        }
    }

    let mut extra_jvm_args = Vec::new();

    if let Some(arguments) = fabric_profile["arguments"]["jvm"].as_array() {
        for item in arguments {
            if let Some(value) = item.as_str() {
                extra_jvm_args.push(value.to_string());
            } else if let Some(value) = item["value"].as_str() {
                extra_jvm_args.push(value.to_string());
            }
        }
    }

    let main_class = fabric_profile["mainClass"]
        .as_str()
        .unwrap_or("net.fabricmc.loader.impl.launch.knot.KnotClient")
        .to_string();

    if main_class.trim().is_empty() {
        return Err("Fabric вернул пустой mainClass".to_string());
    }

    let cache = LaunchProfileCache {
        cache_rev: CURRENT_CACHE_REV,
        game_version: game_version.to_string(),
        main_class,
        asset_index_id,
        classpath_sig: classpath_signature(&classpath),
        classpath,
        extra_jvm_args,
    };

    let serialized = serde_json::to_vec_pretty(&cache)
        .map_err(|e| e.to_string())?;

    let temp_cache = cache_file.with_extension(format!("json.{}.part", std::process::id()));

    fs::write(&temp_cache, serialized)
        .map_err(|e| format!("Не удалось записать кэш запуска: {}", e))?;

    if cache_file.exists() {
        fs::remove_file(cache_file)
            .map_err(|e| format!("Не удалось заменить кэш запуска: {}", e))?;
    }

    fs::rename(&temp_cache, cache_file)
        .map_err(|e| format!("Не удалось сохранить кэш запуска: {}", e))?;

    emit("Профиль Minecraft готов!", 95);

    Ok(cache)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    install_panic_hook();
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






