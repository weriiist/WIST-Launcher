use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter, Manager};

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
}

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
        r"C:\Program Files\Java",
        r"C:\Program Files\Eclipse Adoptium",
        r"C:\Program Files\Zulu",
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
    "javaw".to_string()
}

#[tauri::command]
fn load_config() -> LauncherConfig {
    let cfg_path = get_base_dir().join("config.json");
    if let Ok(data) = fs::read_to_string(&cfg_path) {
        if let Ok(cfg) = serde_json::from_str::<LauncherConfig>(&data) {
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

#[tauri::command]
async fn launch_minecraft(app: AppHandle, config: LauncherConfig) -> Result<String, String> {
    let game_version = config.selected_version.clone();
    let base_dir = get_base_dir();
    let libs_dir = base_dir.join("libraries");
    let assets_dir = base_dir.join("assets");
    let versions_dir = base_dir.join("versions").join(&game_version);
    let instance_dir = base_dir.join("instances").join(&game_version);
    let natives_dir = versions_dir.join("natives");

    fs::create_dir_all(&libs_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(assets_dir.join("indexes")).map_err(|e| e.to_string())?;
    fs::create_dir_all(assets_dir.join("objects")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&versions_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(instance_dir.join("mods")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&natives_dir).map_err(|e| e.to_string())?;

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
        .user_agent("WIST-Launcher/0.2.0")
        .build()
        .map_err(|e| e.to_string())?;

    emit(&format!("Поиск манифеста Minecraft {}...", game_version), 5);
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
                .find(|v| v["id"].as_str() == Some(&game_version))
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

    emit(&format!("Получение профиля Fabric {}...", game_version), 12);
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

    emit("Загрузка ядра client.jar...", 20);
    let client_url = version_json["downloads"]["client"]["url"]
        .as_str()
        .ok_or("Не найдена ссылка на client.jar")?;
    let client_jar = versions_dir.join(format!("{}.jar", game_version));
    download_if_missing(&client, client_url, &client_jar).await?;

    let mut classpath: Vec<String> = Vec::new();
    let mut seen_libs: HashSet<String> = HashSet::new();
    let maven_host = ["maven", "fabricmc", "net"].join(".");
    let default_maven = format!("https://{}/", maven_host);

    emit("Загрузка библиотек Fabric...", 30);
    if let Some(f_libs) = fabric_profile["libraries"].as_array() {
        for lib in f_libs {
            if let Some(name) = lib["name"].as_str() {
                if let Some(rel) = maven_to_path(name) {
                    let base_url = lib["url"].as_str().unwrap_or(&default_maven);
                    let url = format!("{}{}", base_url, rel);
                    let target = libs_dir.join(&rel);
                    download_if_missing(&client, &url, &target).await?;
                    if seen_libs.insert(rel) {
                        classpath.push(target.to_string_lossy().to_string());
                    }
                }
            }
        }
    }

    emit("Загрузка библиотек Mojang и natives...", 45);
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
                    let target = libs_dir.join(path_str);
                    download_if_missing(&client, url, &target).await?;
                    if seen_libs.insert(path_str.to_string()) {
                        classpath.push(target.to_string_lossy().to_string());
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
                        download_if_missing(&client, url, &target).await?;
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

    emit("Проверка звуков и ассетов...", 70);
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
    download_if_missing(&client, asset_index_url, &index_file).await?;

    let index_content: Value =
        serde_json::from_str(&fs::read_to_string(&index_file).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;

    let res_host = ["resources", "download", "minecraft", "net"].join(".");
    let resources_base = format!("https://{}/", res_host);
    if let Some(objects) = index_content["objects"].as_object() {
        let total = objects.len().max(1);
        for (idx, (_name, obj)) in objects.iter().enumerate() {
            if let Some(hash) = obj["hash"].as_str() {
                if hash.len() >= 2 {
                    let prefix = &hash[0..2];
                    let obj_path = assets_dir.join("objects").join(prefix).join(hash);
                    if !obj_path.exists() {
                        let url = format!("{}{}/{}", resources_base, prefix, hash);
                        download_if_missing(&client, &url, &obj_path).await?;
                    }
                }
            }
            if idx % 150 == 0 {
                let pct = 70 + ((idx * 25) / total) as u8;
                emit(&format!("Загрузка ассетов ({}/{})...", idx, total), pct);
            }
        }
    }

    emit("Запуск Minecraft Java Edition...", 98);
    let main_class = fabric_profile["mainClass"]
        .as_str()
        .unwrap_or("net.fabricmc.loader.impl.launch.knot.KnotClient");

    let active_acc = config
        .accounts
        .iter()
        .find(|a| a.username == config.active_username)
        .cloned()
        .unwrap_or_else(|| Account {
            username: config.active_username.clone(),
            uuid: generate_offline_uuid(&config.active_username),
        });

    let cp_joined = classpath.join(";");
    let java_bin = if config.java_path.trim().is_empty() {
        detect_java_internal()
    } else {
        config.java_path.clone()
    };

    Command::new(&java_bin)
        .current_dir(&instance_dir)
        .arg(format!("-Xmx{}M", config.ram_mb))
        .arg(format!("-Xms{}M", (config.ram_mb / 2).max(512)))
        .arg("-XX:+UseG1GC")
        .arg("-XX:+UnlockExperimentalVMOptions")
        .arg("-XX:G1NewSizePercent=20")
        .arg("-XX:G1ReservePercent=20")
        .arg("-XX:MaxGCPauseMillis=50")
        .arg("-XX:G1HeapRegionSize=32M")
        .arg(format!("-Djava.library.path={}", natives_dir.to_string_lossy()))
        .arg("-Dminecraft.launcher.brand=WIST-Launcher")
        .arg("-Dminecraft.launcher.version=0.2.0")
        .arg("-cp")
        .arg(&cp_joined)
        .arg(main_class)
        .arg("--username")
        .arg(&active_acc.username)
        .arg("--version")
        .arg(&format!("WIST-Fabric-{}", game_version))
        .arg("--gameDir")
        .arg(instance_dir.to_string_lossy().to_string())
        .arg("--assetsDir")
        .arg(assets_dir.to_string_lossy().to_string())
        .arg("--assetIndex")
        .arg(&asset_index_id)
        .arg("--uuid")
        .arg(&active_acc.uuid)
        .arg("--accessToken")
        .arg("0")
        .arg("--userType")
        .arg("legacy")
        .spawn()
        .map_err(|e| {
            format!(
                "Не удалось запустить Java ({}). Проверь путь к javaw.exe в настройках! Ошибка: {}",
                java_bin, e
            )
        })?;

    emit("Игра запущена!", 100);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }

    Ok("Minecraft запущен!".to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            load_config,
            save_config,
            create_offline_account,
            auto_detect_java,
            launch_minecraft
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
