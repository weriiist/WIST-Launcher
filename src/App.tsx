import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Play,
  Users,
  Settings,
  Sparkles,
  Package,
  Layers,
  ChevronUp,
  Check,
  Plus,
  Trash2,
  Cpu,
  Minus,
  X,
  RefreshCw,
  Search,
  Download,
  Globe,
  Zap,
  ShieldCheck,
  FolderOpen,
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
  auto_java: boolean;
  high_priority: boolean;
  close_on_launch: boolean;
  last_server: string;
}

interface ModrinthHit {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  icon_url: string | null;
  downloads: number;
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

const WIST_MODPACKS = [
  {
    id: "pvp-ultra",
    title: "WIST PvP Ultra FPS",
    badge: "МАКСИМАЛЬНЫЙ FPS",
    desc: "Сбалансированная киберспортивная сборка: убирает фризы в хабах, ускоряет рендер сущностей, ников и чанков.",
    mods: [
      { id: "P7dR8mSH", name: "Fabric API" },
      { id: "AANobbMI", name: "Sodium" },
      { id: "gvQqBUqZ", name: "Lithium" },
      { id: "5ZwdcRci", name: "ImmediatelyFast" },
      { id: "NNAgCjsB", name: "Entity Culling" },
      { id: "uXXizFIs", name: "FerriteCore" },
    ],
  },
  {
    id: "smooth-core",
    title: "WIST Lite Core",
    badge: "ДЛЯ СЛАБЫХ ПК",
    desc: "Минималистичный набор только из самых критичных оптимизаторов движка без изменения ванильного поведения.",
    mods: [
      { id: "P7dR8mSH", name: "Fabric API" },
      { id: "AANobbMI", name: "Sodium" },
      { id: "gvQqBUqZ", name: "Lithium" },
      { id: "uXXizFIs", name: "FerriteCore" },
    ],
  },
];


export default function App() {
  const [tab, setTab] = useState<"play" | "accounts" | "mods" | "modpacks" | "cosmetics" | "settings">("play");
  const [config, setConfig] = useState<LauncherConfig | null>(null);
  const [dropdownOpen, setDropdownOpen] = useState(false);
  const [newNick, setNewNick] = useState("");
  const [launching, setLaunching] = useState(false);
  const [gameRunning, setGameRunning] = useState(false);
  const [progress, setProgress] = useState<ProgressPayload | null>(null);
  const [statusMsg, setStatusMsg] = useState<string>("");
  const [statusIsError, setStatusIsError] = useState(false);

  const [lastServer, setLastServer] = useState<string>("");
  const [editingServer, setEditingServer] = useState(false);
  const [serverDraft, setServerDraft] = useState("");

  const [modQuery, setModQuery] = useState("");
  const [modResults, setModResults] = useState<ModrinthHit[]>([]);
  const [installedMods, setInstalledMods] = useState<string[]>([]);
  const [searchingMods, setSearchingMods] = useState(false);
  const [installingId, setInstallingId] = useState<string | null>(null);
  const [modMsg, setModMsg] = useState<string>("");
  const [installingPackId, setInstallingPackId] = useState<string | null>(null);
  const [packStatus, setPackStatus] = useState<string>("");

  const saveTimer = useRef<number | null>(null);

  useEffect(() => {
    invoke<LauncherConfig>("load_config")
      .then((cfg) => {
        setConfig(cfg);
      })
      .catch((err) => {
        console.error("Не удалось загрузить конфигурацию WIST:", err);
        setStatusIsError(true);
        setStatusMsg(`Не удалось загрузить настройки: ${String(err)}`);
      });

    const unlistenProgress = listen<ProgressPayload>("launch-progress", (event) => {
      setProgress(event.payload);
    });
    const unlistenState = listen<boolean>("game-state", (event) => {
      setGameRunning(event.payload);
      if (!event.payload) {
        setProgress(null);
        setLaunching(false);
      }
    });

    return () => {
      unlistenProgress.then((fn) => fn());
      unlistenState.then((fn) => fn());
      if (saveTimer.current !== null) {
        window.clearTimeout(saveTimer.current);
        saveTimer.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!config) return;
    let cancelled = false;

    invoke<string>("get_last_visited_server", {
      gameVersion: config.selected_version,
      fallback: config.last_server || "",
    })
      .then((srv) => {
        if (cancelled) return;
        setLastServer(srv);
        setServerDraft(srv);
      })
      .catch((err) => {
        console.error("Не удалось получить последний сервер:", err);
      });

    return () => {
      cancelled = true;
    };
  }, [config?.selected_version]);

  useEffect(() => {
    if (!config || tab !== "mods") return;
    refreshInstalledMods(config.selected_version).catch((err) => {
      setModMsg(`Не удалось получить список модов: ${String(err)}`);
    });
    if (modResults.length === 0) {
      handleSearchMods("", config.selected_version);
    }
  }, [config?.selected_version, tab]);

  const updateConfig = async (next: LauncherConfig) => {
    if (saveTimer.current !== null) {
      window.clearTimeout(saveTimer.current);
      saveTimer.current = null;
    }
    setConfig(next);
    await invoke("save_config", { config: next });
  };

  const updateConfigDebounced = (next: LauncherConfig) => {
    setConfig(next);
    if (saveTimer.current !== null) window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => {
      saveTimer.current = null;
      invoke("save_config", { config: next }).catch((err) => {
        console.error("Не удалось сохранить настройки WIST:", err);
        setStatusIsError(true);
        setStatusMsg(`Не удалось сохранить настройки: ${String(err)}`);
      });
    }, 300);
  };

  const refreshInstalledMods = async (ver: string) => {
    const list = await invoke<string[]>("list_installed_mods", { gameVersion: ver });
    setInstalledMods(list);
  };

  const handleOpenModsFolder = async () => {
    if (!config) return;
    await invoke("open_mods_folder", { gameVersion: config.selected_version });
  };

  const handleOpenInstanceFolder = async () => {
    if (!config) return;
    await invoke("open_instance_folder", { gameVersion: config.selected_version });
  };

  const handleClearCache = async () => {
    if (!config) return;
    await invoke("clear_version_cache", { gameVersion: config.selected_version });
    setStatusIsError(false);
    setStatusMsg("Кэш запуска сброшен");
  };

  const handleSearchMods = async (q = modQuery, ver = config?.selected_version || "1.21.4") => {
    setSearchingMods(true);
    setModMsg("");
    try {
      const hits = await invoke<ModrinthHit[]>("search_modrinth_mods", {
        query: q,
        gameVersion: ver,
      });
      setModResults(hits);
    } catch (e) {
      setModMsg(String(e));
    } finally {
      setSearchingMods(false);
    }
  };

  const handleInstallMod = async (projectId: string, title: string) => {
    if (!config || installingId) return;
    setInstallingId(projectId);
    setModMsg("");
    try {
      const file = await invoke<string>("install_modrinth_mod", {
        projectId,
        gameVersion: config.selected_version,
      });
      setModMsg(`Установлен: ${title} (${file})`);
      await refreshInstalledMods(config.selected_version);
    } catch (e) {
      setModMsg(String(e));
    } finally {
      setInstallingId(null);
    }
  };

  const handleInstallModpack = async (pack: (typeof WIST_MODPACKS)[number]) => {
    if (!config || installingPackId) return;
    setInstallingPackId(pack.id);
    let installedCount = 0;
    for (const m of pack.mods) {
      setPackStatus(`Установка ${m.name} для ${config.selected_version}...`);
      try {
        await invoke<string>("install_modrinth_mod", {
          projectId: m.id,
          gameVersion: config.selected_version,
        });
        installedCount++;
      } catch {
        // Пропускаем мод, если автор ещё не выпустил его под самую новую версию
      }
    }
    await refreshInstalledMods(config.selected_version);
    setPackStatus(
      `Готово! Установлено модов: ${installedCount} из ${pack.mods.length} в сборку ${config.selected_version}.`
    );
    setInstallingPackId(null);
  };

  const handleDeleteMod = async (filename: string) => {
    if (!config) return;
    await invoke("delete_installed_mod", {
      gameVersion: config.selected_version,
      filename,
    });
    await refreshInstalledMods(config.selected_version);
  };

  const handleAddAccount = async () => {
    if (!config) return;
    const clean = newNick.trim();
    if (clean.length < 3 || clean.length > 16) {
      setStatusIsError(true);
      setStatusMsg("Никнейм должен быть от 3 до 16 символов");
      return;
    }
    if (config.accounts.some((a) => a.username.toLowerCase() === clean.toLowerCase())) {
      setStatusIsError(true);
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

  const handleLaunch = async (serverToJoin?: string) => {
    if (!config || launching || gameRunning) return;
    setLaunching(true);
    setStatusMsg("");
    setStatusIsError(false);
    setProgress({ stage: "Подготовка WIST Engine...", percent: 2 });

    // Сбрасываем отложенный таймер сохранения (например, если только что двигали ползунок RAM)
    if (saveTimer.current !== null) {
      window.clearTimeout(saveTimer.current);
      saveTimer.current = null;
      await invoke("save_config", { config }).catch(() => {});
    }

    try {
      const res = await invoke<string>("launch_minecraft", {
        config,
        serverAddress: serverToJoin || null,
      });
      setStatusIsError(false);
      setStatusMsg(res);
    } catch (err) {
      setStatusIsError(true);
      setStatusMsg(String(err));
      setProgress(null);
      setGameRunning(false);
    } finally {
      setLaunching(false);
    }
  };

  const handleSaveQuickServer = async () => {
    if (!config) return;
    const clean = serverDraft.trim();
    setLastServer(clean);
    setEditingServer(false);
    await updateConfig({ ...config, last_server: clean });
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
          <span className="version-pill">v0.4.1</span>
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
              className={`nav-item ${tab === "modpacks" ? "active" : ""}`}
              onClick={() => setTab("modpacks")}
            >
              <Layers size={18} />
              <span>Сборки</span>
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
                  <span className="version-pill" style={{ display: "inline-block", marginBottom: 10 }}>
                    WIST ENGINE • ULTRA PERFORMANCE • DISCORD RPC
                  </span>
                  <h1 style={{ fontSize: 28, fontWeight: 800, letterSpacing: "-0.02em", marginBottom: 6 }}>
                    Добро пожаловать в WIST
                  </h1>
                  <p style={{ color: "rgba(255,255,255,0.72)", fontSize: 13, lineHeight: 1.5 }}>
                    Ультра-быстрый клиент на движке Rust + Fabric. Мгновенный запуск из кэша и максимальный буст кадров.
                  </p>
                </div>

                <div className="end-showcase-grid">
                  <div className="end-banner-card end-banner-pvp">
                    <svg className="end-islands-svg" viewBox="0 0 400 180" preserveAspectRatio="none">
                      <circle cx="315" cy="38" r="24" fill="rgba(240, 171, 252, 0.35)" />
                      <polygon points="0,150 95,118 185,142 140,180 0,180" fill="rgba(22, 12, 46, 0.9)" />
                      <polygon points="210,132 310,104 400,126 400,180 235,180" fill="rgba(18, 9, 38, 0.92)" />
                      <rect x="275" y="74" width="12" height="36" fill="rgba(12, 6, 26, 0.95)" />
                      <rect x="330" y="62" width="14" height="48" fill="rgba(12, 6, 26, 0.95)" />
                    </svg>
                    <div style={{ position: "relative", zIndex: 2 }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 6, marginBottom: 6 }}>
                        <Zap size={15} color="#e879f9" />
                        <span style={{ fontSize: 11, fontWeight: 800, letterSpacing: "0.06em", color: "#f0abfc" }}>
                          БУСТ В PVP И ПЛАВНОСТЬ
                        </span>
                      </div>
                      <div style={{ fontSize: 16, fontWeight: 800, marginBottom: 5 }}>
                        Ультра-скорость и отзывчивость
                      </div>
                      <div style={{ fontSize: 12, color: "rgba(255,255,255,0.82)", lineHeight: 1.45 }}>
                        Идеален для жёсткого PvP: высокий 1% Low FPS, минимальная задержка ввода и лёгкий движок без фоновой нагрузки.
                      </div>
                    </div>
                  </div>

                  <div className="end-banner-card end-banner-perf">
                    <svg className="end-islands-svg" viewBox="0 0 400 180" preserveAspectRatio="none">
                      <circle cx="95" cy="36" r="26" fill="rgba(192, 132, 252, 0.32)" />
                      <polygon points="30,138 150,108 245,136 190,180 15,180" fill="rgba(20, 10, 42, 0.9)" />
                      <polygon points="260,145 355,116 400,132 400,180 265,180" fill="rgba(15, 8, 32, 0.94)" />
                      <rect x="115" y="68" width="13" height="44" fill="rgba(12, 6, 26, 0.95)" />
                    </svg>
                    <div style={{ position: "relative", zIndex: 2 }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 6, marginBottom: 6 }}>
                        <ShieldCheck size={15} color="#c084fc" />
                        <span style={{ fontSize: 11, fontWeight: 800, letterSpacing: "0.06em", color: "#d8b4fe" }}>
                          ЛИДЕР ПРОИЗВОДИТЕЛЬНОСТИ
                        </span>
                      </div>
                      <div style={{ fontSize: 16, fontWeight: 800, marginBottom: 5 }}>
                        Лучший на рынке по оптимизации
                      </div>
                      <div style={{ fontSize: 12, color: "rgba(255,255,255,0.82)", lineHeight: 1.45 }}>
                        Автоподбор быстрой Java Azul Zulu, кэш запуска за 2 мс и настроенный сборщик мусора G1GC для стабильных кадров.
                      </div>
                    </div>
                  </div>
                </div>

                <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr 1.25fr", gap: 12 }}>
                  <div className="glass-card" style={{ padding: 13, background: "rgba(0,0,0,0.3)", borderRadius: 16 }}>
                    <div style={{ fontSize: 11, color: "rgba(255,255,255,0.5)", marginBottom: 3 }}>
                      АКТИВНЫЙ ПРОФИЛЬ
                    </div>
                    <div style={{ fontSize: 15, fontWeight: 700 }}>{config.active_username}</div>
                  </div>

                  <div className="glass-card" style={{ padding: 13, background: "rgba(0,0,0,0.3)", borderRadius: 16 }}>
                    <div style={{ fontSize: 11, color: "rgba(255,255,255,0.5)", marginBottom: 3 }}>
                      ВЫДЕЛЕНО ПАМЯТИ
                    </div>
                    <div style={{ fontSize: 15, fontWeight: 700 }}>{config.ram_mb} МБ RAM</div>
                  </div>

                  {editingServer ? (
                    <div
                      className="glass-card"
                      style={{
                        padding: "8px 10px",
                        background: "rgba(0,0,0,0.45)",
                        borderRadius: 16,
                        display: "flex",
                        gap: 6,
                        alignItems: "center",
                      }}
                    >
                      <input
                        className="input-glass"
                        style={{ height: 34, fontSize: 12, userSelect: "text" }}
                        placeholder="IP (напр. mc.funtime.su)"
                        value={serverDraft}
                        onChange={(e) => setServerDraft(e.target.value)}
                        onKeyDown={(e) => e.key === "Enter" && handleSaveQuickServer()}
                      />
                      <button
                        className="btn-secondary"
                        style={{ height: 34, padding: "0 12px" }}
                        onClick={handleSaveQuickServer}
                      >
                        OK
                      </button>
                    </div>
                  ) : (
                    <div style={{ display: "flex", gap: 6 }}>
                      <button
                        className="quick-server-btn"
                        disabled={launching || gameRunning}
                        onClick={() => {
                          if (lastServer) {
                            handleLaunch(lastServer);
                          } else {
                            setEditingServer(true);
                          }
                        }}
                        title={lastServer ? `Войти сразу на ${lastServer}` : "Указать IP сервера"}
                      >
                        <div style={{ overflow: "hidden" }}>
                          <div style={{ fontSize: 10, fontWeight: 800, color: "#d8b4fe", letterSpacing: "0.05em" }}>
                            ПОСЛЕДНИЙ СЕРВЕР
                          </div>
                          <div
                            style={{
                              fontSize: 13,
                              fontWeight: 700,
                              whiteSpace: "nowrap",
                              textOverflow: "ellipsis",
                              overflow: "hidden",
                            }}
                          >
                            {lastServer || "Нажми, чтобы указать IP"}
                          </div>
                        </div>
                        <Globe size={18} color="#c084fc" style={{ flexShrink: 0 }} />
                      </button>
                      <button
                        className="btn-secondary"
                        style={{ height: "100%", padding: "0 12px", borderRadius: 16 }}
                        onClick={() => setEditingServer(true)}
                        title="Изменить IP сервера"
                      >
                        IP
                      </button>
                    </div>
                  )}
                </div>
              </div>

              {(progress || statusMsg) && (
                <div className="glass-card" style={{ padding: "12px 16px" }}>
                  <div style={{ display: "flex", justifyContent: "space-between", fontSize: 13 }}>
                    <span
                      style={{
                        color: !progress && statusIsError ? "#fca5a5" : "#e9d5ff",
                        fontWeight: 600,
                        whiteSpace: "pre-wrap",
                      }}
                    >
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
                    <div
                      style={{
                        fontSize: 12,
                        color: statusIsError ? "#fca5a5" : "#6ee7b7",
                        marginTop: 6,
                        fontWeight: 600,
                        whiteSpace: "pre-wrap",
                      }}
                    >
                      {statusMsg}
                    </div>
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

                <button
                  className={`play-btn ${gameRunning ? "running" : ""}`}
                  onClick={() => handleLaunch()}
                  disabled={launching || gameRunning}
                >
                  <Play size={18} fill="#ffffff" />
                  <span>
                    {gameRunning ? "ЗАПУЩЕНО" : launching ? "ЗАПУСК ИГРЫ..." : "ИГРАТЬ"}
                  </span>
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

              {statusMsg && statusIsError && (
                <div style={{ fontSize: 12, color: "#fca5a5" }}>{statusMsg}</div>
              )}

              <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                {config.accounts.map((acc) => {
                  const isActive = acc.username === config.active_username;
                  return (
                    <div
                      key={acc.username}
                      className="glass-card"
                      style={{
                        padding: "12px 16px",
                        borderRadius: 16,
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
                            style={{ height: 34, padding: "0 14px" }}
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

          {tab === "mods" && config && (
            <div className="glass-card" style={{ display: "flex", flexDirection: "column", gap: 14, flex: 1 }}>
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                <div>
                  <h2 style={{ fontSize: 20, fontWeight: 800 }}>Каталог модов Modrinth</h2>
                  <p style={{ fontSize: 12, color: "rgba(255,255,255,0.65)" }}>
                    Автофильтр строго под Fabric {config.selected_version}
                  </p>
                </div>
                <div style={{ display: "flex", gap: 8 }}>
                  <button className="btn-secondary" onClick={handleOpenModsFolder}>
                    <FolderOpen size={15} />
                    <span>Папка модов</span>
                  </button>
                  <button className="btn-secondary" onClick={handleOpenInstanceFolder}>
                    <FolderOpen size={15} />
                    <span>Папка игры</span>
                  </button>
                  <button
                    className="btn-secondary"
                    disabled={installingId !== null}
                    onClick={() => handleInstallMod("P7dR8mSH", "Fabric API")}
                  >
                    <Download size={15} />
                    <span>{installingId === "P7dR8mSH" ? "Установка..." : "Fabric API"}</span>
                  </button>
                </div>
              </div>

              <div style={{ display: "flex", gap: 10 }}>
                <input
                  className="input-glass"
                  style={{ userSelect: "text" }}
                  placeholder="Поиск модов (Sodium, Lithium, ImmediatelyFast, AppleSkin...)"
                  value={modQuery}
                  onChange={(e) => setModQuery(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && handleSearchMods()}
                />
                <button className="btn-secondary" onClick={() => handleSearchMods()} disabled={searchingMods}>
                  <Search size={15} />
                  <span>{searchingMods ? "Поиск..." : "Найти"}</span>
                </button>
              </div>

              {modMsg && (
                <div style={{ fontSize: 12, color: "#d8b4fe", fontWeight: 600 }}>{modMsg}</div>
              )}

              <div style={{ display: "grid", gridTemplateColumns: "1.35fr 0.85fr", gap: 14, flex: 1, overflow: "hidden" }}>
                <div style={{ overflowY: "auto", display: "flex", flexDirection: "column", gap: 8, paddingRight: 4 }}>
                  {modResults.map((hit) => (
                    <div
                      key={hit.project_id}
                      className="glass-card"
                      style={{
                        padding: 12,
                        borderRadius: 16,
                        background: "rgba(0,0,0,0.28)",
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 10,
                      }}
                    >
                      <div style={{ overflow: "hidden" }}>
                        <div style={{ fontWeight: 700, fontSize: 14 }}>{hit.title}</div>
                        <div
                          style={{
                            fontSize: 11,
                            color: "rgba(255,255,255,0.6)",
                            whiteSpace: "nowrap",
                            textOverflow: "ellipsis",
                            overflow: "hidden",
                          }}
                        >
                          {hit.description}
                        </div>
                      </div>
                      <button
                        className="btn-secondary"
                        style={{ height: 34, padding: "0 14px" }}
                        disabled={installingId !== null}
                        onClick={() => handleInstallMod(hit.project_id, hit.title)}
                      >
                        <Download size={14} />
                        <span>{installingId === hit.project_id ? "..." : "Скачать"}</span>
                      </button>
                    </div>
                  ))}
                </div>

                <div
                  className="glass-card"
                  style={{
                    padding: 12,
                    borderRadius: 16,
                    background: "rgba(0,0,0,0.28)",
                    display: "flex",
                    flexDirection: "column",
                    gap: 8,
                    overflowY: "auto",
                  }}
                >
                  <div style={{ fontSize: 12, fontWeight: 800, color: "#d8b4fe" }}>
                    УСТАНОВЛЕНО ({installedMods.length})
                  </div>
                  {installedMods.length === 0 ? (
                    <div style={{ fontSize: 12, color: "rgba(255,255,255,0.45)" }}>
                      В папке mods для {config.selected_version} пока пусто.
                    </div>
                  ) : (
                    installedMods.map((fname) => (
                      <div
                        key={fname}
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          padding: "8px 12px",
                          borderRadius: 12,
                          background: "rgba(255,255,255,0.04)",
                          fontSize: 12,
                          gap: 8,
                        }}
                      >
                        <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                          {fname}
                        </span>
                        <button
                          className="win-btn close"
                          style={{ width: 26, height: 26, flexShrink: 0 }}
                          onClick={() => handleDeleteMod(fname)}
                          title="Удалить мод"
                        >
                          <Trash2 size={12} />
                        </button>
                      </div>
                    ))
                  )}
                </div>
              </div>
            </div>
          )}

          {tab === "modpacks" && config && (
            <div className="glass-card" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div>
                <h2 style={{ fontSize: 20, fontWeight: 800, marginBottom: 4 }}>
                  Авторские FPS-сборки WIST ({config.selected_version})
                </h2>
                <p style={{ fontSize: 13, color: "rgba(255,255,255,0.65)" }}>
                  Установка проверенной оптимизирующей связки модов с Modrinth в 1 клик под выбранную версию.
                </p>
              </div>

              {packStatus && (
                <div
                  className="glass-card"
                  style={{
                    padding: "10px 14px",
                    borderRadius: 14,
                    background: "rgba(147, 51, 234, 0.16)",
                    fontSize: 13,
                    color: "#e9d5ff",
                  }}
                >
                  {packStatus}
                </div>
              )}

              <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 14 }}>
                {WIST_MODPACKS.map((pack) => (
                  <div
                    key={pack.id}
                    className="glass-card"
                    style={{
                      padding: 18,
                      borderRadius: 18,
                      background: "rgba(0,0,0,0.3)",
                      display: "flex",
                      flexDirection: "column",
                      justifyContent: "space-between",
                      gap: 14,
                    }}
                  >
                    <div>
                      <span className="version-pill" style={{ display: "inline-block", marginBottom: 8 }}>
                        {pack.badge}
                      </span>
                      <div style={{ fontSize: 17, fontWeight: 800, marginBottom: 6 }}>{pack.title}</div>
                      <p style={{ fontSize: 12, color: "rgba(255,255,255,0.7)", lineHeight: 1.5, marginBottom: 10 }}>
                        {pack.desc}
                      </p>
                      <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
                        {pack.mods.map((m) => (
                          <span
                            key={m.id}
                            style={{
                              fontSize: 11,
                              padding: "3px 9px",
                              borderRadius: 999,
                              background: "rgba(255,255,255,0.06)",
                              border: "1px solid rgba(255,255,255,0.1)",
                            }}
                          >
                            {m.name}
                          </span>
                        ))}
                      </div>
                    </div>

                    <button
                      className="btn-secondary"
                      style={{ width: "100%", height: 42 }}
                      disabled={installingPackId !== null}
                      onClick={() => handleInstallModpack(pack)}
                    >
                      <Download size={15} />
                      <span>
                        {installingPackId === pack.id
                          ? "Установка сборки..."
                          : `Установить на ${config.selected_version}`}
                      </span>
                    </button>
                  </div>
                ))}
              </div>
            </div>
          )}

          {tab === "cosmetics" && (
            <div className="glass-card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <span className="version-pill" style={{ width: "fit-content" }}>
                СКОРО В v0.5.0
              </span>
              <h2 style={{ fontSize: 22, fontWeight: 800 }}>WIST 3D-Косметика</h2>
              <p style={{ fontSize: 14, color: "rgba(255,255,255,0.75)", lineHeight: 1.6, maxWidth: 620 }}>
                3D-крылья, ауры и королевское гало появятся в следующем обновлении v0.5.0.
              </p>
            </div>
          )}

          {tab === "settings" && config && (
            <div className="glass-card" style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              <div>
                <h2 style={{ fontSize: 20, fontWeight: 800, marginBottom: 4 }}>
                  Настройки ультра-производительности и Java
                </h2>
                <p style={{ fontSize: 13, color: "rgba(255,255,255,0.65)" }}>
                  Лаунчер автоматически подбирает быструю Java Azul Zulu (17 для 1.16.5, 21 для 1.21.x, 25 для 26.3).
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
                  onChange={(e) => updateConfigDebounced({ ...config, ram_mb: Number(e.target.value) })}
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

              <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                <label
                  className="glass-card"
                  style={{
                    padding: 14,
                    borderRadius: 16,
                    background: "rgba(0,0,0,0.28)",
                    display: "flex",
                    alignItems: "center",
                    gap: 10,
                    cursor: "pointer",
                  }}
                >
                  <input
                    type="checkbox"
                    checked={config.auto_java}
                    onChange={(e) => updateConfig({ ...config, auto_java: e.target.checked })}
                    style={{ accentColor: "#9333ea", width: 16, height: 16 }}
                  />
                  <span style={{ fontSize: 13, fontWeight: 600 }}>Автозагрузка быстрой Azul Zulu Java</span>
                </label>

                <label
                  className="glass-card"
                  style={{
                    padding: 14,
                    borderRadius: 16,
                    background: "rgba(0,0,0,0.28)",
                    display: "flex",
                    alignItems: "center",
                    gap: 10,
                    cursor: "pointer",
                  }}
                >
                  <input
                    type="checkbox"
                    checked={config.high_priority}
                    onChange={(e) => updateConfig({ ...config, high_priority: e.target.checked })}
                    style={{ accentColor: "#9333ea", width: 16, height: 16 }}
                  />
                  <span style={{ fontSize: 13, fontWeight: 600 }}>Высокий приоритет процесса (CPU Boost)</span>
                </label>

                <label
                  className="glass-card"
                  style={{
                    padding: 14,
                    borderRadius: 16,
                    background: "rgba(0,0,0,0.28)",
                    display: "flex",
                    alignItems: "center",
                    gap: 10,
                    cursor: "pointer",
                    gridColumn: "1 / -1",
                  }}
                >
                  <input
                    type="checkbox"
                    checked={config.close_on_launch}
                    onChange={(e) => updateConfig({ ...config, close_on_launch: e.target.checked })}
                    style={{ accentColor: "#9333ea", width: 16, height: 16 }}
                  />
                  <span style={{ fontSize: 13, fontWeight: 600 }}>
                    Закрывать лаунчер после запуска игры (экономия ОЗУ)
                  </span>
                </label>
              </div>

              <div>
                <div style={{ fontSize: 14, fontWeight: 600, marginBottom: 8 }}>
                  Ручной путь к javaw.exe (если выключена автозагрузка Zulu)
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

              <div style={{ display: "flex", gap: 10 }}>
                <button className="btn-secondary" onClick={handleClearCache}>
                  <RefreshCw size={15} />
                  <span>Сбросить кэш запуска</span>
                </button>
                {statusMsg && (
                  <div
                    style={{
                      fontSize: 12,
                      color: statusIsError ? "#fca5a5" : "#6ee7b7",
                      alignSelf: "center",
                    }}
                  >
                    {statusMsg}
                  </div>
                )}
              </div>
            </div>
          )}
        </main>
      </div>
    </div>
  );
}
