import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Gamepad2, Sparkles, Blocks, Settings, UserRound, Play, Download, Cpu, HardDrive, ShieldCheck, WandSparkles, ChevronDown, Github } from "lucide-react";

type Tab = "Главная" | "Косметика" | "Моды" | "Профили" | "Настройки";
const tabs: {name:Tab; icon:any}[] = [
  {name:"Главная",icon:Gamepad2},{name:"Косметика",icon:Sparkles},{name:"Моды",icon:Blocks},{name:"Профили",icon:UserRound},{name:"Настройки",icon:Settings}
];

export default function App() {
  const [tab,setTab] = useState<Tab>("Главная");
  const [version,setVersion] = useState("1.21.4");
  const [ram,setRam] = useState(4);
  const [status,setStatus] = useState("Готов к запуску");
  const [busy,setBusy] = useState(false);

  async function launch() {
    setBusy(true); setStatus("Проверка среды запуска…");
    try {
      // Rust-команда намеренно пока не запускает игру: безопасная заглушка до реализации
      // загрузчика, авторизации и проверки выбранного игрового профиля.
      const result = await invoke<string>("launcher_status");
      setStatus(result);
    } catch {
      setStatus("Это демонстрационная сборка интерфейса. Игровой загрузчик ещё не подключён.");
    } finally { setBusy(false); }
  }

  return <div className="shell">
    <aside className="sidebar">
      <div className="brand"><div className="brand-mark">W</div><div><b>WIST</b><small>MINECRAFT LAUNCHER</small></div></div>
      <div className="nav-label">WORKSPACE</div>
      <nav>{tabs.map(({name,icon:Icon})=><button key={name} onClick={()=>setTab(name)} className={`nav-item ${tab===name?"active":""}`}><Icon size={18}/><span>{name}</span>{name==="Моды"&&<span className="nav-dot"/>}</button>)}</nav>
      <div className="sidebar-bottom"><div className="profile-mini"><div className="avatar">W</div><div><b>Локальный профиль</b><small>Не авторизован</small></div><ChevronDown size={15}/></div><div className="build-tag">WIST PREVIEW <span>0.1.0</span></div></div>
    </aside>
    <main className="main">
      <header className="topbar"><div className="crumb">WIST <span>/</span> {tab}</div><div className="top-actions"><span className="status-dot"/> Локальный режим <button className="icon-btn" title="Настройки" onClick={()=>setTab("Настройки")}><Settings size={17}/></button></div></header>
      {tab==="Главная"&&<div className="content">
        <section className="hero">
          <div className="hero-art"><div className="orb orb-one"/><div className="orb orb-two"/><div className="mountain m1"/><div className="mountain m2"/><div className="hero-grid"/></div>
          <div className="hero-content"><div className="eyebrow"><span className="eyebrow-line"/> YOUR WORLD. YOUR STYLE.</div><h1>Твоя игра.<br/><em>Твои правила.</em></h1><p>Один лаунчер для твоих миров, сборок и уникального стиля.</p><div className="hero-chips"><span><ShieldCheck size={14}/> Локальные профили</span><span><Sparkles size={14}/> WIST Cosmetics</span></div></div>
          <div className="hero-version"><span>SELECTED VERSION</span><b>MINECRAFT JAVA</b><strong>{version}</strong></div>
        </section>
        <div className="section-head"><div><div className="eyebrow">QUICK START</div><h2>Продолжим приключение?</h2></div><span className="muted">Выбери версию и запускай</span></div>
        <section className="launch-card">
          <div className="game-icon"><Gamepad2 size={26}/></div><div className="launch-info"><b>Minecraft: Java Edition</b><span>{status}</span></div>
          <label className="version-select"><span>ВЕРСИЯ</span><select value={version} onChange={e=>setVersion(e.target.value)}><option>1.21.4</option><option>1.21.1</option><option>1.20.1</option><option>1.19.2</option></select></label>
          <button className="play-btn" onClick={launch} disabled={busy}><Play size={17} fill="currentColor"/>{busy?"ПОДОЖДИ":"ИГРАТЬ"}</button>
        </section>
        <div className="grid-two">
          <section className="feature-card cosmetic-card"><div className="feature-icon purple"><WandSparkles size={19}/></div><div className="eyebrow">MAKE IT YOURS</div><h3>Твоя косметика</h3><p>Крылья, ауры, гало и эффекты — визуальные аксессуары для персонажа.</p><button className="text-link" onClick={()=>setTab("Косметика")}>Открыть гардероб <span>↗</span></button><div className="wing-art">✧</div></section>
          <section className="feature-card mods-card"><div className="feature-icon blue"><Blocks size={19}/></div><div className="eyebrow">MODRINTH READY</div><h3>Сборки и моды</h3><p>Управление модификациями и отдельными профилями игры.</p><button className="text-link" onClick={()=>setTab("Моды")}>Перейти к модам <span>↗</span></button><div className="cube-art">▧</div></section>
        </div>
        <div className="footnote"><Cpu size={14}/> Лёгкий интерфейс · Кэширование ресурсов · Контроль памяти Minecraft</div>
      </div>}
      {tab!=="Главная"&&<div className="content subpage"><div className="eyebrow">WIST WORKSPACE</div><h1>{tab}</h1>
        {tab==="Косметика"&&<><p className="sublead">Твой образ — твои правила. Косметика будет отображаться в игре через совместимый клиентский мод WIST Cosmetics.</p><div className="cosmetic-grid">{[["Ангельские крылья","3D-аксессуар на спину","✧"],["Аура Пустоты","Частицы вокруг персонажа","◉"],["Королевское гало","Эффект над головой","☼"],["Фиолетовый след","Эффект движения","〰"]].map(([a,b,c])=><div className="item-card" key={a}><div className="item-preview">{c}</div><b>{a}</b><small>{b}</small><span className="soon">СКОРО</span></div>)}</div></>}
        {tab==="Моды"&&<><p className="sublead">Каталог Modrinth и управление модами будут подключены к игровым профилям.</p><div className="notice"><Blocks/><div><b>Интеграция Modrinth</b><p>В этой стартовой версии каталог пока не загружает реальные проекты. Следующий этап — API Modrinth, установка файлов и проверка совместимости.</p></div></div></>}
        {tab==="Профили"&&<div className="notice"><UserRound/><div><b>Локальный профиль</b><p>Профили интерфейса доступны. Авторизация Microsoft и безопасное управление игровыми учётными записями ещё не реализованы.</p></div></div>}
        {tab==="Настройки"&&<><p className="sublead">Настройки производительности для Windows 10.</p><div className="setting-row"><div><b>Память Minecraft</b><small>Максимальный объём RAM для игры</small></div><strong>{ram} ГБ</strong></div><input className="range" type="range" min="2" max="12" value={ram} onChange={e=>setRam(Number(e.target.value))}/><div className="setting-row"><div><b>Аппаратное ускорение интерфейса</b><small>Использовать ускорение графики WebView2</small></div><span className="enabled">ВКЛЮЧЕНО</span></div><div className="setting-row"><div><b>Фоновые эффекты</b><small>Снижать анимацию при неактивном окне</small></div><span className="enabled">УМНО</span></div></>}
      </div>}
    </main>
  </div>;
}