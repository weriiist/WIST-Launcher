use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
                    let sig = format!("{}|{}|{}", st.details, st.state, st.start_ts);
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
    main_class: String,
    asset_index_id: String,
    classpath: Vec<String>,
    #[serde(default)]
    extra_jvm_args: Vec<String>,
}

const CURRENT_CACHE_REV: u8 = 5;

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

    if let Ok(entries) = fs::read_dir(&runtime_dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().to_lowercase().contains("crac") {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    if let Some(existing) = find_javaw_recursive(&runtime_dir) {
        return Ok(existing.to_string_lossy().to_string());
    }

    emit(
        &format!("Автозагрузка быстрой Java Azul Zulu {}...", major),
        3,
    );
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
            let _ = fs::create_dir_all(&outpath);
        } else {
            if let Some(p) = outpath.parent() {
                let _ = fs::create_dir_all(p);
            }
            if let Ok(mut outfile) = fs::File::create(&outpath) {
                let _ = std::io::copy(&mut file, &mut outfile);
            }
        }
    }

    find_javaw_recursive(&runtime_dir)
        .map(|p| p.to_string_lossy().to_string())
        .ok_or_else(|| "javaw.exe не найден после распаковки Azul Zulu".to_string())
}

#[tauri::command]
fn load_config() -> LauncherConfig {
    let cfg_path = get_base_dir().join("config.json");
    if let Ok(data) = fs::read_to_string(&cfg_path) {
        if let Ok(mut cfg) = serde_json::from_str::<LauncherConfig>(&data) {
            cfg.auto_java = true;
            cfg.high_priority = true;
            return cfg;
        }
    }
    let default_user = "WIST_Player".to_string();
    let cfg = LauncherConfig {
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
    };
    let _ = save_config(cfg.clone());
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

    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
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

async fn download_if_missing(client: &reqwest::Client, url: &str, path: &Path) -> Result<(), String> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Ошибка сети {}: {}", url, e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} при загрузке {}", resp.status(), url));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    fs::write(path, &bytes).map_err(|e| e.to_string())
}

fn maven_to_path(coords: &str) -> Option<String> {
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = if parts.len() >= 4 {
        format!("-{}", parts[3])
    } else {
        String::new()
    };
    Some(format!(
        "{}/{}/{}/{}-{}{}.jar",
        group, artifact, version, artifact, version, classifier
    ))
}

fn is_windows_x64_artifact(path_str: &str) -> bool {
    let lower = path_str.to_lowercase();
    if lower.contains("arm64") || lower.contains("aarch64") || lower.contains("x86.jar") {
        return false;
    }
    if lower.contains("natives-linux") || lower.contains("natives-macos") || lower.contains("natives-osx") {
        return false;
    }
    true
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

    fs::create_dir_all(&libs_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(assets_dir.join("indexes")).map_err(|e| e.to_string())?;
    fs::create_dir_all(assets_dir.join("objects")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&versions_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(instance_dir.join("mods")).map_err(|e| e.to_string())?;
    fs::create_dir_all(instance_dir.join("resourcepacks")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&natives_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&core_dir).map_err(|e| e.to_string())?;

    let emit = |stage: &str, percent: u8| {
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

    let java_bin = if config.auto_java || config.java_path.trim().is_empty() {
        ensure_zulu_java(&client, &game_version, &emit).await?
    } else {
        config.java_path.clone()
    };

    let mut cached_ok: Option<LaunchProfileCache> = None;
    if let Ok(cached_str) = fs::read_to_string(&cache_file) {
        if let Ok(parsed) = serde_json::from_str::<LaunchProfileCache>(&cached_str) {
            if parsed.cache_rev == CURRENT_CACHE_REV
                && parsed.classpath.iter().all(|p| Path::new(p).exists())
            {
                emit("Мгновенный старт из кэша WIST...", 95);
                cached_ok = Some(parsed);
            }
        }
    }

    let profile_cache = match cached_ok {
        Some(c) => c,
        None => {
            build_and_cache_profile(
                &client,
                &game_version,
                &versions_dir,
                &libs_dir,
                &natives_dir,
                &assets_dir,
                &cache_file,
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
        .arg(format!("-Xms{}M", (config.ram_mb / 2).max(512)))
        .arg("-XX:+UseG1GC")
        .arg("-XX:MaxGCPauseMillis=40")
        .arg("-XX:MaxDirectMemorySize=1024M")
        .arg("-Dorg.lwjgl.util.NoChecks=true")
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
        .arg("legacy")
        .stderr(Stdio::piped());

    let mut discord_detail = format!("Играет в Minecraft {} (Fabric)", game_version);
    if let Some(ref srv) = server_address {
        let trimmed = srv.trim();
        if !trimmed.is_empty() {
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
        cmd.creation_flags(0x00000080); // HIGH_PRIORITY_CLASS
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Не удалось запустить Java ({}). Ошибка: {}", java_bin, e))?;

    tokio::time::sleep(Duration::from_millis(1500)).await;
    if let Ok(Some(status)) = child.try_wait() {
        let mut err_out = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut err_out);
        }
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
    emit: &impl Fn(&str, u8),
) -> Result<LaunchProfileCache, String> {
    emit(&format!("Поиск манифеста Minecraft {}...", game_version), 8);
    let mojang_host = ["piston-meta", "mojang", "com"].join(".");
    let manifest_url = format!("https://{}/mc/game/version_manifest_v2.json", mojang_host);
    let manifest: Value = client
        .get(&manifest_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let version_url = manifest["versions"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|v| v["id"].as_str() == Some(game_version))
                .and_then(|v| v["url"].as_str())
        })
        .ok_or_else(|| format!("Версия {} ещё не вышла на серверах Mojang", game_version))?
        .to_string();

    let version_json: Value = client
        .get(&version_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    emit(&format!("Получение профиля Fabric {}...", game_version), 14);
    let fabric_host = ["meta", "fabricmc", "net"].join(".");
    let fabric_api_base = format!("https://{}/v2/versions/loader/", fabric_host);
    let fabric_loaders: Value = client
        .get(format!("{}{}", fabric_api_base, game_version))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let loader_version = fabric_loaders
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|item| item["loader"]["version"].as_str())
        .ok_or_else(|| format!("Загрузчик Fabric пока недоступен для {}", game_version))?
        .to_string();

    let fabric_profile: Value = client
        .get(format!(
            "{}{}/{}/profile/json",
            fabric_api_base, game_version, loader_version
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    emit("Загрузка ядра client.jar...", 22);
    let client_url = version_json["downloads"]["client"]["url"]
        .as_str()
        .ok_or("Не найдена ссылка на client.jar")?;
    let client_jar = versions_dir.join(format!("{}.jar", game_version));
    download_if_missing(client, client_url, &client_jar).await?;

    let mut classpath: Vec<String> = Vec::new();
    let mut seen_libs: HashSet<String> = HashSet::new();
    let maven_host = ["maven", "fabricmc", "net"].join(".");
    let default_maven = format!("https://{}/", maven_host);

    emit("Загрузка библиотек Fabric...", 32);
    if let Some(f_libs) = fabric_profile["libraries"].as_array() {
        for lib in f_libs {
            if let Some(name) = lib["name"].as_str() {
                if let Some(rel) = maven_to_path(name) {
                    let base_url = lib["url"].as_str().unwrap_or(&default_maven);
                    let url = format!("{}{}", base_url, rel);
                    let target = libs_dir.join(&rel);
                    download_if_missing(client, &url, &target).await?;
                    if seen_libs.insert(rel) {
                        classpath.push(target.to_string_lossy().to_string());
                    }
                }
            }
        }
    }

    emit("Загрузка библиотек Mojang и natives...", 46);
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
                    if !is_windows_x64_artifact(path_str) {
                        continue;
                    }
                    let target = libs_dir.join(path_str);
                    download_if_missing(client, url, &target).await?;
                    if seen_libs.insert(path_str.to_string()) {
                        classpath.push(target.to_string_lossy().to_string());
                    }
                    if path_str.contains("natives-windows") {
                        if let Ok(zip_bytes) = fs::read(&target) {
                            if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(zip_bytes)) {
                                for i in 0..archive.len() {
                                    if let Ok(mut file) = archive.by_index(i) {
                                        let out_name = file.name().to_string();
                                        if out_name.ends_with(".dll") {
                                            if let Some(fname) = Path::new(&out_name).file_name() {
                                                let out_path = natives_dir.join(fname);
                                                if !out_path.exists() {
                                                    if let Ok(mut out_f) = fs::File::create(&out_path) {
                                                        let _ = std::io::copy(&mut file, &mut out_f);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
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
                        download_if_missing(client, url, &target).await?;
                        if let Ok(zip_bytes) = fs::read(&target) {
                            if let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(zip_bytes)) {
                                for i in 0..archive.len() {
                                    if let Ok(mut file) = archive.by_index(i) {
                                        let out_name = file.name().to_string();
                                        if out_name.ends_with(".dll") {
                                            if let Some(fname) = Path::new(&out_name).file_name() {
                                                let out_path = natives_dir.join(fname);
                                                if !out_path.exists() {
                                                    if let Ok(mut out_f) = fs::File::create(&out_path) {
                                                        let _ = std::io::copy(&mut file, &mut out_f);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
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
    download_if_missing(client, asset_index_url, &index_file).await?;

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
                    if !obj_path.exists() {
                        let permit = sem.clone().acquire_owned().await.map_err(|e| e.to_string())?;
                        let cli = client.clone();
                        let url = format!("{}{}/{}", resources_base, prefix, hash_str);
                        tasks.push(tokio::spawn(async move {
                            let res = download_if_missing(&cli, &url, &obj_path).await;
                            drop(permit);
                            res
                        }));
                    }
                }
            }
        }

        let total = tasks.len().max(1);
        for (done, task) in tasks.into_iter().enumerate() {
            let _ = task.await;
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
            }
        }
    }

    let main_class = fabric_profile["mainClass"]
        .as_str()
        .unwrap_or("net.fabricmc.loader.impl.launch.knot.KnotClient")
        .to_string();

    let cache = LaunchProfileCache {
        cache_rev: CURRENT_CACHE_REV,
        main_class,
        asset_index_id,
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
