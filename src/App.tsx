import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Play,
  Users,
  Settings,
  Sparkles,
  Package,
  ChevronUp,
  Check,
  Plus,
  Trash2,
  Cpu,
  Minus,
  X,
  RefreshCw,
} from "lucide-react";

interface Account {
  username: string;
  uuid: string;
}

interface LauncherConfig {
  accounts: Account[];
  active_username: string;
  selected_version: string;
  ram_mb: number;
  java_path: string;
}

interface ProgressPayload {
  stage: string;
  percent: number;
}

const FABRIC_VERSIONS = [
  { id: "1.16.5", label: "Minecraft 1.16.5" },
  { id: "1.21.4", label: "Minecraft 1.21.4" },
  { id: "1.21.11", label: "Minecraft 1.21.11" },
  { id: "26.3", label: "Minecraft 26.3" },
];

export default function App() {
  const [tab, setTab] = useState<"play" | "accounts" | "mods" | "cosmetics" | "settings">("play");
  const [config, setConfig] = useState<LauncherConfig | null>(null);
  const [dropdownOpen, setDropdownOpen] = useState(false);
  const [newNick, setNewNick] = useState("");
  const [launching, setLaunching] = useState(false);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [statusMsg, setStatusMsg] = useState<string>("");

  useEffect(() => {
    invoke<LauncherConfig>("load_config").then(setConfig).catch(console.error);
    const unlisten = listen<ProgressPayload>("launch-progress", (event) => {
      setProgress(event.payload);
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  const updateConfig = async (next: LauncherConfig) => {
    setConfig(next);
    await invoke("save_config", { config: next });
  };

  const handleAddAccount = async () => {
    if (!config) return;
    const clean = newNick.trim();
    if (clean.length < 3 || clean.length > 16) {
      setStatusMsg("Никнейм должен быть от 3 до 16 символов");
      return;
    }
    if (config.accounts.some((a) => a.username.toLowerCase() === clean.toLowerCase())) {
      setStatusMsg("Такой профиль уже существует");
      return;
    }
    const acc = await invoke<Account>("create_offline_account", { username: clean });
    const next: LauncherConfig = {
      ...config,
      accounts: [...config.accounts, acc],
      active_username: acc.username,
    };
    await updateConfig(next);
    setNewNick("");
    setStatusMsg("");
  };

  const handleDeleteAccount = async (username: string) => {
    if (!config || config.accounts.length <= 1) return;
    const filtered = config.accounts.filter((a) => a.username !== username);
    const nextActive =
      config.active_username === username ? filtered[0].username : config.active_username;
    await updateConfig({
      ...config,
      accounts: filtered,
      active_username: nextActive,
    });
  };

  const handleLaunch = async () => {
    if (!config || launching) return;
    setLaunching(true);
    setStatusMsg("");
    setProgress({ stage: "Подготовка к запуску...", percent: 2 });
    try {
      const res = await invoke<string>("launch_minecraft", { config });
      setStatusMsg(res);
    } catch (err) {
      setStatusMsg(String(err));
    } finally {
      setLaunching(false);
    }
  };

  const handleAutoJava = async () => {
    if (!config) return;
    const detected = await invoke<string>("auto_detect_java");
    await updateConfig({ ...config, java_path: detected });
  };

  const minimizeWindow = () => getCurrentWindow().minimize();
  const closeWindow = () => getCurrentWindow().close();

  const currentVerObj =
    FABRIC_VERSIONS.find((v) => v.id === config?.selected_version) || FABRIC_VERSIONS[1];

  return (
       <div className="window-shell">
      <div className="titlebar" data-tauri-drag-region>
        <div className="titlebar-brand" data-tauri-drag-region>
          <span className="brand-dot" />
          <span>WIST LAUNCHER</span>
          <span className="version-pill">v0.2.0</span>
        </div>

        <div className="window-controls">
          <button className="win-btn" onClick={minimizeWindow} title="Свернуть">
            <Minus size={14} />
          </button>
          <button className="win-btn close" onClick={closeWindow} title="Закрыть">
            <X size={14} />
          </button>
        </div>
      </div>

      <div className="app-body">
        <aside className="sidebar">
          <div className="nav-list">
            <button
              className={`nav-item ${tab === "play" ? "active" : ""}`}
              onClick={() => setTab("play")}
            >
              <Play size={18} />
              <span>Главная</span>
            </button>
            <button
              className={`nav-item ${tab === "accounts" ? "active" : ""}`}
              onClick={() => setTab("accounts")}
            >
              <Users size={18} />
              <span>Аккаунты</span>
            </button>
            <button
              className={`nav-item ${tab === "mods" ? "active" : ""}`}
              onClick={() => setTab("mods")}
            >
              <Package size={18} />
              <span>Моды (Modrinth)</span>
            </button>
            <button
              className={`nav-item ${tab === "cosmetics" ? "active" : ""}`}
              onClick={() => setTab("cosmetics")}
            >
              <Sparkles size={18} />
              <span>Косметика</span>
            </button>
            <button
              className={`nav-item ${tab === "settings" ? "active" : ""}`}
              onClick={() => setTab("settings")}
            >
              <Settings size={18} />
              <span>Настройки</span>
            </button>
          </div>

          {config && (
            <div
              className="active-profile-card"
              onClick={() => setTab("accounts")}
              style={{ cursor: "pointer" }}
            >
              <div className="avatar-box">
                {config.active_username.slice(0, 1).toUpperCase()}
              </div>
              <div style={{ overflow: "hidden" }}>
                <div
                  style={{
                    fontSize: 13,
                    fontWeight: 700,
                    whiteSpace: "nowrap",
                    textOverflow: "ellipsis",
                    overflow: "hidden",
                  }}
                >
                  {config.active_username}
                </div>
                <div style={{ fontSize: 11, color: "#c084fc" }}>
                  Offline • Fabric {config.selected_version}
                </div>
              </div>
            </div>
          )}
        </aside>

        <main className="main-content">
          {tab === "play" && config && (
            <>
              <div className="glass-card hero-card">
                <div>
                  <span className="version-pill" style={{ display: "inline-block", marginBottom: 14 }}>
                    WIST ENGINE • OPTIMIZED JVM
                  </span>
                  <h1 style={{ fontSize: 32, fontWeight: 800, letterSpacing: "-0.02em", marginBottom: 10 }}>
                    Добро пожаловать в WIST
                  </h1>
                  <p style={{ color: "rgba(255,255,255,0.7)", fontSize: 14, maxWidth: 540, lineHeight: 1.55 }}>
                    Чистый и быстрый клиент Minecraft на базе загрузчика Fabric. Изолированные папки сборок,
                    оптимизированный сборщик мусора G1GC для стабильного FPS и мгновенный старт.
                  </p>
                </div>

                <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 12 }}>
                  <div className="glass-card" style={{ padding: 14, background: "rgba(0,0,0,0.28)" }}>
                    <div style={{ fontSize: 11, color: "rgba(255,255,255,0.5)", marginBottom: 4 }}>
                      АКТИВНЫЙ ПРОФИЛЬ
                    </div>
                    <div style={{ fontSize: 15, fontWeight: 700 }}>{config.active_username}</div>
                  </div>
                  <div className="glass-card" style={{ padding: 14, background: "rgba(0,0,0,0.28)" }}>
                    <div style={{ fontSize: 11, color: "rgba(255,255,255,0.5)", marginBottom: 4 }}>
                      ВЫДЕЛЕНО ПАМЯТИ
                    </div>
                    <div style={{ fontSize: 15, fontWeight: 700 }}>{config.ram_mb} МБ RAM</div>
                  </div>
                  <div className="glass-card" style={{ padding: 14, background: "rgba(0,0,0,0.28)" }}>
                    <div style={{ fontSize: 11, color: "rgba(255,255,255,0.5)", marginBottom: 4 }}>
                      ПАПКА СБОРКИ
                    </div>
                    <div style={{ fontSize: 15, fontWeight: 700 }}>instances/{config.selected_version}</div>
                  </div>
                </div>
              </div>

              {(progress || statusMsg) && (
                <div className="glass-card" style={{ padding: "14px 18px" }}>
                  <div style={{ display: "flex", justifyContent: "space-between", fontSize: 13 }}>
                    <span style={{ color: "#e9d5ff", fontWeight: 600 }}>
                      {progress ? progress.stage : statusMsg}
                    </span>
                    {progress && (
                      <span style={{ color: "#c084fc", fontWeight: 700 }}>{progress.percent}%</span>
                    )}
                  </div>
                  {progress && (
                    <div className="progress-track">
                      <div className="progress-fill" style={{ width: `${progress.percent}%` }} />
                    </div>
                  )}
                  {progress && statusMsg && (
                    <div style={{ fontSize: 12, color: "#fca5a5", marginTop: 8 }}>{statusMsg}</div>
                  )}
                </div>
              )}

              <div className="launch-bar">
                <div className="dropdown-wrapper">
                  {dropdownOpen && (
                    <div className="dropdown-menu">
                      {FABRIC_VERSIONS.map((ver) => {
                        const selected = ver.id === config.selected_version;
                        return (
                          <button
                            key={ver.id}
                            className={`dropdown-option ${selected ? "selected" : ""}`}
                            onClick={() => {
                              updateConfig({ ...config, selected_version: ver.id });
                              setDropdownOpen(false);
                            }}
                          >
                            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                              {selected ? <Check size={15} color="#c084fc" /> : <span style={{ width: 15 }} />}
                              <span>{ver.id}</span>
                            </div>
                            <span className="fabric-badge">FABRIC</span>
                          </button>
                        );
                      })}
                    </div>
                  )}

                  <button
                    className="dropdown-trigger"
                    onClick={() => setDropdownOpen((prev) => !prev)}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                      <span style={{ fontWeight: 700, fontSize: 14 }}>{currentVerObj.id}</span>
                      <span className="fabric-badge">FABRIC</span>
                    </div>
                    <ChevronUp
                      size={16}
                      style={{
                        transform: dropdownOpen ? "rotate(180deg)" : "rotate(0deg)",
                        transition: "transform 0.2s",
                      }}
                    />
                  </button>
                </div>

                <button className="play-btn" onClick={handleLaunch} disabled={launching}>
                  <Play size={18} fill="#ffffff" />
                  <span>{launching ? "ЗАПУСК ИГРЫ..." : "ИГРАТЬ"}</span>
                </button>
              </div>
            </>
          )}

          {tab === "accounts" && config && (
            <div className="glass-card" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div>
                <h2 style={{ fontSize: 20, fontWeight: 800, marginBottom: 4 }}>Оффлайн-аккаунты</h2>
                <p style={{ fontSize: 13, color: "rgba(255,255,255,0.65)" }}>
                  Локальные профили со стандартным оффлайн-UUID для игры на серверах.
                </p>
              </div>

              <div style={{ display: "flex", gap: 10 }}>
                <input
                  className="input-glass"
                  style={{ userSelect: "text" }}
                  placeholder="Введи никнейм (3–16 символов)..."
                  value={newNick}
                  onChange={(e) => setNewNick(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && handleAddAccount()}
                />
                <button className="btn-secondary" onClick={handleAddAccount}>
                  <Plus size={16} />
                  <span>Добавить</span>
                </button>
              </div>

              {statusMsg && <div style={{ fontSize: 12, color: "#fca5a5" }}>{statusMsg}</div>}

              <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                {config.accounts.map((acc) => {
                  const isActive = acc.username === config.active_username;
                  return (
                    <div
                      key={acc.username}
                      className="glass-card"
                      style={{
                        padding: "12px 16px",
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        borderColor: isActive ? "rgba(168, 85, 247, 0.65)" : "rgba(255,255,255,0.08)",
                        background: isActive ? "rgba(147, 51, 234, 0.16)" : "rgba(0,0,0,0.25)",
                      }}
                    >
                      <div
                        style={{ display: "flex", alignItems: "center", gap: 12, cursor: "pointer", flex: 1 }}
                        onClick={() => updateConfig({ ...config, active_username: acc.username })}
                      >
                        <div className="avatar-box">{acc.username.slice(0, 1).toUpperCase()}</div>
                        <div>
                          <div style={{ fontWeight: 700, fontSize: 14 }}>{acc.username}</div>
                          <div style={{ fontSize: 11, color: "rgba(255,255,255,0.45)" }}>
                            UUID: {acc.uuid}
                          </div>
                        </div>
                      </div>

                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        {isActive ? (
                          <span className="version-pill">ВЫБРАН</span>
                        ) : (
                          <button
                            className="btn-secondary"
                            style={{ height: 34, padding: "0 12px" }}
                            onClick={() => updateConfig({ ...config, active_username: acc.username })}
                          >
                            Выбрать
                          </button>
                        )}
                        {config.accounts.length > 1 && (
                          <button
                            className="win-btn close"
                            onClick={() => handleDeleteAccount(acc.username)}
                            title="Удалить профиль"
                          >
                            <Trash2 size={14} />
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {tab === "settings" && config && (
            <div className="glass-card" style={{ display: "flex", flexDirection: "column", gap: 20 }}>
              <div>
                <h2 style={{ fontSize: 20, fontWeight: 800, marginBottom: 4 }}>
                  Настройки производительности и Java
                </h2>
                <p style={{ fontSize: 13, color: "rgba(255,255,255,0.65)" }}>
                  Для 1.16.5 требуется Java 8 или 17, для 1.21.4 / 1.21.11 / 26.3 — Java 21 или новее.
                </p>
              </div>

              <div>
                <div style={{ display: "flex", justifyContent: "space-between", marginBottom: 8 }}>
                  <span style={{ fontSize: 14, fontWeight: 600, display: "flex", alignItems: "center", gap: 8 }}>
                    <Cpu size={16} color="#c084fc" /> Выделенная оперативная память (RAM)
                  </span>
                  <span className="version-pill">{config.ram_mb} МБ</span>
                </div>
                <input
                  type="range"
                  min={1024}
                  max={16384}
                  step={512}
                  value={config.ram_mb}
                  onChange={(e) => updateConfig({ ...config, ram_mb: Number(e.target.value) })}
                  style={{ width: "100%", accentColor: "#9333ea", cursor: "pointer" }}
                />
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    fontSize: 11,
                    color: "rgba(255,255,255,0.45)",
                    marginTop: 4,
                  }}
                >
                  <span>1024 МБ</span>
                  <span>Рекомендуется: 4096 МБ</span>
                  <span>16384 МБ</span>
                </div>
              </div>

              <div>
                <div style={{ fontSize: 14, fontWeight: 600, marginBottom: 8 }}>
                  Путь к исполняемому файлу javaw.exe
                </div>
                <div style={{ display: "flex", gap: 10 }}>
                  <input
                    className="input-glass"
                    style={{ userSelect: "text" }}
                    value={config.java_path}
                    onChange={(e) => updateConfig({ ...config, java_path: e.target.value })}
                    placeholder="C:\Program Files\Java\...\bin\javaw.exe"
                  />
                  <button className="btn-secondary" onClick={handleAutoJava}>
                    <RefreshCw size={15} />
                    <span>Автопоиск</span>
                  </button>
                </div>
              </div>
            </div>
          )}

          {tab === "mods" && (
            <div className="glass-card">
              <h2 style={{ fontSize: 20, fontWeight: 800, marginBottom: 6 }}>Каталог модов Modrinth</h2>
              <p style={{ fontSize: 13, color: "rgba(255,255,255,0.65)" }}>
                Ядро и запуск уже готовы — следующим шагом подключим сюда поиск и установку модов с Modrinth в 1 клик!
              </p>
            </div>
          )}

          {tab === "cosmetics" && (
            <div className="glass-card">
              <h2 style={{ fontSize: 20, fontWeight: 800, marginBottom: 6 }}>WIST Косметика</h2>
              <p style={{ fontSize: 13, color: "rgba(255,255,255,0.65)" }}>
                Крылья, ауры и королевское гало подключим сразу после проверки запуска игры.
              </p>
            </div>
          )}
        </main>
      </div>
    </div>
  );
}
