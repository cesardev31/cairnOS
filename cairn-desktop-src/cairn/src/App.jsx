import React, { createContext, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { AnimatePresence, MotionConfig, animate, motion, useAnimate, useDragControls, useMotionValue, useSpring, useTransform } from "framer-motion";
import {
  Activity, Aperture, Archive, ArrowLeft, ArrowRight, AudioLines, BatteryFull, Box, Briefcase, Calculator, Check, ChevronDown,
  Clock, Code, Copy, Eye, EyeOff, FileDown, FileText, Film, Folder, Globe, HardDrive, Image as ImageIcon, Info, Keyboard,
  KeyRound, Languages, LayoutGrid, Lock, LogIn, Mail, MapPin, Minus, Monitor, Moon, Palette, PenTool, Play, Plus, Presentation,
  RefreshCw, RotateCcw, Search, Settings, Shapes, ShieldCheck, SlidersHorizontal, Smartphone, Sparkles, StickyNote, Sun,
  SunMoon, Table2, Terminal, User, Volume2, VolumeX, Wifi, WifiOff, X,
  ArrowUpDown, CheckSquare, ChevronLeft, ChevronRight, ClipboardPaste, ExternalLink, FilePlus, FolderPlus, Home, List, MoreHorizontal,
  PanelRight, Pencil, Pin, Scissors, Tag, Trash2, Undo2, ArrowUpRight, CalendarDays, Cloud, CloudRain, CloudSun, Cpu, Maximize2, Bluetooth, Captions, Contrast, Leaf, Plane, PanelLeft, Save, FileCode, ZoomIn, ZoomOut, RotateCw, FlipHorizontal, Heart, Pause, Star,
  Layers, ClipboardList,
} from "lucide-react";
import { ClipboardPanel, DynamicIsland, NotificationBanners, NotificationCenter, SYS_APP, SpacesPanel, TrayIsland, TrayMedia, TrayMonitor, TraySync, useClipboard, useDesks, useMedia, useNotifications, useOnChange, useTimer } from "./islands/index.js";
import { BRAND, iconSvg, markSvg } from "./brand.mjs";

/* ══════════════════════════════════════════════════════════════════
   1 · CONFIGURACIÓN — textos, colores, tamaños y valores iniciales.
   Casi cualquier iteración de diseño empieza (y termina) aquí.
   ══════════════════════════════════════════════════════════════════ */

const START_STEP = 3; // 0-7. El prototipo abre en «Tu cuenta»; la tienda es el paso 6.
const IX = { language: 1, appearance: 2, user: 3, wifi: 4, apps: 5, privacy: 6, done: 7 };
const BASE_SYSTEM_GB = 5.2; // Dato ficticio de diseño.

const STEPS = [
  { id: "bienvenida", name: "Bienvenida" },
  { id: "idioma", name: "Idioma y región", title: "Idioma y región", subtitle: "Elige cómo te habla Cairn",
    desc: "Estos ajustes definen el idioma del sistema, el teclado y cómo se muestran las fechas y horas." },
  { id: "apariencia", name: "Apariencia", title: "Apariencia", subtitle: "Dale tu estilo al escritorio",
    desc: "Cada cambio se aplica al instante en la vista previa y en esta misma ventana." },
  { id: "usuario", name: "Tu cuenta", title: "Tu cuenta", subtitle: "Crea tu usuario",
    desc: "Estos datos identifican tu cuenta cada vez que inicias sesión en Cairn." },
  { id: "wifi", name: "Red Wi‑Fi", title: "Red", subtitle: "Conéctate a internet",
    desc: "Con conexión podrás explorar la tienda de aplicaciones. Sin ella puedes seguir y conectarte más tarde." },
  { id: "aplicaciones", name: "Aplicaciones", title: "Aplicaciones", subtitle: "Elige qué instalar",
    desc: "Explora la tienda y añade las aplicaciones que quieres instalar ahora. Podrás cambiarlas más adelante." },
  { id: "privacidad", name: "Privacidad y seguridad", title: "Privacidad y seguridad", subtitle: "Tú decides qué comparte tu sistema",
    desc: "Cairn parte de valores prudentes. Ajusta cada opción a tu forma de trabajar." },
  { id: "listo", name: "Todo está listo" },
];

const LANGS = [
  { id: "es", label: "Español" }, { id: "en", label: "English" }, { id: "pt", label: "Português" },
  { id: "fr", label: "Français" }, { id: "de", label: "Deutsch" },
];
const REGIONS = [
  { id: "CO", label: "Colombia" }, { id: "MX", label: "México" }, { id: "AR", label: "Argentina" },
  { id: "CL", label: "Chile" }, { id: "PE", label: "Perú" }, { id: "ES", label: "España" },
  { id: "US", label: "Estados Unidos" }, { id: "BR", label: "Brasil" },
];
const KEYBOARDS = [
  { id: "latam", label: "Latinoamericano" }, { id: "es", label: "Español (España)" },
  { id: "us", label: "Inglés (EE. UU.)" }, { id: "intl", label: "Inglés internacional" },
  { id: "br", label: "Portugués (Brasil)" },
];
const TIME_FORMATS = [{ id: "24h", label: "24 horas" }, { id: "12h", label: "12 horas" }];

const MODES = [
  { id: "light", label: "Claro", icon: Sun }, { id: "dark", label: "Oscuro", icon: Moon },
  { id: "auto", label: "Automático", icon: SunMoon },
];
const ACCENTS = [
  { id: "indigo", label: "Índigo", color: "#5457d6" }, { id: "violeta", label: "Violeta", color: "#7c4ddb" },
  { id: "azul", label: "Azul lago", color: "#2f6fe0" }, { id: "turquesa", label: "Turquesa", color: "#0f8f8a" },
  { id: "rosa", label: "Rosa alba", color: "#d1408a" }, { id: "cobre", label: "Cobre", color: "#c9601a" },
];
const WALLPAPERS = [
  { id: "lago", label: "Lago alpino", sky: ["#1f2a78", "#5b5bd6", "#b49cf0", "#f4cfe6"], peaks: ["#a99be8", "#6a62c4", "#2c2a72"], lake: ["#8f8de6", "#1b1d55"], sun: "#fff3e6", sunAt: [1090, 330] },
  { id: "alba", label: "Alba", sky: ["#2b2a66", "#8a5fc9", "#f09bb4", "#ffd7a6"], peaks: ["#c48bc9", "#7c4f9e", "#33265f"], lake: ["#d79bc4", "#2a1f55"], sun: "#fff0c9", sunAt: [520, 430] },
  { id: "noche", label: "Noche clara", sky: ["#060920", "#111742", "#27286a", "#4a3f92"], peaks: ["#3a3a86", "#20215a", "#0d0f30"], lake: ["#2a2b70", "#070920"], sun: "#e9ecff", sunAt: [1180, 210], stars: true },
  { id: "bruma", label: "Bruma", sky: ["#b9c8f2", "#d3d0f6", "#e9def6", "#f8eef3"], peaks: ["#c9c6ee", "#a3a2dc", "#6f72bd"], lake: ["#d9d8f6", "#8b90d2"], sun: "#ffffff", sunAt: [800, 300] },
];
const DOCKS = [
  { id: "flotante", label: "Dock flotante", hint: "Panel arriba, dock centrado" },
  { id: "barra", label: "Barra completa", hint: "Todo en una barra inferior" },
  { id: "lateral", label: "Dock lateral", hint: "Panel arriba, dock a la izquierda" },
];
const PERMISSIONS = [
  { id: "siempre", label: "Preguntar siempre" }, { id: "una-vez", label: "Preguntar una vez" },
  { id: "permitir", label: "Permitir todo" },
];
const CHANNELS = [{ id: "estable", label: "Estable" }, { id: "previa", label: "Vista previa" }];

// Los tamaños son datos ficticios de diseño, no especificaciones oficiales.
const CATEGORIES = [
  { id: "all", label: "Todas" }, { id: "office", label: "Ofimática" }, { id: "create", label: "Diseño y creación" },
  { id: "media", label: "Audio y vídeo" }, { id: "dev", label: "Desarrollo" }, { id: "util", label: "Utilidades" },
];
// Catálogo de la tienda. Nombres, descripciones y tamaños son datos ficticios de diseño.
const CATALOG = [
  { id: "wordcraft", name: "WordCraft", desc: "Documentos", cat: "office", icon: FileText, hue: "#4a86f5", size: 0.6, rec: true },
  { id: "gridcraft", name: "GridCraft", desc: "Hojas de cálculo", cat: "office", icon: Table2, hue: "#1fa971", size: 0.6, rec: true },
  { id: "deckcraft", name: "DeckCraft", desc: "Presentaciones", cat: "office", icon: Presentation, hue: "#e8763a", size: 0.6, rec: true },
  { id: "pdfcraft", name: "PdfCraft", desc: "Lector y editor de PDF", cat: "office", icon: FileDown, hue: "#e5565f", size: 0.3 },
  { id: "notecraft", name: "NoteCraft", desc: "Notas y tareas", cat: "office", icon: StickyNote, hue: "#d9a31f", size: 0.2 },
  { id: "mailcraft", name: "MailCraft", desc: "Correo y calendario", cat: "office", icon: Mail, hue: "#4a9be8", size: 0.4 },
  { id: "photocraft", name: "PhotoCraft", desc: "Retoque profesional de imágenes", cat: "create", icon: ImageIcon, hue: "#3aa0e8", size: 1.2, rec: true },
  { id: "vectorcraft", name: "VectorCraft", desc: "Gráficos vectoriales", cat: "create", icon: PenTool, hue: "#e2a02a", size: 0.9, rec: true },
  { id: "filmcraft", name: "FilmCraft", desc: "Edición de vídeo", cat: "create", icon: Film, hue: "#b46cf2", size: 1.5, rec: true },
  { id: "lightcraft", name: "LightCraft", desc: "Revelado fotográfico", cat: "create", icon: Aperture, hue: "#38b6c9", size: 0.8 },
  { id: "soundcraft", name: "SoundCraft", desc: "Edición de audio", cat: "media", icon: AudioLines, hue: "#d65ab0", size: 0.5 },
  { id: "playcraft", name: "PlayCraft", desc: "Música y vídeo", cat: "media", icon: Play, hue: "#7a6cf2", size: 0.3 },
  { id: "codecraft", name: "TarnLab", desc: "IDE completo con depurador para Tarn", cat: "dev", icon: Code, hue: "#2fa59f", size: 0.5 },
  { id: "packcraft", name: "PackCraft", desc: "Paquetes y dependencias", cat: "dev", icon: Box, hue: "#7f86b8", size: 0.2 },
  { id: "calccraft", name: "CalcCraft", desc: "Calculadora", cat: "util", icon: Calculator, hue: "#6b7bd6", size: 0.1 },
  { id: "zipcraft", name: "ZipCraft", desc: "Compresor de archivos", cat: "util", icon: Archive, hue: "#c9803a", size: 0.1 },
];
const WIFI_NETWORKS = [
  { ssid: "Hogar-Fibra", secured: true, bars: 4 }, { ssid: "Casa_5G", secured: true, bars: 3 }, { ssid: "Oficina Wi‑Fi", secured: true, bars: 3 },
  { ssid: "Café Montaña", secured: false, bars: 2 }, { ssid: "Invitados", secured: false, bars: 1 },
];

const MOBILE_DOCK = ["archivos", "navegador", "terminal", "ajustes"];
const SYSTEM_APPS = [
  { id: "archivos", name: "Archivos", desc: "Explorador de archivos", icon: Folder, hue: "#5b8df5" },
  { id: "navegador", name: "Navegador", desc: "Web", icon: Globe, hue: "#2bb3a3" },
  { id: "fotos", name: "Fotos", desc: "Visor y editor de imágenes", icon: Aperture, hue: "#f0883e" },
  { id: "codigo", name: "Código", desc: "Editor de código", icon: Code, hue: "#2fa59f" },
  { id: "terminal", name: "Terminal", desc: "Línea de comandos", icon: Terminal, hue: "#7d83a8" },
  { id: "notas", name: "Notas", desc: "Notas rápidas", icon: StickyNote, hue: "#e7b043" },
  { id: "calculadora", name: "Calculadora", desc: "Cálculos", icon: Calculator, hue: "#8a7df0" },
  { id: "monitor", name: "Monitor", desc: "Rendimiento del sistema", icon: Activity, hue: "#e5565f" },
  { id: "ajustes", name: "Ajustes", desc: "Configuración del sistema", icon: Settings, hue: "#9a7df0" },
];

const DEFAULTS = {
  lang: "es", region: "CO", keyboard: "latam", time: "24h",
  mode: "auto", accent: "indigo", wallpaper: "lago", transparency: 45, dock: "flotante",
  user: { name: "", username: "", avatar: "violeta", pwOk: false, autoLogin: false },
  wifiOn: true, network: null,
  apps: { wordcraft: true, gridcraft: true, deckcraft: true, photocraft: true, vectorcraft: true, filmcraft: true },
  updates: true, channel: "estable", telemetry: false, encryption: true, permissions: "siempre", isolation: true,
};
// Qué preferencias restablece «Omitir» en cada paso.
const STEP_KEYS = {
  1: ["lang", "region", "keyboard", "time"],
  2: ["mode", "accent", "wallpaper", "transparency", "dock"],
  4: ["wifiOn", "network"],
  5: ["apps"],
  6: ["updates", "channel", "telemetry", "encryption", "permissions", "isolation"],
};

/* ══════════════════════════════════════════════════════════════════
   2 · UTILIDADES
   ══════════════════════════════════════════════════════════════════ */

const byId = (list, id) => list.find((o) => o.id === id) ?? list[0];
const gb = (n) => `${n.toFixed(1)} GB`;
const localeOf = (p) => `${p.lang}-${p.region}`;
// Sin internet no se puede instalar nada: las apps elegidas solo cuentan con una red conectada.
const pickedApps = (p) => (p.network ? CATALOG.filter((a) => p.apps[a.id]) : []);
const totalGb = (p) => BASE_SYSTEM_GB + pickedApps(p).reduce((s, a) => s + a.size, 0);
const tint = (hue, pct = 18) => `color-mix(in srgb, ${hue} ${pct}%, transparent)`;

/** Tokens de tema. Se aplican como variables CSS sobre .cairn-root. */
function themeVars(p, dark) {
  const alpha = 0.94 - (p.transparency / 100) * 0.44; // 0.94 opaco → 0.50 translúcido
  const accent = byId(ACCENTS, p.accent).color;
  const shared = { "--accent": accent, "--accent-soft": tint(accent, dark ? 24 : 13) };
  return dark
    ? { ...shared,
        "--pop": `rgba(26, 28, 62, ${Math.max(0.5, alpha - 0.04)})`, "--hi": "rgba(255,255,255,.22)", "--surface": `rgba(22, 24, 54, ${alpha})`, "--side": `rgba(12, 14, 36, ${Math.min(0.5, alpha * 0.4)})`,
        "--menu": "rgba(30, 32, 66, 0.98)", "--text": "#eef0ff", "--muted": "rgba(228, 230, 255, 0.66)",
        "--card": "rgba(255, 255, 255, 0.06)", "--card-hover": "rgba(255, 255, 255, 0.11)",
        "--line": "rgba(255, 255, 255, 0.11)", "--line-strong": "rgba(255, 255, 255, 0.28)",
        "--edge": "rgba(255, 255, 255, 0.14)", "--track": "rgba(255, 255, 255, 0.13)", "--pill": "rgba(255, 255, 255, 0.16)",
        "--accent-text": `color-mix(in srgb, ${accent} 45%, white)` }
    : { ...shared,
        "--pop": `rgba(248, 248, 255, ${Math.max(0.5, alpha - 0.04)})`, "--hi": "rgba(255,255,255,.95)", "--surface": `rgba(250, 250, 255, ${alpha})`, "--side": `rgba(232, 232, 252, ${Math.min(0.6, alpha * 0.5)})`,
        "--menu": "rgba(255, 255, 255, 0.98)", "--text": "#1a1c3d", "--muted": "rgba(26, 28, 61, 0.68)",
        "--card": "rgba(255, 255, 255, 0.62)", "--card-hover": "rgba(255, 255, 255, 0.92)",
        "--line": "rgba(40, 44, 110, 0.12)", "--line-strong": "rgba(40, 44, 110, 0.3)",
        "--edge": "rgba(255, 255, 255, 0.7)", "--track": "rgba(40, 44, 110, 0.12)", "--pill": "#ffffff",
        "--accent-text": `color-mix(in srgb, ${accent} 82%, black)` };
}

/** Tema del visor: data-theme en <html> si existe; si no, prefers-color-scheme. */
function useSystemDark() {
  const read = () => {
    const t = document.documentElement.dataset.theme;
    if (t === "dark" || t === "light") return t === "dark";
    return window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? true;
  };
  const [dark, setDark] = useState(read);
  useEffect(() => {
    const update = () => setDark(read());
    const mq = window.matchMedia?.("(prefers-color-scheme: dark)");
    mq?.addEventListener?.("change", update);
    const obs = new MutationObserver(update);
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => { mq?.removeEventListener?.("change", update); obs.disconnect(); };
  }, []);
  return dark;
}

function useNow(ms = 10000) {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => { const t = setInterval(() => setNow(new Date()), ms); return () => clearInterval(t); }, [ms]);
  return now;
}
function fmtTime(now, p) {
  try { return new Intl.DateTimeFormat(localeOf(p), { hour: "numeric", minute: "2-digit", hour12: p.time === "12h" }).format(now); }
  catch { return now.toLocaleTimeString(); }
}
function fmtDate(now, p) {
  try { return new Intl.DateTimeFormat(localeOf(p), { weekday: "long", day: "numeric", month: "long" }).format(now); }
  catch { return now.toLocaleDateString(); }
}

/* ══════════════════════════════════════════════════════════════════
   3 · MARCA Y WALLPAPER (SVG)
   ══════════════════════════════════════════════════════════════════ */

function SvgInline({ html, size, label }) {
  return <span role="img" aria-label={label} className="inline-block flex-none" style={{ width: size, height: size, lineHeight: 0 }} dangerouslySetInnerHTML={{ __html: html }} />;
}
/** Símbolo: tres losas apiladas que forman una montaña, con la luz en la cima. Colores de marca fijos. */
function CairnMark({ size = 32 }) {
  const id = "m" + useId().replace(/\W/g, "");
  return <SvgInline html={markSvg(id, "100%")} size={size} label="Cairn" />;
}
/** Icono de aplicación (cuadrado redondeado). */
function CairnIcon({ size = 64 }) {
  const id = "i" + useId().replace(/\W/g, "");
  return <SvgInline html={iconSvg(id, "100%")} size={size} label="Cairn" />;
}
function CairnLogo({ size = 30, wordmark = true }) {
  return (
    <span className="inline-flex items-center gap-2.5">
      <CairnMark size={size} />
      {wordmark && <span className="font-display font-bold text-[15px] inline-flex items-baseline gap-1.5" style={{ letterSpacing: "0.22em" }}>CAIRN<span className="muted text-[9.5px] font-semibold" style={{ letterSpacing: "0.16em" }}>OS</span></span>}
    </span>
  );
}

// Crestas poligonales generadas con una semilla fija (mismo paisaje en cada carga).
function ridge(seed, horizon, amp, n) {
  let s = seed;
  const r = () => (s = (s * 16807) % 2147483647) / 2147483647;
  const step = 1600 / n;
  let d = `M0 ${horizon}`;
  for (let i = 0; i <= n; i++) {
    const peak = i % 2 ? 0.55 + 0.45 * r() : 0.12 + 0.3 * r();
    d += ` L${Math.round(i * step + (i && i < n ? (r() - 0.5) * step * 0.4 : 0))} ${Math.round(horizon - amp * peak)}`;
  }
  return `${d} L1600 ${horizon} Z`;
}
const HORIZON = 560;
const RIDGES = [ridge(11, HORIZON, 300, 9), ridge(47, HORIZON, 210, 12), ridge(83, HORIZON, 120, 15)];
const STARS = (() => { let s = 5; const r = () => (s = (s * 16807) % 2147483647) / 2147483647; return Array.from({ length: 70 }, () => [r() * 1600, r() * 420, 0.6 + r() * 1.4, 0.3 + r() * 0.7]); })();

function Wallpaper({ id, className = "", portrait = false }) {
  const w = byId(WALLPAPERS, id);
  const vb = portrait ? `${Math.max(0, Math.min(1170, w.sunAt[0] - 215))} 0 430 900` : "0 0 1600 900";
  const u = useId().replace(/:/g, "");
  const Peaks = () => RIDGES.map((d, i) => <path key={i} d={d} fill={w.peaks[i]} />);
  return (
    <svg className={className} viewBox={vb} preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <defs>
        <linearGradient id={`s${u}`} x1="0" y1="0" x2="0" y2="1">
          {w.sky.map((c, i) => <stop key={i} offset={i / (w.sky.length - 1)} stopColor={c} />)}
        </linearGradient>
        <linearGradient id={`l${u}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor={w.lake[0]} /><stop offset="1" stopColor={w.lake[1]} />
        </linearGradient>
        <radialGradient id={`g${u}`}>
          <stop offset="0" stopColor={w.sun} stopOpacity=".9" /><stop offset=".25" stopColor={w.sun} stopOpacity=".35" /><stop offset="1" stopColor={w.sun} stopOpacity="0" />
        </radialGradient>
        <linearGradient id={`f${u}`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#fff" stopOpacity=".5" /><stop offset="1" stopColor="#fff" stopOpacity="0" />
        </linearGradient>
        <mask id={`k${u}`}><rect x="0" y={HORIZON} width="1600" height="340" fill={`url(#f${u})`} /></mask>
      </defs>
      <rect width="1600" height={HORIZON} fill={`url(#s${u})`} />
      {w.stars && STARS.map(([x, y, r, o], i) => <circle key={i} cx={x} cy={y} r={r} fill="#fff" opacity={o} />)}
      <circle cx={w.sunAt[0]} cy={w.sunAt[1]} r="260" fill={`url(#g${u})`} />
      <circle cx={w.sunAt[0]} cy={w.sunAt[1]} r="34" fill={w.sun} opacity=".95" />
      <Peaks />
      <rect y={HORIZON} width="1600" height="340" fill={`url(#l${u})`} />
      <g mask={`url(#k${u})`} transform={`translate(0 ${HORIZON * 2}) scale(1 -1)`}>
        <circle cx={w.sunAt[0]} cy={w.sunAt[1]} r="34" fill={w.sun} />
        <Peaks />
      </g>
      {[600, 640, 700, 780].map((y, i) => <rect key={y} x={220 + i * 130} y={y} width={520 - i * 70} height="2" rx="1" fill="#fff" opacity={0.16 - i * 0.03} />)}
      <rect y={HORIZON - 1} width="1600" height="2" fill="#fff" opacity=".18" />
    </svg>
  );
}

/* ══════════════════════════════════════════════════════════════════
   4 · CONTROLES REUTILIZABLES
   ══════════════════════════════════════════════════════════════════ */

function Toggle({ id, checked, onChange, disabled, label }) {
  return (
    <button id={id} type="button" role="switch" aria-checked={checked} aria-label={label} disabled={disabled} className="toggle" onClick={() => onChange(!checked)}>
      <motion.span layout transition={{ type: "spring", stiffness: 600, damping: 34 }} className="knob" />
    </button>
  );
}

function Segmented({ id, label, value, options, onChange, disabled, dense }) {
  return (
    <div role="radiogroup" aria-label={label} className={`segmented ${disabled ? "is-disabled" : ""} ${dense ? "dense" : ""}`}>
      {options.map((o) => (
        <button key={o.id} id={`${id}-${o.id}`} type="button" role="radio" aria-checked={value === o.id} disabled={disabled} onClick={() => onChange(o.id)}>
          {value === o.id && <motion.i layoutId={`pill-${id}`} className="pill" transition={{ type: "spring", stiffness: 500, damping: 36 }} />}
          <span>{o.icon && <o.icon size={15} />}{o.label}</span>
        </button>
      ))}
    </div>
  );
}

function Select({ id, label, icon: Icon, value, options, onChange }) {
  const [open, setOpen] = useState(false);
  const ref = useRef(null);
  useEffect(() => {
    if (!open) return;
    const out = (e) => { if (!ref.current?.contains(e.target)) setOpen(false); };
    const esc = (e) => e.key === "Escape" && setOpen(false);
    document.addEventListener("pointerdown", out);
    document.addEventListener("keydown", esc);
    return () => { document.removeEventListener("pointerdown", out); document.removeEventListener("keydown", esc); };
  }, [open]);
  return (
    <div ref={ref} className="relative">
      <span id={`${id}-label`} className="field-label">{label}</span>
      <button id={id} type="button" className="field" aria-haspopup="listbox" aria-expanded={open} aria-labelledby={`${id}-label ${id}`} onClick={() => setOpen((v) => !v)}>
        <Icon size={17} className="accent-text" />
        <span className="flex-1 text-left font-medium truncate">{byId(options, value).label}</span>
        <ChevronDown size={16} className="muted transition-transform" style={{ transform: open ? "rotate(180deg)" : "none" }} />
      </button>
      <AnimatePresence>
        {open && (
          <motion.ul role="listbox" aria-labelledby={`${id}-label`} className="menu scroll-y absolute left-0 right-0 top-full mt-1.5 z-30 max-h-56"
            initial={{ opacity: 0, y: -6, scale: 0.98 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, y: -4 }} transition={{ duration: 0.14 }}>
            {options.map((o) => (
              <li key={o.id}>
                <button type="button" role="option" aria-selected={o.id === value} className="menu-item" onClick={() => { onChange(o.id); setOpen(false); }}>
                  <span className="flex-1">{o.label}</span>
                  {o.id === value && <Check size={15} />}
                </button>
              </li>
            ))}
          </motion.ul>
        )}
      </AnimatePresence>
    </div>
  );
}

function AppTile({ app, size = 38 }) {
  return (
    <span className="tile" style={{ width: size, height: size, background: tint(app.hue, 20), color: app.hue }}>
      <app.icon size={Math.round(size * 0.5)} strokeWidth={2.1} />
    </span>
  );
}

function Group({ title, hint, children }) {
  return (
    <section className="flex flex-col gap-2.5">
      <div className="flex items-baseline justify-between gap-3">
        <h3 className="text-[13px] font-semibold">{title}</h3>
        {hint && <span className="muted text-[12px] num">{hint}</span>}
      </div>
      {children}
    </section>
  );
}

/* ══════════════════════════════════════════════════════════════════
   5 · PASOS
   ══════════════════════════════════════════════════════════════════ */

function StepWelcome({ next }) {
  return (
    <div className="h-full flex flex-col items-center justify-center text-center gap-5 py-6">
      <motion.div initial={{ scale: 0.8, opacity: 0.4 }} animate={{ scale: 1, opacity: 1 }} transition={{ type: "spring", stiffness: 220, damping: 18 }}
        className="card grid place-items-center" style={{ width: 104, height: 104, borderRadius: 30 }}>
        <CairnMark size={62} />
      </motion.div>
      <div>
        <h1 className="font-display font-bold text-[34px] @md:text-[44px] leading-[1.05]">Bienvenido a Cairn</h1>
        <p className="font-display accent-text text-[19px] @md:text-[22px] font-semibold mt-2">Tu sistema. Tus reglas.</p>
      </div>
      <p className="muted max-w-[52ch] text-[15px]">
        Cairn es un sistema operativo experimental construido desde cero sobre un microkernel escrito en Tarn,
        con seguridad de memoria desde la base. En unos minutos tendrás un escritorio hecho a tu medida.
      </p>
      <div className="flex flex-wrap justify-center gap-2">
        <span className="chip"><Box size={14} className="accent-text" />Microkernel en Tarn</span>
        <span className="chip"><ShieldCheck size={14} className="accent-text" />Memoria segura</span>
        <span className="chip"><Palette size={14} className="accent-text" />A tu manera</span>
      </div>
      <button id="btn-comenzar" type="button" className="btn btn-primary btn-lg mt-2" onClick={next}>Comenzar<ArrowRight size={18} /></button>
    </div>
  );
}

function StepLanguage({ p, set }) {
  const now = useNow();
  return (
    <div className="flex flex-col gap-5">
      <div className="grid grid-cols-1 @sm:grid-cols-2 gap-x-5 gap-y-4">
        <Select id="sel-idioma" label="Idioma del sistema" icon={Languages} value={p.lang} options={LANGS} onChange={(v) => set("lang", v)} />
        <Select id="sel-region" label="Región" icon={MapPin} value={p.region} options={REGIONS} onChange={(v) => set("region", v)} />
        <Select id="sel-teclado" label="Distribución de teclado" icon={Keyboard} value={p.keyboard} options={KEYBOARDS} onChange={(v) => set("keyboard", v)} />
        <div>
          <span className="field-label">Formato horario</span>
          <Segmented id="seg-hora" label="Formato horario" value={p.time} options={TIME_FORMATS} onChange={(v) => set("time", v)} />
        </div>
      </div>
      <div className="card p-4 flex items-center gap-4">
        <span className="tile" style={{ width: 44, height: 44, background: "var(--accent-soft)", color: "var(--accent-text)" }}><Clock size={21} /></span>
        <div className="min-w-0">
          <p className="muted text-[12px] font-semibold">Así verás la fecha y la hora</p>
          <p className="font-display font-semibold text-[19px] num first-letter:uppercase">{fmtDate(now, p)} · {fmtTime(now, p)}</p>
        </div>
      </div>
      <p className="muted text-[12.5px]">La muestra usa el idioma y la región elegidos. El resto del prototipo se mantiene en español.</p>
    </div>
  );
}

function DockGlyph({ kind }) {
  const bar = { background: "currentColor", borderRadius: 2, position: "absolute", opacity: 0.85 };
  return (
    <span className="relative block rounded-md" style={{ width: 54, height: 36, border: "1.5px solid currentColor", opacity: 0.9 }}>
      {kind !== "barra" && <i style={{ ...bar, left: 3, right: 3, top: 3, height: 3, opacity: 0.45 }} />}
      {kind === "flotante" && <i style={{ ...bar, left: 14, right: 14, bottom: 4, height: 5 }} />}
      {kind === "barra" && <i style={{ ...bar, left: 0, right: 0, bottom: 0, height: 7, borderRadius: 0 }} />}
      {kind === "lateral" && <i style={{ ...bar, left: 4, top: 10, bottom: 5, width: 5 }} />}
    </span>
  );
}

/** Vista previa reducida del escritorio. Refleja modo, acento, fondo, transparencia y dock. */
function MiniDesktop({ p }) {
  const dots = ["#4a86f5", "#1fa971", "#e8763a", "#b46cf2", "#d65ab0"];
  const Dots = ({ vertical }) => <span className={`flex ${vertical ? "flex-col" : ""} gap-[5px]`}>{dots.map((c) => <i key={c} className="block rounded-[4px]" style={{ width: 11, height: 11, background: c }} />)}</span>;
  return (
    <div className="relative w-full overflow-hidden rounded-2xl hairline border" style={{ aspectRatio: "16 / 10", boxShadow: "0 22px 44px -24px rgba(8,10,40,.6)" }}>
      <Wallpaper id={p.wallpaper} className="absolute inset-0 w-full h-full" />
      {p.dock !== "barra" && (
        <div className="glass absolute top-0 inset-x-0 h-[15px] flex items-center justify-between px-2" style={{ borderWidth: 0 }}>
          <CairnMark size={9} /><i className="block rounded-full" style={{ width: 22, height: 3, background: "var(--muted)" }} />
        </div>
      )}
      <motion.div layout className="glass absolute rounded-xl p-2.5 flex flex-col gap-1.5" style={{ left: "24%", right: "18%", top: "24%", bottom: "30%" }}>
        <span className="flex gap-1"><i className="block w-[6px] h-[6px] rounded-full" style={{ background: "var(--line-strong)" }} /><i className="block w-[6px] h-[6px] rounded-full" style={{ background: "var(--line-strong)" }} /></span>
        <i className="block h-[6px] w-2/5 rounded-full" style={{ background: "var(--text)", opacity: 0.85 }} />
        <i className="block h-[4px] w-4/5 rounded-full" style={{ background: "var(--muted)", opacity: 0.6 }} />
        <i className="block h-[4px] w-3/5 rounded-full" style={{ background: "var(--muted)", opacity: 0.6 }} />
        <i className="block mt-auto self-end rounded-md" style={{ width: 44, height: 13, background: "var(--accent)" }} />
      </motion.div>
      {p.dock === "flotante" && <div className="glass absolute bottom-2 left-1/2 -translate-x-1/2 rounded-[9px] px-2 py-[5px]"><Dots /></div>}
      {p.dock === "barra" && <div className="glass absolute bottom-0 inset-x-0 h-[21px] flex items-center justify-between px-2" style={{ borderWidth: 0 }}><CairnMark size={10} /><Dots /><i className="block rounded-full" style={{ width: 18, height: 3, background: "var(--muted)" }} /></div>}
      {p.dock === "lateral" && <div className="glass absolute left-2 top-1/2 -translate-y-1/2 rounded-[9px] px-[5px] py-2"><Dots vertical /></div>}
    </div>
  );
}

function StepAppearance({ p, set }) {
  return (
    <div className="grid grid-cols-1 @lg:grid-cols-[minmax(0,1fr)_minmax(0,0.92fr)] gap-6">
      <div className="flex flex-col gap-5 order-2 @lg:order-1">
        <Group title="Modo">
          <div><Segmented id="seg-modo" label="Modo" value={p.mode} options={MODES} onChange={(v) => set("mode", v)} /></div>
        </Group>
        <Group title="Color de acento" hint={byId(ACCENTS, p.accent).label}>
          <div role="radiogroup" aria-label="Color de acento" className="flex flex-wrap gap-2.5">
            {ACCENTS.map((a) => (
              <button key={a.id} id={`acento-${a.id}`} type="button" role="radio" aria-checked={p.accent === a.id} aria-label={a.label} title={a.label} onClick={() => set("accent", a.id)}
                className="grid place-items-center rounded-full transition-transform hover:scale-110"
                style={{ width: 36, height: 36, background: a.color, color: "#fff", boxShadow: p.accent === a.id ? `0 0 0 3px var(--surface), 0 0 0 5px ${a.color}` : "0 1px 0 rgba(255,255,255,.3) inset" }}>
                {p.accent === a.id && <Check size={17} strokeWidth={3} />}
              </button>
            ))}
          </div>
        </Group>
        <Group title="Fondo de escritorio" hint={byId(WALLPAPERS, p.wallpaper).label}>
          <div role="radiogroup" aria-label="Fondo de escritorio" className="grid grid-cols-4 gap-2.5">
            {WALLPAPERS.map((w) => (
              <button key={w.id} id={`fondo-${w.id}`} type="button" role="radio" aria-checked={p.wallpaper === w.id} aria-label={w.label} title={w.label} onClick={() => set("wallpaper", w.id)}
                className="relative overflow-hidden rounded-xl transition-transform hover:-translate-y-0.5"
                style={{ aspectRatio: "16 / 10", boxShadow: p.wallpaper === w.id ? "0 0 0 2px var(--surface), 0 0 0 4px var(--accent)" : "0 0 0 1px var(--line)" }}>
                <Wallpaper id={w.id} className="absolute inset-0 w-full h-full" />
              </button>
            ))}
          </div>
        </Group>
        <Group title="Transparencia de ventanas" hint={`${p.transparency} %`}>
          <input id="rng-transparencia" type="range" min="0" max="100" step="5" value={p.transparency} aria-label="Transparencia de ventanas"
            className="slider" style={{ "--fill": `${p.transparency}%` }} onChange={(e) => set("transparency", Number(e.target.value))} />
        </Group>
        <Group title="Panel y dock">
          <div role="radiogroup" aria-label="Estilo del panel y dock" className="grid grid-cols-3 gap-2.5">
            {DOCKS.map((d) => (
              <button key={d.id} id={`dock-${d.id}`} type="button" role="radio" aria-checked={p.dock === d.id} onClick={() => set("dock", d.id)}
                className={`card p-3 flex flex-col items-center gap-2 text-center ${p.dock === d.id ? "is-on" : ""}`} style={{ textAlign: "center" }}>
                <span className={p.dock === d.id ? "accent-text" : "muted"}><DockGlyph kind={d.id} /></span>
                <span className="text-[12.5px] font-semibold leading-tight">{d.label}</span>
              </button>
            ))}
          </div>
          <p className="muted text-[12px]">{byId(DOCKS, p.dock).hint}. En móvil, Cairn usa siempre el dock flotante.</p>
        </Group>
      </div>
      <div className="order-1 @lg:order-2 @lg:sticky @lg:top-0 self-start w-full flex flex-col gap-2.5">
        <h3 className="text-[13px] font-semibold">Vista previa</h3>
        <MiniDesktop p={p} />
        <p className="muted text-[12px]">{byId(MODES, p.mode).label} · {byId(ACCENTS, p.accent).label} · {byId(WALLPAPERS, p.wallpaper).label}</p>
      </div>
    </div>
  );
}

function SettingRow({ icon: Icon, title, desc, control, children, off }) {
  return (
    <div className="card p-4">
      <div className="flex items-center gap-3.5">
        <span className="tile" style={{ width: 40, height: 40, background: off ? "var(--track)" : "var(--accent-soft)", color: off ? "var(--muted)" : "var(--accent-text)", transition: "all .18s" }}><Icon size={19} /></span>
        <div className="flex-1 min-w-0">
          <p className="font-semibold leading-tight">{title}</p>
          <p className="muted text-[12.5px] mt-0.5">{desc}</p>
        </div>
        {control}
      </div>
      {children && <div className="mt-3 pl-0 @sm:pl-[54px]">{children}</div>}
    </div>
  );
}

function StepPrivacy({ p, set }) {
  return (
    <div className="flex flex-col gap-3">
      <SettingRow icon={RefreshCw} title="Actualizaciones automáticas" desc="Instala mejoras y correcciones en segundo plano." off={!p.updates}
        control={<Toggle id="tg-actualizaciones" label="Actualizaciones automáticas" checked={p.updates} onChange={(v) => set("updates", v)} />}>
        <div className="flex flex-wrap items-center gap-3">
          <span className="muted text-[12.5px] font-semibold">Canal</span>
          <Segmented id="seg-canal" label="Canal de actualizaciones" value={p.channel} options={CHANNELS} onChange={(v) => set("channel", v)} disabled={!p.updates} />
        </div>
      </SettingRow>
      <SettingRow icon={Activity} title="Telemetría opcional" desc="Desactivada por defecto. Cairn no envía datos de uso sin tu permiso." off={!p.telemetry}
        control={<Toggle id="tg-telemetria" label="Telemetría opcional" checked={p.telemetry} onChange={(v) => set("telemetry", v)} />} />
      <SettingRow icon={Lock} title="Cifrado de almacenamiento" desc="Protege tus archivos si alguien accede al disco." off={!p.encryption}
        control={<Toggle id="tg-cifrado" label="Cifrado de almacenamiento" checked={p.encryption} onChange={(v) => set("encryption", v)} />} />
      <SettingRow icon={KeyRound} title="Permisos de aplicaciones" desc="Cómo piden acceso a archivos, cámara, micrófono y red.">
        <Segmented id="seg-permisos" label="Permisos de aplicaciones" value={p.permissions} options={PERMISSIONS} onChange={(v) => set("permissions", v)} />
      </SettingRow>
      <SettingRow icon={ShieldCheck} title="Protección de ejecución y aislamiento" desc="Cada aplicación se ejecuta en su propio espacio aislado." off={!p.isolation}
        control={<Toggle id="tg-aislamiento" label="Protección de ejecución y aislamiento" checked={p.isolation} onChange={(v) => set("isolation", v)} />} />
      <p className="muted text-[12px]">Representación de interfaz: este prototipo no aplica mecanismos de seguridad reales.</p>
    </div>
  );
}

/* ── Cuenta, red y tienda ───────────────────────────────────────── */

const RESERVED = ["root", "admin", "administrador", "cairn", "system", "sistema"];
const slug = (s) => (norm(s).trim().split(/\s+/)[0] ?? "").replace(/[^a-z0-9]/g, "");
const userError = (u) => {
  if (!u.username) return "";
  if (!/^[a-z][a-z0-9._-]{2,23}$/.test(u.username)) return "Usa de 3 a 24 caracteres: minúsculas, números, punto, guion o guion bajo, empezando por una letra.";
  if (RESERVED.includes(u.username)) return "Ese nombre de usuario está reservado.";
  return "";
};
const validUser = (u) => u.name.trim().length >= 2 && Boolean(u.username) && !userError(u) && u.pwOk;
const pwScore = (pw) => (pw.length < 8 ? 0 : 1 + (pw.length >= 12) + (/[a-z]/.test(pw) && /[A-Z]/.test(pw)) + (/\d/.test(pw) && /[^A-Za-z0-9]/.test(pw)));
const PW_LABEL = ["Demasiado corta", "Débil", "Aceptable", "Buena", "Fuerte"];
const PW_COLOR = ["#d63a45", "#e08a2b", "#c9a21c", "#1fa971", "#1fa971"];

function Avatar({ user, size = 64 }) {
  const c = byId(ACCENTS, user.avatar).color;
  const ini = user.name.trim().split(/\s+/).slice(0, 2).map((w) => w[0]?.toUpperCase() ?? "").join("") || "?";
  return (
    <span className="grid place-items-center rounded-full font-display font-bold flex-none" aria-hidden="true"
      style={{ width: size, height: size, fontSize: size * 0.38, color: "#fff", background: `linear-gradient(150deg, color-mix(in srgb, ${c} 60%, white), ${c})`, boxShadow: `0 1px 0 rgba(255,255,255,.5) inset, 0 10px 20px -10px ${c}` }}>{ini}</span>
  );
}

function TextField({ id, label, icon: Icon, value, onChange, type = "text", placeholder, right, error, hint, autoComplete, onEnter }) {
  return (
    <div>
      <label htmlFor={id} className="field-label">{label}</label>
      <div className="field" style={error ? { borderColor: "#d63a45" } : undefined}>
        {Icon && <Icon size={17} className="accent-text" />}
        <input id={id} type={type} value={value} placeholder={placeholder} autoComplete={autoComplete} spellCheck={false} aria-invalid={Boolean(error)}
          onChange={(e) => onChange(e.target.value)} onKeyDown={onEnter ? (e) => e.key === "Enter" && onEnter() : undefined}
          className="flex-1 min-w-0 bg-transparent outline-none font-medium placeholder:opacity-50" style={{ color: "var(--text)" }} />
        {right}
      </div>
      {(error || hint) && <p className="text-[12px] mt-1.5" style={{ color: error ? "#d63a45" : "var(--muted)" }}>{error || hint}</p>}
    </div>
  );
}
function EyeButton({ show, setShow }) {
  return <button type="button" className="icon-btn !w-8 !h-8" aria-label={show ? "Ocultar contraseña" : "Mostrar contraseña"} aria-pressed={show} onClick={() => setShow(!show)}>{show ? <EyeOff size={16} /> : <Eye size={16} />}</button>;
}

function StepUser({ p, set }) {
  const u = p.user;
  const setU = (patch) => set("user", { ...u, ...patch });
  const [pw, setPw] = useState("");
  const [pw2, setPw2] = useState("");
  const [show, setShow] = useState(false);
  const [editing, setEditing] = useState(!u.pwOk);
  const onName = (v) => setU({ name: v, ...(u.username === slug(u.name) ? { username: slug(v) } : {}) });
  const onPw = (a, b) => { setPw(a); setPw2(b); setU({ pwOk: a.length >= 8 && a === b }); };
  const score = pwScore(pw);
  const missing = [u.name.trim().length < 2 && "tu nombre", (!u.username || userError(u)) && "un usuario válido", !u.pwOk && "una contraseña"].filter(Boolean);
  return (
    <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_230px] gap-6">
      <div className="flex flex-col gap-4 order-2 lg:order-1">
        <TextField id="inp-nombre" label="Nombre" icon={User} value={u.name} onChange={onName} placeholder="Cómo quieres que te llamemos" autoComplete="name" />
        <TextField id="inp-usuario" label="Nombre de usuario" icon={KeyRound} value={u.username} onChange={(v) => setU({ username: v.toLowerCase().replace(/\s/g, "") })} placeholder="usuario" autoComplete="username" error={userError(u)} hint="Con él iniciarás sesión." />
        {editing ? (
          <div className="flex flex-col gap-3">
            <TextField id="inp-clave" label="Contraseña" icon={Lock} type={show ? "text" : "password"} value={pw} onChange={(v) => onPw(v, pw2)} placeholder="Mínimo 8 caracteres" autoComplete="new-password" right={<EyeButton show={show} setShow={setShow} />} />
            {pw.length > 0 && (
              <div className="flex items-center gap-3" aria-live="polite">
                <span className="flex gap-1 flex-1">{[0, 1, 2, 3].map((i) => <i key={i} className="block h-1.5 flex-1 rounded-full" style={{ background: i < score ? PW_COLOR[score] : "var(--track)" }} />)}</span>
                <span className="text-[12px] font-semibold" style={{ color: PW_COLOR[score] }}>{PW_LABEL[score]}</span>
              </div>
            )}
            <TextField id="inp-clave2" label="Repetir contraseña" icon={Lock} type={show ? "text" : "password"} value={pw2} onChange={(v) => onPw(pw, v)} placeholder="Escríbela de nuevo" autoComplete="new-password" error={pw2 && pw !== pw2 ? "Las contraseñas no coinciden." : ""} />
          </div>
        ) : (
          <div className="card p-3.5 flex items-center gap-3">
            <span className="tile" style={{ width: 36, height: 36, background: "var(--accent-soft)", color: "var(--accent-text)" }}><Check size={18} /></span>
            <span className="flex-1 font-semibold">Contraseña definida</span>
            <button id="btn-cambiar-clave" type="button" className="btn btn-soft !h-9 !text-[13px]" onClick={() => { setEditing(true); onPw("", ""); }}>Cambiar</button>
          </div>
        )}
        <SettingRow icon={LogIn} title="Iniciar sesión automáticamente" desc="Entra sin pedir la contraseña en este equipo." off={!u.autoLogin}
          control={<Toggle id="tg-autologin" label="Iniciar sesión automáticamente" checked={u.autoLogin} onChange={(v) => setU({ autoLogin: v })} />} />
        {missing.length > 0 && <p className="muted text-[12.5px]">Para continuar falta: {missing.join(", ")}.</p>}
        <p className="muted text-[12px]">Representación de interfaz: la contraseña no se guarda ni se usa en ningún sistema real.</p>
      </div>
      <div className="card p-5 flex flex-row lg:flex-col items-center gap-4 text-left lg:text-center self-start order-1 lg:order-2">
        <Avatar user={u} size={84} />
        <div className="min-w-0 flex-1 lg:flex-none lg:w-full">
          <p className="font-display font-bold text-[19px] leading-tight truncate">{u.name.trim() || "Tu nombre"}</p>
          <p className="muted text-[13px] truncate">@{u.username || "usuario"}</p>
          <span className="chip mt-2"><ShieldCheck size={13} className="accent-text" />Administrador</span>
          <div role="radiogroup" aria-label="Color del avatar" className="flex flex-wrap lg:justify-center gap-2 mt-3">
            {ACCENTS.map((a) => (
              <button key={a.id} id={`avatar-${a.id}`} type="button" role="radio" aria-checked={u.avatar === a.id} aria-label={a.label} title={a.label} onClick={() => setU({ avatar: a.id })}
                className="grid place-items-center rounded-full" style={{ width: 24, height: 24, background: a.color, color: "#fff", boxShadow: u.avatar === a.id ? `0 0 0 2px var(--card), 0 0 0 4px ${a.color}` : "none" }}>
                {u.avatar === a.id && <Check size={12} strokeWidth={3} />}
              </button>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}

function Signal({ bars }) {
  return <span className="flex items-end gap-[2px] flex-none" role="img" aria-label={`Señal ${bars} de 4`}>{[1, 2, 3, 4].map((i) => <i key={i} className="block w-[3px] rounded-sm" style={{ height: 3 + i * 3, background: i <= bars ? "var(--text)" : "var(--line-strong)" }} />)}</span>;
}

function StepWifi({ p, set }) {
  const [asking, setAsking] = useState(null);
  const [pw, setPw] = useState("");
  const [show, setShow] = useState(false);
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(null);
  const timer = useRef();
  useEffect(() => () => clearTimeout(timer.current), []);
  const join = (ssid) => {
    setBusy(ssid); setAsking(null); setErr("");
    timer.current = setTimeout(() => { set("network", ssid); setBusy(null); setPw(""); }, 1200);
  };
  const pick = (n) => {
    if (busy || p.network === n.ssid) return;
    if (n.secured) { setAsking(asking === n.ssid ? null : n.ssid); setPw(""); setErr(""); } else join(n.ssid);
  };
  const submit = () => (pw.length < 8 ? setErr("La contraseña debe tener al menos 8 caracteres.") : join(asking));
  const toggleWifi = (v) => { set("wifiOn", v); if (!v) { set("network", null); setAsking(null); } };
  const list = [...WIFI_NETWORKS].sort((a, b) => (b.ssid === p.network) - (a.ssid === p.network) || b.bars - a.bars);
  return (
    <div className="flex flex-col gap-3.5">
      <div className="card p-4 flex items-center gap-3.5" style={p.network ? { background: "var(--accent-soft)", borderColor: "var(--accent)" } : undefined} aria-live="polite">
        <span className="tile" style={{ width: 40, height: 40, background: p.network ? "var(--accent)" : "var(--track)", color: p.network ? "#fff" : "var(--muted)" }}>{p.network ? <Wifi size={19} /> : <WifiOff size={19} />}</span>
        <div className="min-w-0 flex-1">
          <p className="font-semibold leading-tight">{p.network ? `Conectado a ${p.network}` : "Sin conexión a internet"}</p>
          <p className="muted text-[12.5px]">{p.network ? "La tienda de aplicaciones está disponible." : "Sin red no se mostrarán aplicaciones en la tienda."}</p>
        </div>
      </div>
      <SettingRow icon={Wifi} title="Wi‑Fi" desc={p.wifiOn ? "Buscando redes cercanas." : "Desactivado."} off={!p.wifiOn}
        control={<Toggle id="tg-wifi" label="Wi‑Fi" checked={p.wifiOn} onChange={toggleWifi} />} />
      {p.wifiOn && (
        <ul className="card divide-y overflow-hidden" style={{ borderColor: "var(--line)" }} aria-label="Redes disponibles">
          {list.map((n) => {
            const on = p.network === n.ssid, loading = busy === n.ssid, open = asking === n.ssid;
            return (
              <li key={n.ssid} style={{ borderColor: "var(--line)" }}>
                <div className="flex items-center gap-3 px-4 py-3">
                  <button id={`red-${slug(n.ssid)}`} type="button" aria-expanded={n.secured ? open : undefined} onClick={() => pick(n)} className="flex-1 min-w-0 flex items-center gap-3 text-left">
                    <Signal bars={n.bars} />
                    <span className="flex-1 min-w-0 font-semibold truncate">{n.ssid}</span>
                    {n.secured && <Lock size={14} className="muted flex-none" aria-label="Red protegida" />}
                    {loading && <span className="spin" role="status" aria-label="Conectando" />}
                    {on && <span className="inline-flex items-center gap-1.5 text-[12.5px] font-semibold accent-text"><Check size={15} strokeWidth={3} />Conectada</span>}
                  </button>
                  {on && <button type="button" className="btn btn-soft !h-8 !px-3 !text-[12.5px]" onClick={() => set("network", null)}>Desconectar</button>}
                </div>
                {open && (
                  <div className="px-4 pb-4 flex flex-col gap-3">
                    <TextField id="inp-clave-wifi" label={`Contraseña de ${n.ssid}`} icon={Lock} type={show ? "text" : "password"} value={pw} onChange={(v) => { setPw(v); setErr(""); }} placeholder="Contraseña de la red" error={err} onEnter={submit} right={<EyeButton show={show} setShow={setShow} />} />
                    <div className="flex gap-2 justify-end">
                      <button type="button" className="btn btn-ghost !h-9" onClick={() => setAsking(null)}>Cancelar</button>
                      <button id="btn-conectar-wifi" type="button" className="btn btn-primary !h-9 !text-[13px]" onClick={submit}>Conectar</button>
                    </div>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      <p className="muted text-[12px]">Representación de interfaz: no se abre ninguna conexión real. Cualquier contraseña de 8 o más caracteres conecta la red.</p>
    </div>
  );
}

function StepStore({ p, set, goTo }) {
  const online = Boolean(p.network);
  const [loading, setLoading] = useState(online);
  const [q, setQ] = useState("");
  const [cat, setCat] = useState("all");
  const [sort, setSort] = useState("rec");
  const [show, setShow] = useState("all");
  useEffect(() => {
    if (!online) return undefined;
    setLoading(true);
    const t = setTimeout(() => setLoading(false), 650);
    return () => clearTimeout(t);
  }, [online]);

  if (!online) {
    return (
      <div className="card p-8 flex flex-col items-center text-center gap-3">
        <span className="tile" style={{ width: 64, height: 64, borderRadius: 20, background: "var(--track)", color: "var(--muted)" }}><WifiOff size={28} /></span>
        <h3 className="font-display font-bold text-[20px]">Sin conexión a internet</h3>
        <p className="muted max-w-[44ch] text-[13.5px]">La tienda necesita internet para mostrar aplicaciones. Conéctate a una red, o sigue adelante y instálalas más tarde desde Cairn.</p>
        <button id="btn-ir-wifi" type="button" className="btn btn-primary mt-1" onClick={() => goTo(IX.wifi)}><Wifi size={16} />Conectarse a una red</button>
      </div>
    );
  }
  const sel = p.apps;
  const picked = CATALOG.filter((a) => sel[a.id]);
  const pickedGb = picked.reduce((s, a) => s + a.size, 0);
  const nq = norm(q.trim());
  const sorters = { rec: (a, b) => Number(Boolean(b.rec)) - Number(Boolean(a.rec)), name: (a, b) => a.name.localeCompare(b.name), size: (a, b) => a.size - b.size };
  const list = CATALOG.filter((a) => (cat === "all" || a.cat === cat) && (show === "all" || sel[a.id]) && (!nq || norm(`${a.name} ${a.desc}`).includes(nq))).sort(sorters[sort]);
  const allSel = list.length > 0 && list.every((a) => sel[a.id]);
  const bulk = () => set("apps", { ...sel, ...Object.fromEntries(list.map((a) => [a.id, !allSel])) });
  const clear = () => { setQ(""); setCat("all"); setShow("all"); };
  return (
    <div className="flex flex-col gap-3.5">
      <div className="field">
        <Search size={17} className="muted flex-none" />
        <input id="inp-tienda" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar en la tienda" aria-label="Buscar en la tienda" spellCheck={false}
          className="flex-1 min-w-0 bg-transparent outline-none font-medium placeholder:opacity-50" style={{ color: "var(--text)" }} />
        {q && <button type="button" className="icon-btn !w-8 !h-8" aria-label="Borrar búsqueda" onClick={() => setQ("")}><X size={16} /></button>}
      </div>
      <div role="radiogroup" aria-label="Categoría" className="flex gap-2 overflow-x-auto pb-1" style={{ scrollbarWidth: "none" }}>
        {CATEGORIES.map((c) => (
          <button key={c.id} id={`cat-${c.id}`} type="button" role="radio" aria-checked={cat === c.id} onClick={() => setCat(c.id)} className="chip flex-none">
            {c.label}<span className="num opacity-70">{c.id === "all" ? CATALOG.length : CATALOG.filter((a) => a.cat === c.id).length}</span>
          </button>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2.5 justify-between">
        <Segmented id="seg-orden" label="Ordenar por" value={sort} onChange={setSort} options={[{ id: "rec", label: "Destacadas" }, { id: "name", label: "A–Z" }, { id: "size", label: "Tamaño" }]} />
        <Segmented id="seg-mostrar" label="Mostrar" value={show} onChange={setShow} options={[{ id: "all", label: "Todas" }, { id: "sel", label: `Añadidas (${picked.length})` }]} />
      </div>
      <div className="flex items-center justify-between gap-3 text-[12.5px]">
        <span className="muted num">{list.length} de {CATALOG.length} aplicaciones · {picked.length} añadidas · {gb(pickedGb)}</span>
        {list.length > 0 && <button id="btn-visibles" type="button" className="font-semibold accent-text hover:underline" onClick={bulk}>{allSel ? "Quitar visibles" : "Añadir visibles"}</button>}
      </div>
      {loading ? (
        <div className="grid grid-cols-1 @lg:grid-cols-2 gap-3" aria-busy="true" aria-label="Cargando la tienda">
          {Array.from({ length: 6 }, (_, i) => <div key={i} className="skel" style={{ height: 84, borderRadius: 18 }} />)}
        </div>
      ) : list.length ? (
        <div className="grid grid-cols-1 @lg:grid-cols-2 gap-3">
          {list.map((a) => {
            const on = Boolean(sel[a.id]);
            return (
              <button key={a.id} id={`store-${a.id}`} type="button" role="switch" aria-checked={on} onClick={() => set("apps", { ...sel, [a.id]: !on })} className={`card p-3.5 flex items-center gap-3 w-full ${on ? "is-on" : ""}`}>
                <AppIcon app={a} className="w-12 h-12" />
                <span className="flex-1 min-w-0">
                  <span className="flex items-center gap-1.5"><span className="font-semibold leading-tight truncate">{a.name}</span>{a.rec && <span className="badge">Destacada</span>}</span>
                  <span className="block muted text-[12.5px] leading-snug">{a.desc}</span>
                  <span className="block muted text-[11.5px] mt-0.5 num">{byId(CATEGORIES, a.cat).label} · {gb(a.size)}</span>
                </span>
                <span className={`pill-btn ${on ? "on" : ""}`}>{on ? <><Check size={13} strokeWidth={3} />Añadida</> : <><Plus size={13} strokeWidth={3} />Añadir</>}</span>
              </button>
            );
          })}
        </div>
      ) : (
        <div className="card p-6 text-center flex flex-col items-center gap-2">
          <p className="font-semibold">No hay aplicaciones que coincidan</p>
          <p className="muted text-[13px]">Prueba con otra búsqueda o quita los filtros.</p>
          <button type="button" className="btn btn-soft !h-9 mt-1" onClick={clear}>Borrar filtros</button>
        </div>
      )}
    </div>
  );
}

function prefsDigest(p) {
  const n = pickedApps(p).length;
  return [
    ["Idioma", byId(LANGS, p.lang).label], ["Región", byId(REGIONS, p.region).label],
    ["Teclado", byId(KEYBOARDS, p.keyboard).label], ["Hora", byId(TIME_FORMATS, p.time).label],
    ["Apariencia", `${byId(MODES, p.mode).label} · ${byId(ACCENTS, p.accent).label}`],
    ["Fondo", byId(WALLPAPERS, p.wallpaper).label], ["Panel y dock", byId(DOCKS, p.dock).label],
    ["Usuario", p.user.name.trim() ? `${p.user.name.trim()} · @${p.user.username}` : "Sin crear"],
    ["Red", p.network ?? "Sin conexión"],
    ["Aplicaciones", n ? `${n} para instalar` : p.network ? "Solo sistema base" : "Ninguna (sin conexión)"],
    ["Espacio estimado", gb(totalGb(p))],
    ["Privacidad", `Telemetría ${p.telemetry ? "activada" : "desactivada"} · Cifrado ${p.encryption ? "activado" : "desactivado"}`],
  ];
}

function StepDone({ p, enter }) {
  return (
    <div className="min-h-full flex flex-col items-center justify-center text-center gap-4 py-4">
      <motion.div initial={{ scale: 0.6, opacity: 0.4 }} animate={{ scale: 1, opacity: 1 }} transition={{ type: "spring", stiffness: 260, damping: 16 }}
        className="grid place-items-center rounded-full" style={{ width: 76, height: 76, background: "var(--accent)", boxShadow: "0 0 0 10px var(--accent-soft), 0 18px 36px -14px var(--accent)" }}>
        <svg width="38" height="38" viewBox="0 0 24 24" fill="none" stroke="#fff" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <motion.path d="M5 12.5l4.5 4.5L19 7.5" initial={{ pathLength: 0 }} animate={{ pathLength: 1 }} transition={{ delay: 0.2, duration: 0.5, ease: "easeOut" }} />
        </svg>
      </motion.div>
      <div>
        <h1 className="font-display font-bold text-[30px] @md:text-[38px] leading-[1.05]">Todo está listo</h1>
        <p className="muted text-[15px] mt-1.5"><span className="font-semibold" style={{ color: "var(--text)" }}>Cairn Desktop</span> está configurado a tu gusto.</p>
      </div>
      <dl className="card w-full max-w-[640px] grid grid-cols-1 @sm:grid-cols-2 gap-x-6 text-left px-4 py-1.5">
        {prefsDigest(p).map(([k, v]) => (
          <div key={k} className="flex items-baseline justify-between gap-3 py-2 border-b hairline last:border-0 @sm:[&:nth-last-child(2)]:border-0">
            <dt className="muted text-[12.5px] flex-none">{k}</dt><dd className="font-semibold text-[13px] text-right num">{v}</dd>
          </div>
        ))}
      </dl>
      <button id="btn-entrar" type="button" className="btn btn-primary btn-lg mt-1" onClick={enter}>Entrar a Cairn<ArrowRight size={18} /></button>
    </div>
  );
}

/* ══════════════════════════════════════════════════════════════════
   6 · BARRA LATERAL Y RESUMEN CONTEXTUAL
   ══════════════════════════════════════════════════════════════════ */

function StorageMeter({ p }) {
  const total = totalGb(p);
  const picked = pickedApps(p);
  const cats = CATEGORIES.filter((c) => c.id !== "all").map((c) => ({ id: c.id, name: c.label, size: picked.filter((a) => a.cat === c.id).reduce((t, a) => t + a.size, 0) })).filter((x) => x.size > 0);
  const parts = [{ id: "base", name: "Sistema base", size: BASE_SYSTEM_GB, color: "var(--line-strong)" },
    ...cats.map((x, i) => ({ ...x, color: `color-mix(in srgb, var(--accent) ${100 - i * 17}%, white)` }))];
  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-baseline justify-between gap-2">
        <span className="muted text-[12px] font-semibold leading-tight">Espacio total estimado</span>
        <motion.span key={total} initial={{ y: -4, opacity: 0.4 }} animate={{ y: 0, opacity: 1 }} className="font-display font-bold text-[20px] num whitespace-nowrap">{gb(total)}</motion.span>
      </div>
      <div className="flex h-2 rounded-full overflow-hidden gap-[2px]" style={{ background: "var(--track)" }}>
        {parts.map((x) => <motion.i key={x.id} layout className="block h-full" style={{ background: x.color }} initial={{ flexGrow: 0 }} animate={{ flexGrow: x.size }} />)}
      </div>
      <ul className="flex flex-col gap-1.5">
        {parts.map((x) => (
          <li key={x.id} className="flex items-center gap-2 text-[12.5px]">
            <i className="block w-2 h-2 rounded-full flex-none" style={{ background: x.color }} />
            <span className="flex-1 truncate">{x.name}</span><span className="muted num">{gb(x.size)}</span>
          </li>
        ))}
      </ul>
      {!p.network && <p className="muted text-[11.5px] leading-snug">Sin conexión: no se instalarán aplicaciones.</p>}
      <p className="muted text-[11px] leading-snug">Cifras provisionales de diseño, no oficiales.</p>
    </div>
  );
}

function contextRows(step, p) {
  const onOff = (v) => (v ? "Activado" : "Desactivado");
  if (step === 1) return ["Idioma y región", prefsDigest(p).slice(0, 4)];
  if (step === 2) return ["Apariencia", [["Modo", byId(MODES, p.mode).label], ["Acento", byId(ACCENTS, p.accent).label], ["Fondo", byId(WALLPAPERS, p.wallpaper).label], ["Transparencia", `${p.transparency} %`], ["Dock", byId(DOCKS, p.dock).label]]];
  if (step === 3) return ["Tu cuenta", [["Nombre", p.user.name.trim() || "Pendiente"], ["Usuario", p.user.username ? `@${p.user.username}` : "Pendiente"], ["Contraseña", p.user.pwOk ? "Definida" : "Pendiente"], ["Inicio automático", onOff(p.user.autoLogin)]]];
  if (step === 4) return ["Red", [["Wi‑Fi", onOff(p.wifiOn)], ["Conectado a", p.network ?? "Sin conexión"]]];
  if (step === 6) return ["Privacidad", [["Actualizaciones", p.updates ? byId(CHANNELS, p.channel).label : "Manuales"], ["Telemetría", onOff(p.telemetry)], ["Cifrado", onOff(p.encryption)], ["Permisos", byId(PERMISSIONS, p.permissions).label], ["Aislamiento", onOff(p.isolation)]]];
  return null; // Bienvenida, Aplicaciones y Listo muestran el resumen de instalación.
}

function Sidebar({ step, maxStep, goTo, p, reset }) {
  const ctx = contextRows(step, p);
  const { openBrand, canFrame, setDevice } = useCtx();
  return (
    <aside className="side hidden @md:flex flex-col w-[256px] flex-none p-5 gap-5 min-h-0">
      <div className="flex flex-col gap-3.5">
        <div className="flex gap-2" aria-hidden="true">{["#ff5f57", "#febc2e", "#28c840"].map((c) => <i key={c} className="block w-3 h-3 rounded-full" style={{ background: c, boxShadow: "inset 0 0 0 .5px rgba(0,0,0,.2)" }} />)}</div>
        <div className="flex items-center justify-between">
          <CairnLogo />
          <span className="flex items-center">
            {canFrame && <button id="btn-vista-movil" type="button" className="icon-btn" title="Ver como móvil" aria-label="Ver como móvil" onClick={() => setDevice("phone")}><Smartphone size={16} /></button>}
            <button id="btn-marca" type="button" className="icon-btn" title="Identidad de marca" aria-label="Identidad de marca" onClick={openBrand}><Shapes size={16} /></button>
            <button id="btn-reiniciar" type="button" className="icon-btn" title="Reiniciar el onboarding" aria-label="Reiniciar el onboarding" onClick={reset}><RotateCcw size={16} /></button>
          </span>
        </div>
      </div>
      <nav aria-label="Progreso de la configuración">
        <p className="muted text-[11.5px] font-semibold uppercase tracking-[0.12em] mb-2 num">Paso {step + 1} de {STEPS.length}</p>
        <ol className="flex flex-col gap-0.5">
          {STEPS.map((s, i) => {
            const current = i === step, done = i < step;
            return (
              <li key={s.id}>
                <button id={`paso-${s.id}`} type="button" aria-current={current ? "step" : undefined} onClick={() => goTo(i)}
                  className="relative w-full flex items-center gap-3 px-2.5 py-[7px] rounded-xl text-left transition-colors hover:bg-[var(--card)]">
                  {current && <motion.i layoutId="step-pill" className="absolute inset-0 rounded-xl" style={{ background: "var(--accent-soft)" }} transition={{ type: "spring", stiffness: 420, damping: 36 }} />}
                  <span className="relative grid place-items-center rounded-full text-[11.5px] font-bold num flex-none transition-colors"
                    style={{ width: 24, height: 24, background: current || done ? "var(--accent)" : "transparent", color: current || done ? "#fff" : "var(--muted)", border: current || done ? "none" : "1.5px solid var(--line-strong)" }}>
                    {done ? <Check size={13} strokeWidth={3} /> : i + 1}
                  </span>
                  <span className={`relative text-[13px] ${current ? "font-semibold" : i <= maxStep ? "" : "muted"}`}>{s.name}</span>
                </button>
              </li>
            );
          })}
        </ol>
      </nav>
      <div className="mt-auto card p-3.5 scroll-y min-h-0">
        <AnimatePresence mode="wait" initial={false}>
          <motion.div key={ctx ? step : "install"} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -4 }} transition={{ duration: 0.16 }}>
            {ctx ? (
              <div className="flex flex-col gap-2">
                <p className="muted text-[12px] font-semibold">{ctx[0]}</p>
                {ctx[1].map(([k, v]) => (
                  <div key={k} className="flex items-baseline justify-between gap-2 text-[12.5px]"><span className="muted">{k}</span><span className="font-semibold text-right">{v}</span></div>
                ))}
              </div>
            ) : <StorageMeter p={p} />}
          </motion.div>
        </AnimatePresence>
      </div>
    </aside>
  );
}

function MobileHeader({ step, goTo, reset }) {
  const { openBrand } = useCtx();
  return (
    <div className="@md:hidden flex flex-col gap-2 px-4 pt-3.5 pb-3 border-b hairline">
      <div className="flex items-center justify-between">
        <CairnLogo size={24} />
        <span className="flex items-center">
          <button type="button" className="icon-btn" aria-label="Identidad de marca" onClick={openBrand}><Shapes size={15} /></button>
          <button type="button" className="icon-btn" aria-label="Reiniciar el onboarding" onClick={reset}><RotateCcw size={15} /></button>
        </span>
      </div>
      <span className="muted text-[12px] font-semibold num">Paso {step + 1} de {STEPS.length} · {STEPS[step].name}</span>
      <div className="flex gap-1.5">
        {STEPS.map((s, i) => (
          <button key={s.id} type="button" aria-label={`Ir a ${s.name}`} aria-current={i === step ? "step" : undefined} onClick={() => goTo(i)} className="flex-1 py-1.5">
            <i className="block h-1.5 rounded-full transition-colors" style={{ background: i <= step ? "var(--accent)" : "var(--track)" }} />
          </button>
        ))}
      </div>
    </div>
  );
}

/* ══════════════════════════════════════════════════════════════════
   7 · VENTANA DE CONFIGURACIÓN
   ══════════════════════════════════════════════════════════════════ */

function SetupWindow({ p, set, setPrefs, step, setStep, enter, reset }) {
  const [dir, setDir] = useState(1);
  const [maxStep, setMaxStep] = useState(step);
  const scroller = useRef(null);
  const last = STEPS.length - 1;
  const goTo = (i) => {
    let n = Math.max(0, Math.min(last, i));
    if (n > IX.user && !validUser(p.user)) n = IX.user; // la cuenta es obligatoria
    setDir(n >= step ? 1 : -1); setStep(n); setMaxStep((m) => Math.max(m, n));
  };
  const skip = () => { setPrefs((prev) => ({ ...prev, ...Object.fromEntries(STEP_KEYS[step].map((k) => [k, DEFAULTS[k]])) })); goTo(step + 1); };
  useEffect(() => { scroller.current?.scrollTo?.({ top: 0 }); }, [step]);
  const s = STEPS[step];
  const hero = step === 0 || step === last;
  const canNext = step !== IX.user || validUser(p.user);

  return (
    <motion.div className="glass window relative w-full h-full max-w-[1120px] max-h-[720px] @xl:max-w-[1240px] @xl:max-h-[800px] flex flex-col @md:flex-row overflow-hidden"
      initial={{ opacity: 0.6, scale: 0.97, y: 12 }} animate={{ opacity: 1, scale: 1, y: 0 }} exit={{ opacity: 0, scale: 0.96 }} transition={{ type: "spring", stiffness: 260, damping: 28 }}>
      <Sidebar step={step} maxStep={maxStep} goTo={goTo} p={p} reset={reset} />
      <MobileHeader step={step} goTo={goTo} reset={reset} />
      <main className="flex-1 min-w-0 min-h-0 flex flex-col">
        <div ref={scroller} className="scroll-y flex-1 min-h-0 px-4 @sm:px-7 @lg:px-9 pt-5 @md:pt-8 pb-5">
          <AnimatePresence mode="wait" custom={dir} initial={false}>
            <motion.div key={step} custom={dir} className={hero ? "h-full" : ""}
              variants={{ enter: (d) => ({ opacity: 0, x: 28 * d }), center: { opacity: 1, x: 0 }, exit: (d) => ({ opacity: 0, x: -20 * d }) }}
              initial="enter" animate="center" exit="exit" transition={{ duration: 0.22, ease: [0.22, 0.8, 0.3, 1] }}>
              {!hero && (
                <header className="mb-5 @md:mb-6">
                  <p className="accent-text font-semibold text-[13px]">{s.title}</p>
                  <h1 className="font-display font-bold text-[27px] @md:text-[34px] leading-[1.08] mt-1">{s.subtitle}</h1>
                  <p className="muted mt-2 max-w-[64ch] text-[14px]">{s.desc}</p>
                </header>
              )}
              {step === 0 && <StepWelcome next={() => goTo(1)} />}
              {step === 1 && <StepLanguage p={p} set={set} />}
              {step === 2 && <StepAppearance p={p} set={set} />}
              {step === IX.user && <StepUser p={p} set={set} />}
              {step === IX.wifi && <StepWifi p={p} set={set} />}
              {step === IX.apps && <StepStore p={p} set={set} goTo={goTo} />}
              {step === IX.privacy && <StepPrivacy p={p} set={set} />}
              {step === IX.done && <StepDone p={p} enter={enter} />}
            </motion.div>
          </AnimatePresence>
        </div>
        <footer className="flex-none flex items-center gap-2 px-4 @sm:px-7 @lg:px-9 py-3.5 border-t hairline">
          <button id="btn-atras" type="button" className="btn btn-soft !px-3.5 @sm:!px-5" disabled={step === 0} aria-label="Atrás" onClick={() => goTo(step - 1)}><ArrowLeft size={16} /><span className="hidden @sm:inline">Atrás</span></button>
          <span className="flex-1" />
          {STEP_KEYS[step] && <button id="btn-omitir" type="button" className="btn btn-ghost !px-2.5" title={step === IX.wifi ? "Continuar sin conexión" : "Usar los valores predeterminados de este paso y seguir"} onClick={skip}>Omitir</button>}
          {!hero && <button id="btn-continuar" type="button" className="btn btn-primary !px-4 @sm:!px-5" disabled={!canNext} onClick={() => goTo(step + 1)}>Continuar<ArrowRight size={16} /></button>}
        </footer>
      </main>
    </motion.div>
  );
}

/* ══════════════════════════════════════════════════════════════════
   8 · HOME: PC Y MÓVIL (menú, dock, ventanas, paneles)
   ══════════════════════════════════════════════════════════════════ */

const AppCtx = createContext({});
const useCtx = () => useContext(AppCtx);

const WELCOME_APP = { id: "welcome", name: "Bienvenida", desc: "Primeros pasos", icon: Sparkles, hue: "#7a6cf2" };
const chunk = (arr, n) => Array.from({ length: Math.ceil(arr.length / n) }, (_, i) => arr.slice(i * n, i * n + n));
const norm = (s) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();

function timeParts(now, p) {
  try {
    const parts = new Intl.DateTimeFormat(localeOf(p), { hour: "numeric", minute: "2-digit", hour12: p.time === "12h" }).formatToParts(now);
    const period = parts.find((x) => x.type === "dayPeriod")?.value ?? "";
    const main = parts.filter((x) => ["hour", "minute", "literal"].includes(x.type)).map((x) => x.value).join("").trim();
    return { main, period };
  } catch { return { main: fmtTime(now, p), period: "" }; }
}
function fmtShort(now, p) {
  try { return new Intl.DateTimeFormat(localeOf(p), { weekday: "short", day: "numeric", month: "short" }).format(now); } catch { return ""; }
}
function useElementSize(ref) {
  const [s, setS] = useState(() => ({ w: window.innerWidth, h: window.innerHeight }));
  useLayoutEffect(() => {
    const el = ref.current; if (!el) return;
    const ro = new ResizeObserver(([e]) => setS({ w: Math.round(e.contentRect.width), h: Math.round(e.contentRect.height) }));
    ro.observe(el); setS({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, [ref]);
  return s;
}
function useViewportWidth() {
  const [w, setW] = useState(() => window.innerWidth);
  useEffect(() => { const f = () => setW(window.innerWidth); window.addEventListener("resize", f); return () => window.removeEventListener("resize", f); }, []);
  return w;
}
function useCommands({ set, reset }) {
  const { openBrand } = useCtx();
  return [
    { id: "c-claro", label: "Activar modo claro", icon: Sun, run: () => set("mode", "light") },
    { id: "c-oscuro", label: "Activar modo oscuro", icon: Moon, run: () => set("mode", "dark") },
    { id: "c-marca", label: "Ver identidad de marca", icon: Shapes, run: openBrand },
    { id: "c-reiniciar", label: "Reiniciar onboarding", icon: RotateCcw, run: reset },
  ];
}

/** Icono de app estilo escritorio moderno: cuadrado redondeado con degradado y brillo. */
function AppIcon({ app, className = "", style }) {
  const Ico = app.icon;
  return <span className={`app-icon ${className}`} style={{ "--hue": app.hue, ...style }}><Ico strokeWidth={2} className="app-glyph" /></span>;
}

function ClockWidget({ p, set, className = "" }) {
  const now = useNow(5000);
  const t = timeParts(now, p);
  let wd = "", dm = "";
  try {
    wd = new Intl.DateTimeFormat(localeOf(p), { weekday: "long" }).format(now);
    dm = new Intl.DateTimeFormat(localeOf(p), { day: "numeric", month: "long" }).format(now);
  } catch { /* sin formato */ }
  return (
    <button id="w-reloj" type="button" title="Cambiar entre 12 y 24 horas" aria-label={`Reloj ${t.main} ${t.period}. Cambiar formato horario`}
      onClick={() => set("time", p.time === "24h" ? "12h" : "24h")} className={`glass widget text-left flex flex-col justify-between ${className}`}>
      <span className="muted text-[12px] font-semibold capitalize">{wd}</span>
      <span className="font-display font-bold leading-none num" style={{ fontSize: 34 }}>{t.main}<span className="text-[13px] font-semibold ml-1.5 muted">{t.period}</span></span>
      <span className="muted text-[12.5px]">{dm}</span>
    </button>
  );
}

function StorageWidget({ p, className = "", stack = false }) {
  const total = totalGb(p), share = (total - BASE_SYSTEM_GB) / total, C = 2 * Math.PI * 30;
  return (
    <div className={`glass widget flex flex-col justify-between ${className}`}>
      <span className="muted text-[12px] font-semibold">Almacenamiento</span>
      <div className={`flex gap-3 ${stack ? "flex-col items-start" : "items-center"}`}>
        <span className="relative flex-none" style={{ width: 68, height: 68 }}>
          <svg viewBox="0 0 80 80" className="w-full h-full -rotate-90" aria-hidden="true">
            <circle cx="40" cy="40" r="30" fill="none" stroke="var(--track)" strokeWidth="9" />
            <circle cx="40" cy="40" r="30" fill="none" stroke="var(--accent)" strokeWidth="9" strokeLinecap="round" strokeDasharray={`${C * share} ${C}`} />
          </svg>
          <span className="absolute inset-0 grid place-items-center font-display font-bold text-[15px] num">{total.toFixed(1)}</span>
        </span>
        <span className="text-[12px] leading-snug">{!stack && <span className="block muted">GB estimados</span>}<span className="block num">{gb(BASE_SYSTEM_GB)} sistema</span><span className="block num">{gb(total - BASE_SYSTEM_GB)} apps</span></span>
      </div>
    </div>
  );
}

function QuickTile({ id, icon: Icon, title, sub, on, onClick }) {
  return (
    <button id={id} type="button" role="switch" aria-checked={on} onClick={onClick} className="card flex items-center gap-3 p-3 min-w-0"
      style={on ? { background: "var(--accent-soft)", borderColor: "var(--accent)" } : undefined}>
      <span className="tile" style={{ width: 36, height: 36, borderRadius: 99, background: on ? "var(--accent)" : "var(--track)", color: on ? "#fff" : "var(--muted)" }}><Icon size={17} /></span>
      <span className="min-w-0"><span className="block font-semibold text-[13px] leading-tight">{title}</span><span className="block muted text-[11.5px] truncate">{sub}</span></span>
    </button>
  );
}

function ControlCenter({ p, set, quick, setQuick, reset, className = "", lean }) {
  const { canFrame, device, setDevice, openBrand } = useCtx();
  return (
    <div role="dialog" aria-label="Centro de control" className={`${lean ? "" : "pop p-3.5"} flex flex-col gap-3 ${className}`}>
      {!lean && <div className="grid grid-cols-2 gap-2.5">
        <QuickTile id="cc-wifi" icon={p.wifiOn ? Wifi : WifiOff} title="Wi‑Fi" sub={p.wifiOn ? p.network ?? "Sin red" : "Desactivado"} on={p.wifiOn} onClick={() => { set("wifiOn", !p.wifiOn); if (p.wifiOn) set("network", null); }} />
        <QuickTile id="cc-sonido" icon={quick.sound ? Volume2 : VolumeX} title="Sonido" sub={quick.sound ? "Activado" : "Silencio"} on={quick.sound} onClick={() => setQuick((q) => ({ ...q, sound: !q.sound }))} />
      </div>}
      <div className="card p-3 flex flex-col gap-3">
        <span className="text-[12px] font-semibold muted">Apariencia</span>
        <Segmented id="cc-modo" dense label="Modo" value={p.mode} options={MODES} onChange={(v) => set("mode", v)} />
        <div role="radiogroup" aria-label="Color de acento" className="flex gap-2.5 justify-between">
          {ACCENTS.map((a) => (
            <button key={a.id} id={`cc-acento-${a.id}`} type="button" role="radio" aria-checked={p.accent === a.id} aria-label={a.label} title={a.label} onClick={() => set("accent", a.id)}
              className="grid place-items-center rounded-full" style={{ width: 28, height: 28, background: a.color, color: "#fff", boxShadow: p.accent === a.id ? `0 0 0 2px var(--pop), 0 0 0 4px ${a.color}` : "none" }}>
              {p.accent === a.id && <Check size={14} strokeWidth={3} />}
            </button>
          ))}
        </div>
      </div>
      <div className="card p-3">
        <div className="flex justify-between text-[12px] font-semibold"><span className="muted">Transparencia</span><span className="num">{p.transparency} %</span></div>
        <input id="cc-transparencia" type="range" min="0" max="100" step="5" value={p.transparency} aria-label="Transparencia de ventanas" className="slider" style={{ "--fill": `${p.transparency}%` }} onChange={(e) => set("transparency", Number(e.target.value))} />
      </div>
      {canFrame && (
        <div className="card p-3 flex items-center justify-between gap-3">
          <span className="text-[12px] font-semibold muted">Vista</span>
          <Segmented id="cc-vista" label="Vista del sistema" value={device} onChange={setDevice} options={[{ id: "pc", label: "PC", icon: Monitor }, { id: "phone", label: "Móvil", icon: Smartphone }]} />
        </div>
      )}
      <div className="flex gap-2">
        <button id="cc-marca" type="button" className="btn btn-soft flex-1 !h-10 !text-[13px] !px-2" onClick={openBrand}><Shapes size={15} />Marca</button>
        <button id="cc-reiniciar" type="button" className="btn btn-soft flex-1 !h-10 !text-[13px] !px-2" onClick={reset}><RotateCcw size={15} />Reiniciar</button>
      </div>
    </div>
  );
}

function Launcher({ apps, commands, onApp, onCommand, onClose, top }) {
  const [q, setQ] = useState("");
  const [sel, setSel] = useState(0);
  const listRef = useRef(null);
  const items = useMemo(() => {
    const all = [
      ...apps.map((a) => ({ key: a.id, label: a.name, sub: a.desc, app: a })),
      ...commands.map((c) => ({ key: c.id, label: c.label, sub: "Acción", cmd: c })),
    ];
    const n = norm(q.trim());
    return n ? all.filter((i) => norm(`${i.label} ${i.sub}`).includes(n)) : all;
  }, [apps, commands, q]);
  useEffect(() => setSel(0), [q]);
  useEffect(() => { listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" }); }, [sel]);
  const run = (i) => (i.app ? onApp(i.app) : onCommand(i.cmd));
  const onKey = (e) => {
    if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(items.length - 1, s + 1)); }
    else if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(0, s - 1)); }
    else if (e.key === "Enter" && items[sel]) run(items[sel]);
    else if (e.key === "Escape") onClose();
  };
  return (
    <div className="absolute inset-x-0 z-[70] flex justify-center px-3 pointer-events-none" style={{ top }}>
      <motion.div role="dialog" aria-label="Buscar" className="pop pointer-events-auto w-full max-w-[560px] overflow-hidden"
        initial={{ opacity: 0, y: -10, scale: 0.97 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.97 }} transition={{ duration: 0.16 }}>
        <div className="flex items-center gap-3 px-4 h-14 border-b hairline">
          <Search size={19} className="muted" />
          <input id="inp-buscar" autoFocus value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={onKey} placeholder="Buscar aplicaciones y acciones" aria-label="Buscar aplicaciones y acciones"
            className="flex-1 bg-transparent outline-none text-[16px] placeholder:opacity-60 min-w-0" style={{ color: "var(--text)" }} />
        </div>
        <ul ref={listRef} role="listbox" className="scroll-y p-1.5" style={{ maxHeight: "min(46vh, 360px)" }}>
          {items.map((it, i) => (
            <li key={it.key}>
              <button type="button" role="option" aria-selected={i === sel} className="menu-item" onMouseMove={() => setSel(i)} onClick={() => run(it)}>
                {it.app ? <AppIcon app={it.app} className="w-8 h-8" /> : <span className="tile" style={{ width: 32, height: 32, background: "var(--accent-soft)", color: "var(--accent-text)" }}><it.cmd.icon size={16} /></span>}
                <span className="flex-1 min-w-0"><span className="block leading-tight">{it.label}</span><span className="block muted text-[11.5px]">{it.sub}</span></span>
              </button>
            </li>
          ))}
          {!items.length && <li className="muted text-center py-6 text-[13px]">No hay resultados para «{q}».</li>}
        </ul>
      </motion.div>
    </div>
  );
}

function BrandSheet({ onClose }) {
  const [copied, setCopied] = useState("");
  const copy = async (kind) => {
    try { await navigator.clipboard.writeText(kind === "icon" ? iconSvg("ci", 512) : markSvg("cm", 512)); setCopied(kind); }
    catch { setCopied("fail"); }
    setTimeout(() => setCopied(""), 1800);
  };
  const Tile = ({ bg, label, children }) => (
    <figure className="flex flex-col gap-2">
      <div className="rounded-2xl grid place-items-center" style={{ background: bg, aspectRatio: "4 / 3", boxShadow: "inset 0 0 0 1px var(--line)" }}>{children}</div>
      <figcaption className="muted text-[12px]">{label}</figcaption>
    </figure>
  );
  const Lockup = ({ ink }) => (
    <span className="inline-flex items-center gap-3">
      <CairnMark size={40} />
      <span className="font-display font-bold text-[24px] leading-none" style={{ color: ink, letterSpacing: "0.22em" }}>CAIRN<span style={{ fontSize: 11, marginLeft: 8, opacity: 0.6, letterSpacing: "0.16em" }}>OS</span></span>
    </span>
  );
  const colors = [["Medianoche", BRAND.night], ["Índigo", BRAND.indigo], ["Lavanda", BRAND.lavender], ["Niebla", BRAND.mist], ["Sol", BRAND.sun]];
  return (
    <motion.div className="absolute inset-0 z-[90] grid place-items-center p-3 @sm:p-6" role="dialog" aria-modal="true" aria-label="Identidad de marca"
      initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
      <div className="absolute inset-0" style={{ background: "rgba(8,10,34,.5)" }} onPointerDown={onClose} />
      <motion.div className="pop relative w-full max-w-[880px] max-h-full flex flex-col overflow-hidden" initial={{ scale: 0.96, y: 12 }} animate={{ scale: 1, y: 0 }} exit={{ scale: 0.97 }} transition={{ type: "spring", stiffness: 300, damping: 30 }}>
        <header className="flex items-center justify-between px-5 h-14 border-b hairline flex-none">
          <span className="font-semibold text-[14px]">Identidad de marca <span className="muted font-medium">· provisional</span></span>
          <button id="btn-cerrar-marca" type="button" className="icon-btn" aria-label="Cerrar identidad de marca" onClick={onClose}><X size={18} /></button>
        </header>
        <div className="scroll-y p-5 @md:p-7 flex flex-col gap-7">
          <div className="flex flex-col @sm:flex-row items-center gap-6 text-center @sm:text-left">
            <CairnIcon size={124} />
            <div className="flex flex-col gap-2">
              <h2 className="font-display font-bold text-[38px] leading-none">Cairn OS</h2>
              <p className="accent-text font-semibold text-[16px]">Tu sistema. Tus reglas.</p>
              <p className="muted text-[13.5px] max-w-[52ch]">Un cairn es un montón de piedras que marca el camino en la montaña. El símbolo apila tres losas —base, equilibrio y cima— hasta formar una montaña, y la luz del sol toca la última.</p>
              <div className="flex flex-wrap gap-2 mt-1 justify-center @sm:justify-start">
                <button id="btn-copiar-icono" type="button" className="btn btn-primary !h-10 !text-[13px]" onClick={() => copy("icon")}><Copy size={15} />{copied === "icon" ? "Copiado" : "Copiar SVG del icono"}</button>
                <button id="btn-copiar-simbolo" type="button" className="btn btn-soft !h-10 !text-[13px]" onClick={() => copy("mark")}><Copy size={15} />{copied === "mark" ? "Copiado" : "Copiar SVG del símbolo"}</button>
              </div>
              {copied === "fail" && <p className="muted text-[12px]">Tu navegador no permitió copiar. Pídeme el SVG y te lo paso.</p>}
            </div>
          </div>
          <section className="flex flex-col gap-3">
            <h3 className="text-[13px] font-semibold">Símbolo</h3>
            <div className="grid grid-cols-1 @sm:grid-cols-3 gap-3">
              <Tile bg={BRAND.mist} label="Sobre claro"><CairnMark size={84} /></Tile>
              <Tile bg={BRAND.night} label="Sobre oscuro"><CairnMark size={84} /></Tile>
              <Tile bg="linear-gradient(160deg,#1f2a78,#5b5bd6 55%,#f4cfe6)" label="Sobre el wallpaper"><CairnMark size={84} /></Tile>
            </div>
          </section>
          <section className="flex flex-col gap-3">
            <h3 className="text-[13px] font-semibold">Logotipo</h3>
            <div className="grid grid-cols-1 @sm:grid-cols-2 gap-3">
              <Tile bg={BRAND.mist} label="Horizontal, claro"><Lockup ink={BRAND.night} /></Tile>
              <Tile bg={BRAND.night} label="Horizontal, oscuro"><Lockup ink="#fff" /></Tile>
            </div>
          </section>
          <section className="flex flex-col gap-3">
            <h3 className="text-[13px] font-semibold">Icono a distintos tamaños</h3>
            <div className="flex items-end gap-5 flex-wrap">
              {[96, 64, 40, 28, 18].map((s) => <span key={s} className="flex flex-col items-center gap-1.5"><CairnIcon size={s} /><span className="muted text-[11px] num">{s}</span></span>)}
            </div>
          </section>
          <section className="flex flex-col gap-3">
            <h3 className="text-[13px] font-semibold">Color</h3>
            <div className="grid grid-cols-2 @sm:grid-cols-5 gap-3">
              {colors.map(([n, c]) => (
                <div key={n} className="flex flex-col gap-1.5"><i className="block h-12 rounded-xl" style={{ background: c, boxShadow: "inset 0 0 0 1px var(--line)" }} /><span className="text-[12.5px] font-semibold leading-tight">{n}</span><span className="muted text-[11.5px] num">{c}</span></div>
              ))}
            </div>
          </section>
        </div>
      </motion.div>
    </motion.div>
  );
}

/* ══ APPS POR DEFECTO ══ */
function TitleStrip({ children, className = "", height = 46, lights = true }) {
  const win = useContext(WinCtx);
  const drag = win ? { onPointerDown: (e) => { if (e.target === e.currentTarget) win.startDrag(e); }, onDoubleClick: (e) => { if (e.target === e.currentTarget) win.toggleMax(); } } : {};
  return <div className={`flex items-center flex-none select-none ${className}`} style={{ height, paddingLeft: lights ? 84 : 14, paddingRight: 14 }} {...drag}>{children}</div>;
}
function useLaunch(appId, fn) {
  const { launch } = useCtx();
  const ref = useRef(fn); ref.current = fn;
  useEffect(() => { if (launch && launch.id === appId && launch.arg !== undefined) ref.current(launch.arg); }, [launch?.n]);
}
const T_C = { ok: "#7ee0a1", dir: "#8ab4ff", err: "#ff8f8f", mute: "#8f94c4", acc: "#b8bcff", warm: "#ffb877", txt: "#e8eaff" };

const DARK_VARS = { "--text": "#e8eaff", "--muted": "#9aa0d6", "--card": "rgba(255,255,255,.06)", "--card-hover": "rgba(255,255,255,.1)", "--line": "rgba(255,255,255,.1)", "--line-strong": "rgba(255,255,255,.2)", "--track": "rgba(255,255,255,.14)", "--pill": "rgba(255,255,255,.1)" };
/* ── Terminal ── */
const TERM_HELP = [
  ["help", "muestra esta ayuda"], ["ls [-l] [ruta]", "lista archivos"], ["cd <ruta>", "cambia de carpeta"], ["pwd", "carpeta actual"], ["cat <archivo>", "muestra un archivo de texto"],
  ["mkdir <nombre>", "crea una carpeta"], ["touch <nombre>", "crea un archivo vacío"], ["rm <ruta>", "mueve a la papelera"], ["mv <origen> <destino>", "mueve o renombra"],
  ["cp <origen> <destino>", "copia"], ["echo <texto> [> archivo]", "escribe texto"], ["tree", "árbol de la carpeta"], ["open <archivo>", "abre con su app"], ["code <archivo>", "abre en el editor"],
  ["apps", "lista las aplicaciones"], ["notify <título> [texto]", "envía una notificación"], ["neofetch", "información del sistema"], ["theme claro|oscuro|auto", "cambia el tema"], ["date · whoami · uname · history · clear", ""],
];

function TerminalApp({ p, set, compact, openApp }) {
  const { fs } = useCtx();
  const { nodes } = fs;
  const map = useMemo(() => new Map(nodes.map((n) => [n.id, n])), [nodes]);
  const user = p.user.username || "usuario";
  const [cwd, setCwd] = useState("home");
  const [lines, setLines] = useState(() => [[["Cairn OS 0.1 · Terminal del prototipo", T_C.acc]], [["Escribe ", T_C.mute], ["help", T_C.ok], [" para ver los comandos.", T_C.mute]], []]);
  const [input, setInput] = useState("");
  const [hist, setHist] = useState([]);
  const [hi, setHi] = useState(-1);
  const inRef = useRef(null), endRef = useRef(null);
  const live = (n) => !n.trashed && !isTrashedDeep(map, n.id);
  const kids = (id) => nodes.filter((n) => n.parent === id && live(n));
  const resolve = (path, from = cwd) => {
    let cur = /^[/~]/.test(path) ? "home" : from;
    for (const part of path.split("/").filter((x) => x && x !== "~")) {
      if (part === ".") continue;
      if (part === "..") { cur = map.get(cur)?.parent ?? cur; continue; }
      const c = kids(cur).find((n) => n.name === part) ?? kids(cur).find((n) => norm_(n.name) === norm_(part));
      if (!c) return null;
      cur = c.id;
    }
    return cur;
  };
  const split = (path) => { const i = path.lastIndexOf("/"); return i < 0 ? ["", path] : [path.slice(0, i) || "/", path.slice(i + 1)]; };
  const shown = (id) => { const names = pathOf(map, id).slice(1).map((n) => n.name); return "~" + (names.length ? "/" + names.join("/") : ""); };
  const out = (...segs) => segs;
  const nameSeg = (n) => [n.kind === "folder" ? n.name + "/" : n.name, n.kind === "folder" ? T_C.dir : T_C.txt];

  const run = (raw) => {
    const argv = (raw.match(/"[^"]*"|'[^']*'|\S+/g) ?? []).map((a) => a.replace(/^["']|["']$/g, ""));
    if (!argv.length) return [];
    const [cmd, ...a] = argv, flags = a.filter((x) => x.startsWith("-")), args = a.filter((x) => !x.startsWith("-"));
    const err = (m) => [out([`${cmd}: ${m}`, T_C.err])];
    switch (cmd) {
      case "help": return [out(["Comandos disponibles", T_C.acc]), ...TERM_HELP.map(([c, d]) => out(["  " + c.padEnd(26), T_C.ok], [d, T_C.mute]))];
      case "pwd": return [out([shown(cwd), T_C.txt])];
      case "clear": return "clear";
      case "whoami": return [out([user, T_C.txt])];
      case "date": return [out([new Date().toLocaleString(localeOf(p)), T_C.txt])];
      case "uname": return [out(["Cairn 0.1 microkernel (Tarn) x86_64", T_C.txt])];
      case "history": return hist.map((h, i) => out([String(i + 1).padStart(3) + "  ", T_C.mute], [h, T_C.txt]));
      case "echo": {
        const gt = a.indexOf(">");
        if (gt < 0) return [out([a.join(" "), T_C.txt])];
        const target = a[gt + 1]; if (!target) return err("falta el archivo de destino");
        const [dirP, nm] = split(target), dir = resolve(dirP || ".");
        if (!dir || map.get(dir)?.kind !== "folder") return err("ruta no válida");
        const text = a.slice(0, gt).join(" ") + "\n", ex = kids(dir).find((n) => n.name === nm);
        if (ex) fs.write(ex.id, text); else fs.create(dir, "text", nm, text);
        return [];
      }
      case "ls": {
        const id = resolve(args[0] ?? "."); const n = id && map.get(id);
        if (!n) return err(`no existe «${args[0]}»`);
        if (n.kind !== "folder") return [out(nameSeg(n))];
        const list = kids(id).sort((x, y) => (x.kind === "folder") === (y.kind === "folder") ? x.name.localeCompare(y.name, "es") : x.kind === "folder" ? -1 : 1);
        if (!list.length) return [];
        if (flags.some((f) => f.includes("l"))) return list.map((c) => out([(c.kind === "folder" ? "drwx" : "-rw-").padEnd(6), T_C.mute], [(c.kind === "folder" ? "—" : fmtBytes(c.size ?? 0)).padStart(8) + "  ", T_C.mute], [fmtWhen(c.mtime, p).padEnd(14), T_C.mute], nameSeg(c)));
        return [list.flatMap((c) => [nameSeg(c), ["   ", T_C.txt]])];
      }
      case "cd": {
        const id = resolve(args[0] ?? "~"); const n = id && map.get(id);
        if (!n) return err(`no existe «${args[0]}»`);
        if (n.kind !== "folder") return err(`«${args[0]}» no es una carpeta`);
        setCwd(id); return [];
      }
      case "cat": {
        const id = args[0] && resolve(args[0]); const n = id && map.get(id);
        if (!n) return err(args[0] ? `no existe «${args[0]}»` : "falta el archivo");
        if (n.kind === "folder") return err("es una carpeta");
        if (n.content == null) return err("no es un archivo de texto");
        return n.content.replace(/\n$/, "").split("\n").map((l) => out([l, T_C.txt]));
      }
      case "mkdir": case "touch": {
        if (!args[0]) return err("falta el nombre");
        for (const x of args) { const [dp, nm] = split(x), dir = resolve(dp || "."); if (!dir) return err(`ruta no válida «${x}»`); if (cmd === "mkdir") fs.create(dir, "folder", nm); else if (!kids(dir).some((c) => c.name === nm)) fs.create(dir, "text", nm, ""); }
        return [];
      }
      case "rm": {
        if (!args[0]) return err("falta la ruta");
        for (const x of args) { const id = resolve(x); const n = id && map.get(id); if (!n || id === "home") return err(`no existe «${x}»`); if (n.kind === "folder" && !flags.some((f) => f.includes("r"))) return err(`«${x}» es una carpeta (usa -r)`); fs.trash([id]); }
        return [out(["Movido a la papelera.", T_C.mute])];
      }
      case "mv": case "cp": {
        if (args.length < 2) return err("uso: " + cmd + " <origen> <destino>");
        const src = resolve(args[0]); if (!src || src === "home") return err(`no existe «${args[0]}»`);
        const dst = resolve(args[1]), dn = dst && map.get(dst);
        if (dn?.kind === "folder") { if (cmd === "mv") fs.move([src], dst); else fs.copy([src], dst); return []; }
        if (cmd === "mv") { fs.rename(src, split(args[1])[1]); return []; }
        const [dp] = split(args[1]), dir = resolve(dp || "."); if (!dir) return err("ruta no válida");
        fs.copy([src], dir); return [];
      }
      case "tree": {
        const id = resolve(args[0] ?? "."); if (!id) return err("ruta no válida");
        const rows = [out([map.get(id).name + "/", T_C.dir])];
        const walk = (pid, pre, depth) => { const l = kids(pid).sort((x, y) => x.name.localeCompare(y.name, "es")); l.forEach((c, i) => { const last = i === l.length - 1; rows.push(out([pre + (last ? "└── " : "├── "), T_C.mute], nameSeg(c))); if (c.kind === "folder" && depth < 3) walk(c.id, pre + (last ? "    " : "│   "), depth + 1); }); };
        walk(id, "", 0); return rows;
      }
      case "open": case "code": {
        const id = args[0] && resolve(args[0]); const n = id && map.get(id);
        if (!n) return err(args[0] ? `no existe «${args[0]}»` : "falta el archivo");
        if (n.kind === "folder") return err("usa «cd» para entrar en carpetas");
        const app = cmd === "code" ? "codigo" : FM_ASSOC[n.kind];
        if (!app) return err("no hay app asociada"); openApp(app, id); return [out([`Abriendo con ${fmApp(app).name}…`, T_C.mute])];
      }
      case "apps": return [...SYSTEM_APPS, ...pickedApps(p)].map((x) => out([x.name.padEnd(16), T_C.ok], [x.desc, T_C.mute]));
      case "theme": {
        const m = { claro: "light", oscuro: "dark", auto: "auto", light: "light", dark: "dark" }[args[0]];
        if (!m) return err("usa: theme claro | oscuro | auto"); set("mode", m); return [out([`Tema: ${args[0]}`, T_C.mute])];
      }
      case "ping": return p.wifiOn && p.network ? [out([`PING ${args[0] ?? "cairn.example"}: 4 paquetes, 0 % perdidos, ~18 ms (simulado)`, T_C.txt])] : err("la red no está disponible");
      case "notify": { if (!a.length) return err("uso: notify <título> [mensaje]"); window.dispatchEvent(new CustomEvent("cairn:notify", { detail: { app: "terminal", title: args[0], body: args.slice(1).join(" ") } })); return []; }
      case "sudo": return [out(["Buen intento. Aquí ya eres administrador.", T_C.warm])];
      case "tarn": return [out(["tarn (prototipo) — el compilador real no está en este escritorio.", T_C.mute])];
      case "neofetch": {
        const art = ["        ▲        ", "       ╱ ╲       ", "      ╱▔▔▔╲      ", "     ╱_____╲     ", "    ▁▁▁▁▁▁▁▁▁    ", "   ╱         ╲   ", "  ▔▔▔▔▔▔▔▔▔▔▔▔▔  "];
        const info = [[`${user}@cairn`, T_C.acc], ["─────────────", T_C.mute], ["SO       Cairn OS 0.1", T_C.txt], ["Núcleo   microkernel (Tarn)", T_C.txt], ["Shell    csh (prototipo)", T_C.txt], ["Tema     " + byId(MODES, p.mode).label, T_C.txt], ["Apps     " + (SYSTEM_APPS.length + pickedApps(p).length), T_C.txt], ["Red      " + (p.network ?? "sin conexión"), T_C.txt]];
        return art.map((l, i) => out([l, i < 3 ? T_C.warm : T_C.acc], ["  ", T_C.txt], info[i] ?? ["", T_C.txt])).concat([out(["", T_C.txt]), out([info[7][0], info[7][1]])]);
      }
      default: return [out([`${cmd}: comando no encontrado. Prueba «help».`, T_C.err])];
    }
  };
  const submit = () => {
    const raw = input;
    const prompt = out([`${user}@cairn`, T_C.ok], [":", T_C.mute], [shown(cwd), T_C.dir], ["$ ", T_C.mute], [raw, T_C.txt]);
    const res = run(raw);
    setHist((h) => (raw.trim() ? [...h, raw] : h)); setHi(-1); setInput("");
    setLines((l) => (res === "clear" ? [] : [...l, prompt, ...res]));
  };
  const complete = () => {
    const parts = input.split(/\s+/), last = parts[parts.length - 1], first = parts.length === 1;
    const cmds = ["help", "ls", "cd", "pwd", "cat", "mkdir", "touch", "rm", "mv", "cp", "echo", "tree", "open", "code", "apps", "neofetch", "theme", "date", "whoami", "uname", "history", "clear"];
    let pool, pre = "";
    if (first) pool = cmds; else { const [dp, part] = split(last); const dir = resolve(dp || (last.startsWith("/") ? "/" : ".")); if (!dir) return; pre = dp ? dp.replace(/\/$/, "") + "/" : ""; pool = kids(dir).map((n) => n.name + (n.kind === "folder" ? "/" : "")); last.length; parts[parts.length - 1] = ""; var base = part; }
    const word = first ? last : base, m = pool.filter((x) => x.toLowerCase().startsWith(word.toLowerCase()));
    if (m.length === 1) setInput(first ? m[0] + " " : [...parts.slice(0, -1), pre + m[0]].join(" "));
    else if (m.length > 1) setLines((l) => [...l, out([`${user}@cairn`, T_C.ok], [":", T_C.mute], [shown(cwd), T_C.dir], ["$ ", T_C.mute], [input, T_C.txt]), [[m.join("   "), T_C.mute]]]);
  };
  const onKey = (e) => {
    if (e.key === "Enter") { e.preventDefault(); submit(); }
    else if (e.key === "Tab") { e.preventDefault(); complete(); }
    else if (e.key === "ArrowUp" && !e.ctrlKey && !e.altKey) { e.preventDefault(); const i = hi < 0 ? hist.length - 1 : Math.max(0, hi - 1); if (hist[i] != null) { setHi(i); setInput(hist[i]); } }
    else if (e.key === "ArrowDown" && !e.ctrlKey && !e.altKey) { e.preventDefault(); if (hi < 0) return; const i = hi + 1; if (i >= hist.length) { setHi(-1); setInput(""); } else { setHi(i); setInput(hist[i]); } }
    else if (e.ctrlKey && e.key.toLowerCase() === "l") { e.preventDefault(); setLines([]); }
    else if (e.ctrlKey && e.key.toLowerCase() === "c" && inRef.current?.selectionStart === inRef.current?.selectionEnd) { e.preventDefault(); setLines((l) => [...l, [[`${user}@cairn`, T_C.ok], [":", T_C.mute], [shown(cwd), T_C.dir], ["$ ", T_C.mute], [input + "^C", T_C.txt]]]); setInput(""); }
  };
  useEffect(() => { endRef.current?.scrollIntoView({ block: "end" }); }, [lines]);
  useEffect(() => { inRef.current?.focus(); }, []);
  return (
    <div className="h-full flex flex-col" style={{ background: "linear-gradient(180deg, rgba(14,16,44,.86), rgba(10,12,34,.9))", color: T_C.txt, fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace" }} onClick={() => inRef.current?.focus()}>
      <TitleStrip height={40} lights={!compact}><span className="flex-1 text-center text-[12px] pr-20 truncate" style={{ color: T_C.mute }}>{user}@cairn: {shown(cwd)}</span></TitleStrip>
      <div className="scroll-y flex-1 min-h-0 px-4 pb-3 text-[13px] leading-[1.55]">
        {lines.map((l, i) => <div key={i} className="whitespace-pre-wrap break-words min-h-[1.55em]">{l.map(([t, c], j) => <span key={j} style={{ color: c }}>{t}</span>)}</div>)}
        <div className="flex items-baseline whitespace-pre">
          <span style={{ color: T_C.ok }}>{user}@cairn</span><span style={{ color: T_C.mute }}>:</span><span style={{ color: T_C.dir }}>{shown(cwd)}</span><span style={{ color: T_C.mute }}>$ </span>
          <input ref={inRef} value={input} onChange={(e) => setInput(e.target.value)} onKeyDown={onKey} aria-label="Línea de comandos" spellCheck="false" autoComplete="off" autoCapitalize="off"
            className="flex-1 min-w-0 bg-transparent outline-none border-0 p-0 caret-[#b8bcff]" style={{ color: T_C.txt, font: "inherit", boxShadow: "none", background: "transparent", height: "auto" }} />
        </div>
        <div ref={endRef} />
      </div>
    </div>
  );
}

/* ── Código ── */
const KW = new Set("fn let mut const struct enum impl trait match if else for in while loop return use pub mod spawn send recv cap async await break continue type as where self Self import export function class new from default try catch throw".split(" "));
const LIT = new Set(["true", "false", "null", "nil", "undefined", "None"]);
const langOf = (name) => { const e = name.split(".").pop().toLowerCase(); return { tarn: "Tarn", js: "JavaScript", jsx: "JavaScript", json: "JSON", md: "Markdown", css: "CSS", html: "HTML", txt: "Texto", sh: "Shell" }[e] ?? "Texto"; };
const TOK = /(\/\/.*|#.*|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`[^`]*`)|(\b\d[\d_.]*\b)|([A-Za-z_][A-Za-z0-9_]*)(?=\s*\()|([A-Za-z_][A-Za-z0-9_]*)|(->|=>|[{}()[\];:,.<>=+\-*/%&|!?])/g;
function hiLine(line, lang) {
  if (lang === "Texto") return line;
  if (lang === "Markdown") { if (/^#{1,6}\s/.test(line)) return <span style={{ color: "#8ab4ff", fontWeight: 600 }}>{line}</span>; if (/^\s*[-*]\s/.test(line)) return <><span style={{ color: "#ffb877" }}>{line.match(/^\s*[-*]/)[0]}</span>{line.replace(/^\s*[-*]/, "")}</>; return line; }
  const out = []; let last = 0, m, i = 0; TOK.lastIndex = 0;
  const hashOk = lang === "Shell" || lang === "Tarn" && false;
  while ((m = TOK.exec(line))) {
    if (m.index > last) out.push(line.slice(last, m.index));
    const [t, str, num, fn, id, pun] = m; let c = null;
    if (str) { if (str[0] === "#" && !hashOk && lang !== "Shell") { out.push(t); last = TOK.lastIndex; continue; } c = str[0] === "/" || str[0] === "#" ? "#7c82b8" : "#8fe0a8"; }
    else if (num) c = "#ffb877";
    else if (fn) c = KW.has(fn) ? "#c79bff" : "#8ab4ff";
    else if (id) c = KW.has(id) ? "#c79bff" : LIT.has(id) ? "#ffb877" : /^[A-Z]/.test(id) ? "#f4d27a" : null;
    else if (pun) c = "#9aa0d6";
    out.push(c ? <span key={i++} style={{ color: c }}>{t}</span> : t); last = TOK.lastIndex;
  }
  if (last < line.length) out.push(line.slice(last));
  return out;
}
function CodeApp({ p, compact, openApp }) {
  const { fs, launch } = useCtx();
  const files = useMemo(() => {
    const m = new Map(fs.nodes.map((n) => [n.id, n]));
    return fs.nodes.filter((n) => n.kind === "text" && !n.trashed && !isTrashedDeep(m, n.id)).map((n) => ({ ...n, dir: pathOf(m, n.parent).slice(1).map((x) => x.name).join("/") || "Inicio" }));
  }, [fs.nodes]);
  const [tabs, setTabs] = useState([]), [cur, setCur] = useState(null), [drafts, setDrafts] = useState({});
  const [cursor, setCursor] = useState([1, 1]), [toast, setToast] = useState(""), [side, setSide] = useState(!compact), [q, setQ] = useState("");
  const taRef = useRef(null), preRef = useRef(null);
  const openFile = (id) => { setTabs((t) => (t.includes(id) ? t : [...t, id])); setCur(id); };
  useLaunch("codigo", (id) => { if (fs.nodes.some((n) => n.id === id)) openFile(id); });
  useEffect(() => { if (launch?.id === "codigo" && launch.arg !== undefined) return; if (cur == null && !tabs.length && files.length) { const f = files.find((x) => x.name === "main.tarn") ?? files[0]; openFile(f.id); } }, [files.length]);
  const node = fs.nodes.find((n) => n.id === cur);
  const text = node ? drafts[cur] ?? node.content ?? "" : "";
  const dirty = (id) => drafts[id] !== undefined && drafts[id] !== fs.nodes.find((n) => n.id === id)?.content;
  const save = () => { if (!node || !dirty(cur)) return; fs.write(cur, drafts[cur]); setDrafts((d) => { const { [cur]: _, ...r } = d; return r; }); setToast("Guardado"); setTimeout(() => setToast(""), 1400); };
  const closeTab = (id) => { setTabs((t) => { const n = t.filter((x) => x !== id); if (cur === id) setCur(n[n.length - 1] ?? null); return n; }); setDrafts((d) => { const { [id]: _, ...r } = d; return r; }); };
  const lang = node ? langOf(node.name) : "Texto";
  const lines = text.split("\n");
  const upd = () => { const ta = taRef.current; if (!ta) return; const b = ta.value.slice(0, ta.selectionStart).split("\n"); setCursor([b.length, b[b.length - 1].length + 1]); };
  const onKey = (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") { e.preventDefault(); save(); }
    else if (e.key === "Tab") { e.preventDefault(); const ta = e.target, s = ta.selectionStart, v = ta.value.slice(0, s) + "  " + ta.value.slice(ta.selectionEnd); setDrafts((d) => ({ ...d, [cur]: v })); requestAnimationFrame(() => { ta.selectionStart = ta.selectionEnd = s + 2; }); }
  };
  const sync = () => { if (preRef.current && taRef.current) { preRef.current.scrollTop = taRef.current.scrollTop; preRef.current.scrollLeft = taRef.current.scrollLeft; } };
  const mono = { fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace", fontSize: 13, lineHeight: "21px", tabSize: 2 };
  const groups = useMemo(() => { const g = {}; files.filter((f) => norm_(f.name).includes(norm_(q))).forEach((f) => (g[f.dir] ??= []).push(f)); return Object.entries(g); }, [files, q]);
  return (
    <div className="h-full flex flex-col" style={{ ...DARK_VARS, background: "linear-gradient(180deg, rgba(16,18,46,.9), rgba(11,13,36,.94))", color: "#e8eaff" }}>
      <TitleStrip height={40} lights={!compact}>
        <button className="icon-btn" aria-label="Alternar explorador" onClick={() => setSide((s) => !s)} style={{ color: "#aeb3e6" }}><PanelLeft size={16} /></button>
        <span className="flex-1 text-center text-[12px] truncate pr-8" style={{ color: "#8f94c4" }}>{node ? node.name : "Código"}{node && dirty(cur) ? " ●" : ""}</span>
        <button className="btn btn-soft" style={{ height: 28, padding: "0 10px", fontSize: 12 }} disabled={!node || !dirty(cur)} onClick={save}><Save size={13} /> Guardar</button>
      </TitleStrip>
      <div className="flex-1 min-h-0 flex" style={{ borderTop: "1px solid rgba(255,255,255,.08)" }}>
        {side && (
          <aside className="flex-none w-[210px] flex flex-col" style={{ borderRight: "1px solid rgba(255,255,255,.08)", background: "rgba(255,255,255,.03)" }} aria-label="Explorador">
            <div className="p-2"><input className="field" style={{ height: 30, fontSize: 12, color: "#e8eaff", background: "rgba(255,255,255,.07)" }} placeholder="Buscar archivo" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Buscar archivo" /></div>
            <div className="scroll-y flex-1 pb-2">
              {groups.map(([d, fl]) => (
                <div key={d}><div className="px-3 pt-2 pb-1 text-[10.5px] uppercase tracking-wider truncate" style={{ color: "#7c82b8" }}>{d}</div>
                  {fl.map((f) => <button key={f.id} onClick={() => { openFile(f.id); if (compact) setSide(false); }} className="w-full flex items-center gap-2 px-3 h-[28px] text-left text-[12.5px] truncate" style={{ background: cur === f.id ? "rgba(138,180,255,.16)" : "transparent", color: cur === f.id ? "#fff" : "#c9cdf2" }}><FileCode size={13} style={{ color: f.name.endsWith(".tarn") ? "#f4d27a" : "#8ab4ff", flex: "none" }} /><span className="truncate">{f.name}</span></button>)}
                </div>
              ))}
              {!groups.length && <p className="px-3 py-4 text-[12px]" style={{ color: "#7c82b8" }}>Sin resultados.</p>}
            </div>
          </aside>
        )}
        <div className="flex-1 min-w-0 flex flex-col">
          <div className="flex-none flex overflow-x-auto" style={{ height: 34, borderBottom: "1px solid rgba(255,255,255,.08)" }} role="tablist">
            {tabs.map((id) => { const n = fs.nodes.find((x) => x.id === id); if (!n) return null; return (
              <div key={id} role="tab" aria-selected={cur === id} className="group flex items-center gap-2 pl-3 pr-1.5 text-[12px] cursor-default flex-none" onClick={() => setCur(id)} style={{ background: cur === id ? "rgba(255,255,255,.08)" : "transparent", color: cur === id ? "#fff" : "#9aa0d6", boxShadow: cur === id ? "inset 0 -2px 0 #8ab4ff" : "none" }}>
                <span>{n.name}</span><button className="grid place-items-center rounded w-5 h-5 hover:bg-white/10" aria-label={`Cerrar ${n.name}`} onClick={(e) => { e.stopPropagation(); closeTab(id); }}>{dirty(id) ? <span className="w-2 h-2 rounded-full bg-[#8ab4ff]" /> : <X size={12} />}</button>
              </div>); })}
          </div>
          {node ? (
            <div className="relative flex-1 min-h-0 flex">
              <div className="flex-none text-right select-none overflow-hidden pt-3 pr-3 pl-3" style={{ ...mono, color: "#5d6399", minWidth: 48 }} aria-hidden="true">
                <div style={{ transform: `translateY(${-(taRef.current?.scrollTop ?? 0)}px)` }}>{lines.map((_, i) => <div key={i} style={{ color: i + 1 === cursor[0] ? "#b8bcff" : undefined }}>{i + 1}</div>)}</div>
              </div>
              <div className="relative flex-1 min-w-0">
                <pre ref={preRef} aria-hidden="true" className="absolute inset-0 m-0 pt-3 pb-3 pr-4 overflow-hidden whitespace-pre" style={{ ...mono, pointerEvents: "none" }}>{lines.map((l, i) => <div key={i} style={{ background: i + 1 === cursor[0] ? "rgba(255,255,255,.05)" : undefined }}>{hiLine(l, lang)}{"\n".slice(0, 0) || (l === "" ? " " : "")}</div>)}</pre>
                <textarea key={cur} ref={taRef} value={text} onChange={(e) => { setDrafts((d) => ({ ...d, [cur]: e.target.value })); }} onKeyDown={onKey} onKeyUp={upd} onClick={upd} onSelect={upd} onScroll={sync} spellCheck="false" wrap="off" aria-label="Editor de código"
                  className="absolute inset-0 w-full h-full resize-none bg-transparent outline-none border-0 pt-3 pb-3 pr-4 overflow-auto whitespace-pre" style={{ ...mono, color: "transparent", caretColor: "#b8bcff", WebkitTextFillColor: "transparent" }} />
              </div>
              {toast && <div className="absolute right-4 bottom-3 px-3 h-8 rounded-full grid place-items-center text-[12px]" style={{ background: "rgba(126,224,161,.18)", color: "#7ee0a1", boxShadow: "0 0 0 1px rgba(126,224,161,.35)" }}>{toast}</div>}
            </div>
          ) : <div className="flex-1 grid place-items-center text-[13px]" style={{ color: "#7c82b8" }}>Abre un archivo del explorador</div>}
          <div className="flex-none flex items-center gap-4 px-3 text-[11.5px]" style={{ height: 26, borderTop: "1px solid rgba(255,255,255,.08)", color: "#8f94c4", background: "rgba(255,255,255,.03)" }}>
            <span>Ln {cursor[0]}, Col {cursor[1]}</span><span>{lines.length} líneas</span><span className="flex-1" /><span>{lang}{lang === "Tarn" ? " (sintaxis ilustrativa)" : ""}</span><span>UTF‑8</span>
            <button className="hover:text-white" onClick={() => openApp("terminal")}>Terminal</button>
          </div>
        </div>
      </div>
    </div>
  );
}

/* ── Fotos ── */
function PhotoArt({ n, className = "absolute inset-0 w-full h-full" }) {
  if (n.art === "cairn") return <div className={`${className} grid place-items-center`} style={{ background: "linear-gradient(150deg,#2a2d7a,#14163f)" }}><CairnMark size={140} /></div>;
  return <Wallpaper id={n.wp ?? "lago"} portrait={n.crop} className={className} />;
}
const PH_ADJ0 = { bright: 100, contrast: 100, sat: 100, sepia: 0 };
const Btn = ({ icon: I, label, on, ...r }) => <button className="icon-btn" aria-label={label} title={label} style={{ color: on ? "var(--accent-text)" : "#d6d9ff", background: on ? "var(--accent-soft)" : undefined }} {...r}><I size={16} /></button>;
function PhotosApp({ p, compact }) {
  const { fs } = useCtx();
  const m = useMemo(() => new Map(fs.nodes.map((n) => [n.id, n])), [fs.nodes]);
  const imgs = useMemo(() => fs.nodes.filter((n) => n.kind === "image" && !n.trashed && !isTrashedDeep(m, n.id)).sort((a, b) => b.mtime - a.mtime), [fs.nodes]);
  const [cur, setCur] = useState(null), [favs, setFavs] = useState(() => new Set(["i1"])), [filter, setFilter] = useState("all");
  const [z, setZ] = useState(1), [pan, setPan] = useState([0, 0]), [rot, setRot] = useState(0), [flip, setFlip] = useState(false);
  const [adj, setAdj] = useState(PH_ADJ0), [edit, setEdit] = useState(false), [info, setInfo] = useState(false), [show, setShow] = useState(false), [toast, setToast] = useState("");
  const drag = useRef(null);
  const reset = () => { setZ(1); setPan([0, 0]); setRot(0); setFlip(false); setAdj(PH_ADJ0); };
  const openImg = (id) => { reset(); setCur(id); };
  useLaunch("fotos", (id) => { if (m.get(id)?.kind === "image") openImg(id); });
  const list = filter === "fav" ? imgs.filter((i) => favs.has(i.id)) : imgs;
  const idx = imgs.findIndex((i) => i.id === cur), n = imgs[idx];
  const go = (d) => { if (!imgs.length) return; openImg(imgs[(idx + d + imgs.length) % imgs.length].id); };
  const flash = (t) => { setToast(t); setTimeout(() => setToast(""), 1600); };
  useEffect(() => { if (!show) return; const t = setInterval(() => go(1), 2600); return () => clearInterval(t); }, [show, idx]);
  useEffect(() => {
    if (!n) return;
    const k = (e) => { if (e.target.tagName === "INPUT") return; if (e.key === "ArrowRight") go(1); else if (e.key === "ArrowLeft") go(-1); else if (e.key === "+" || e.key === "=") setZ((v) => Math.min(6, v * 1.25)); else if (e.key === "-") setZ((v) => Math.max(1, v / 1.25)); else if (e.key === "0") { setZ(1); setPan([0, 0]); } else if (e.key === "Escape" && show) setShow(false); };
    window.addEventListener("keydown", k); return () => window.removeEventListener("keydown", k);
  });
  const filt = `brightness(${adj.bright}%) contrast(${adj.contrast}%) saturate(${adj.sat}%) sepia(${adj.sepia}%)`;
  const changed = JSON.stringify(adj) !== JSON.stringify(PH_ADJ0) || rot || flip;
  const dark = { ...DARK_VARS, background: "linear-gradient(180deg, rgba(14,16,40,.92), rgba(9,11,30,.95))", color: "#e8eaff" };
  if (!n) return (
    <div className="h-full flex flex-col" style={{ ...dark }}>
      <TitleStrip height={50} lights={!compact}>
        <b className="text-[15px]">Fotos</b><span className="ml-3 text-[12px]" style={{ color: "#8f94c4" }}>{imgs.length} imágenes</span><span className="flex-1" />
        <div className="segmented dense" style={{ width: 190 }} role="group" aria-label="Filtro">{[["all", "Todas"], ["fav", "Favoritas"]].map(([id, l]) => <button key={id} aria-pressed={filter === id} onClick={() => setFilter(id)} className={filter === id ? "on" : ""}>{l}</button>)}</div>
      </TitleStrip>
      <div className="scroll-y flex-1 p-4 pt-1 grid gap-3 content-start" style={{ gridTemplateColumns: "repeat(auto-fill,minmax(168px,1fr))" }}>
        {list.map((i) => (
          <button key={i.id} onClick={() => openImg(i.id)} className="group relative rounded-xl overflow-hidden text-left" style={{ aspectRatio: "4/3", boxShadow: "0 0 0 1px rgba(255,255,255,.14), 0 10px 22px -12px rgba(0,0,0,.6)" }} aria-label={`Abrir ${i.name}`}>
            <div className="absolute inset-0 pointer-events-none transition-transform duration-300 group-hover:scale-105"><PhotoArt n={i} /></div>
            <span className="absolute inset-x-0 bottom-0 px-2.5 pt-6 pb-1.5 text-[11.5px] truncate text-white" style={{ background: "linear-gradient(transparent, rgba(0,0,0,.6))" }}>{i.name}</span>
            {favs.has(i.id) && <Heart size={14} fill="#ff7a90" color="#ff7a90" className="absolute top-2 right-2" />}
          </button>
        ))}
        {!list.length && <p className="col-span-full text-center py-16 text-[13px]" style={{ color: "#7c82b8" }}>{filter === "fav" ? "Aún no tienes favoritas. Abre una foto y toca el corazón." : "No hay imágenes en el sistema."}</p>}
      </div>
    </div>
  );
  return (
    <div className="h-full flex flex-col" style={{ ...dark, background: show ? "#05060f" : dark.background }}>
      {!show && <TitleStrip height={46} lights={!compact}>
        <Btn icon={ArrowLeft} label="Volver a la galería" onClick={() => { setCur(null); setShow(false); }} />
        <span className="flex-1 text-center text-[12.5px] truncate px-2">{n.name}<span style={{ color: "#7c82b8" }}> · {idx + 1} de {imgs.length}</span></span>
        <Btn icon={ZoomOut} label="Alejar" onClick={() => { setZ((v) => Math.max(1, v / 1.25)); }} /><span className="text-[11px] w-9 text-center num" style={{ color: "#8f94c4" }}>{Math.round(z * 100)}%</span><Btn icon={ZoomIn} label="Acercar" onClick={() => setZ((v) => Math.min(6, v * 1.25))} />
        <Btn icon={RotateCw} label="Girar" onClick={() => setRot((r) => r + 90)} /><Btn icon={FlipHorizontal} label="Voltear" on={flip} onClick={() => setFlip((f) => !f)} />
        <Btn icon={Heart} label="Favorita" on={favs.has(n.id)} onClick={() => setFavs((s) => { const x = new Set(s); x.has(n.id) ? x.delete(n.id) : x.add(n.id); return x; })} />
        <Btn icon={SlidersHorizontal} label="Ajustes de imagen" on={edit} onClick={() => setEdit((e) => !e)} /><Btn icon={Info} label="Información" on={info} onClick={() => setInfo((e) => !e)} /><Btn icon={Play} label="Presentación" onClick={() => { setShow(true); reset(); }} />
      </TitleStrip>}
      <div className="flex-1 min-h-0 flex">
        <div className="relative flex-1 min-w-0 overflow-hidden" style={{ cursor: z > 1 ? "grab" : "default", touchAction: "none" }}
          onWheel={(e) => { setZ((v) => Math.min(6, Math.max(1, v * (e.deltaY < 0 ? 1.1 : 1 / 1.1)))); }}
          onDoubleClick={() => { setZ((v) => (v > 1 ? 1 : 2.2)); setPan([0, 0]); }}
          onPointerDown={(e) => { if (z > 1) { drag.current = [e.clientX - pan[0], e.clientY - pan[1]]; e.currentTarget.setPointerCapture(e.pointerId); } }}
          onPointerMove={(e) => { if (drag.current) setPan([e.clientX - drag.current[0], e.clientY - drag.current[1]]); }}
          onPointerUp={() => { drag.current = null; }}>
          <AnimatePresence mode="popLayout" initial={false}>
            <motion.div key={n.id} className="absolute inset-0 grid place-items-center p-5" initial={{ opacity: 0, scale: .96 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 1.02 }} transition={{ duration: .3 }}>
              <div className="relative rounded-lg overflow-hidden" style={{ height: "100%", aspectRatio: n.crop ? "430/900" : "16/9", maxWidth: "100%", transform: `translate(${pan[0]}px,${pan[1]}px) scale(${z}) rotate(${rot}deg) scaleX(${flip ? -1 : 1})`, transition: drag.current ? "none" : "transform .25s ease", filter: filt, boxShadow: "0 24px 60px -20px rgba(0,0,0,.7)" }}>
                <PhotoArt n={n} />
              </div>
            </motion.div>
          </AnimatePresence>
          {!compact && <>
            <button className="absolute left-3 top-1/2 -translate-y-1/2 icon-btn" style={{ background: "rgba(0,0,0,.35)", color: "#fff" }} aria-label="Anterior" onClick={(e) => { e.stopPropagation(); go(-1); }} onPointerDown={(e) => e.stopPropagation()}><ChevronLeft size={18} /></button>
            <button className="absolute right-3 top-1/2 -translate-y-1/2 icon-btn" style={{ background: "rgba(0,0,0,.35)", color: "#fff" }} aria-label="Siguiente" onClick={(e) => { e.stopPropagation(); go(1); }} onPointerDown={(e) => e.stopPropagation()}><ChevronRight size={18} /></button></>}
          {show && <button className="absolute top-3 right-3 btn btn-soft" onClick={(e) => { e.stopPropagation(); setShow(false); }} onPointerDown={(e) => e.stopPropagation()}><Pause size={14} /> Salir</button>}
          {toast && <div className="absolute left-1/2 -translate-x-1/2 bottom-4 px-3 h-8 rounded-full grid place-items-center text-[12px]" style={{ background: "rgba(126,224,161,.2)", color: "#7ee0a1", boxShadow: "0 0 0 1px rgba(126,224,161,.35)" }}>{toast}</div>}
        </div>
        {!show && (edit || info) && (
          <aside className="flex-none w-[236px] p-4 scroll-y text-[12.5px]" style={{ borderLeft: "1px solid rgba(255,255,255,.08)", background: "rgba(255,255,255,.03)" }} aria-label="Panel lateral">
            {edit && <>
              <b className="text-[13px]">Ajustes de imagen</b>
              {[["bright", "Brillo", 50, 150], ["contrast", "Contraste", 50, 150], ["sat", "Saturación", 0, 200], ["sepia", "Sepia", 0, 100]].map(([k, l, lo, hi]) => (
                <label key={k} className="block mt-3"><span className="flex justify-between mb-1" style={{ color: "#aeb3e6" }}><span>{l}</span><span className="num">{adj[k]}</span></span><input type="range" className="w-full" style={{ accentColor: "var(--accent)" }} min={lo} max={hi} value={adj[k]} aria-label={l} onChange={(e) => setAdj((a) => ({ ...a, [k]: +e.target.value }))} /></label>))}
              <div className="flex flex-col gap-2 mt-4"><button className="btn btn-soft" disabled={!changed} onClick={reset}>Restablecer</button><button className="btn btn-primary" disabled={!changed} onClick={() => { fs.copy([n.id], n.parent); flash("Copia guardada (prototipo: la imagen original no cambia)"); }}>Guardar copia</button></div>
            </>}
            {info && <div className={edit ? "mt-6" : ""}>
              <b className="text-[13px]">Información</b>
              {[["Nombre", n.name], ["Tamaño", fmtBytes(n.size ?? 0)], ["Modificada", fmtWhen(n.mtime, p)], ["Ubicación", "~/" + pathOf(m, n.parent).slice(1).map((x) => x.name).join("/")], ["Formato", n.name.split(".").pop().toUpperCase()], ["Resolución", n.crop ? "1170 × 2532" : "3840 × 2160"]].map(([k, v]) => <div key={k} className="mt-2.5"><div style={{ color: "#7c82b8" }}>{k}</div><div className="break-words">{v}</div></div>)}
            </div>}
          </aside>)}
      </div>
      {!show && <div className="flex-none flex gap-2 px-3 py-2 overflow-x-auto" style={{ borderTop: "1px solid rgba(255,255,255,.08)" }} aria-label="Tira de imágenes">
        {imgs.map((i) => <button key={i.id} aria-label={i.name} onClick={() => openImg(i.id)} className="relative flex-none rounded-md overflow-hidden [&_svg]:pointer-events-none" style={{ width: 62, height: 44, opacity: i.id === n.id ? 1 : .55, boxShadow: i.id === n.id ? "0 0 0 2px var(--accent)" : "0 0 0 1px rgba(255,255,255,.14)", transition: "opacity .2s" }}><PhotoArt n={i} /></button>)}
      </div>}
    </div>
  );
}

/* ── Navegador ── */
const HOME = "cairn://inicio";
const SITES = {
  "cairn.example": { title: "Cairn OS — sistema operativo", hue: "#5b8df5", h: "Un sistema pequeño, claro y tuyo.", body: ["Cairn OS corre sobre un microkernel escrito en Tarn. Cada servicio vive aislado y se comunica por mensajes.", "Esta página es de ejemplo: el prototipo no se conecta a internet."], links: ["tarn.example/docs", "noticias.example"] },
  "tarn.example/docs": { title: "Tarn — documentación", hue: "#f0883e", h: "Guía rápida de Tarn", body: ["Tarn es un lenguaje de sistemas pensado para núcleos pequeños y verificables.", "Contenido ilustrativo: la sintaxis y las funciones mostradas en el prototipo no son definitivas."], links: ["cairn.example"], code: "fn main() {\n  let msg = \"hola\"\n  send(ipc, msg)\n}" },
  "noticias.example": { title: "Noticias de ejemplo", hue: "#e5565f", h: "Titulares de ejemplo", body: ["Todo lo que ves aquí es contenido ficticio para probar el diseño del navegador.", "Un microkernel gana adeptos entre los aficionados al software ligero (ficticio).", "El tiempo seguirá cambiante durante el fin de semana (ficticio)."], links: ["cairn.example"] },
};
const DEF_MARKS = [["Cairn", "cairn.example"], ["Docs de Tarn", "tarn.example/docs"], ["Noticias", "noticias.example"]];
const normUrl = (s) => { const t = s.trim(); if (!t) return HOME; if (t.startsWith("cairn://")) return t; if (/\s/.test(t) || !/\./.test(t)) return "buscar:" + t; return t.replace(/^https?:\/\//, "").replace(/\/$/, ""); };
const showUrl = (u) => (u.startsWith("buscar:") ? "buscar · " + u.slice(7) : u === HOME ? "" : u);
const Ib = ({ icon: I, label, ...r }) => <button className="icon-btn" aria-label={label} title={label} {...r}><I size={16} /></button>;
const SearchBox = ({ big, nav }) => <form className="w-full max-w-[520px]" onSubmit={(e) => { e.preventDefault(); nav(e.currentTarget.q.value); }}><div className="field flex items-center gap-2" style={{ height: big ? 46 : 38, borderRadius: 999, paddingLeft: 16 }}><Search size={16} className="muted" /><input name="q" aria-label="Buscar en la web" placeholder="Busca o escribe una dirección" className="flex-1 bg-transparent outline-none border-0 text-[14px]" /></div></form>;
const Link = ({ to, nav, children, className = "" }) => <button className={`text-left ${className}`} onClick={() => nav(to)}>{children}</button>;
function BrowserApp({ p, compact }) {
  const [tabs, setTabs] = useState([{ id: 1, h: [HOME], i: 0 }]), [cur, setCur] = useState(1), [marks, setMarks] = useState(DEF_MARKS), [addr, setAddr] = useState(""), [loading, setLoading] = useState(false);
  const nid = useRef(2), inRef = useRef(null);
  const tab = tabs.find((t) => t.id === cur) ?? tabs[0], url = tab.h[tab.i];
  const online = !!(p.wifiOn && p.network);
  useEffect(() => { setAddr(showUrl(url)); }, [url, cur]);
  const blip = () => { setLoading(true); setTimeout(() => setLoading(false), 450); };
  const nav = (raw) => { const u = normUrl(raw); setTabs((ts) => ts.map((t) => (t.id === tab.id ? { ...t, h: [...t.h.slice(0, t.i + 1), u], i: t.i + 1 } : t))); blip(); };
  const step = (d) => { setTabs((ts) => ts.map((t) => (t.id === tab.id ? { ...t, i: Math.max(0, Math.min(t.h.length - 1, t.i + d)) } : t))); blip(); };
  const newTab = () => { const id = nid.current++; setTabs((t) => [...t, { id, h: [HOME], i: 0 }]); setCur(id); setTimeout(() => inRef.current?.focus(), 50); };
  const closeTab = (id) => { if (tabs.length === 1) { setTabs([{ id: nid.current++, h: [HOME], i: 0 }]); setCur(nid.current - 1); return; } const n = tabs.filter((t) => t.id !== id); setTabs(n); if (cur === id) setCur(n[n.length - 1].id); };
  const marked = marks.some(([, u]) => u === url), site = SITES[url];
  const title = (t) => { const u = t.h[t.i]; return u === HOME ? "Inicio" : u.startsWith("buscar:") ? u.slice(7) : SITES[u]?.title ?? u; };
  const toggleMark = () => setMarks((m) => (marked ? m.filter(([, u]) => u !== url) : [...m, [title(tab), url]]));
  
  let page;
  const q = url.startsWith("buscar:") ? url.slice(7) : null;
  if (url === HOME) page = (
    <div className="min-h-full grid place-items-center p-6"><div className="w-full max-w-[640px] flex flex-col items-center gap-7">
      <div className="flex flex-col items-center gap-2"><CairnMark size={54} /><h1 className="text-[26px] font-semibold tracking-tight">Navegador Cairn</h1></div>
      <SearchBox big nav={nav} />
      <div className="grid grid-cols-3 @md:grid-cols-4 gap-3 w-full">{marks.map(([t, u]) => <button key={u} onClick={() => nav(u)} className="card flex flex-col items-center gap-2 p-3 rounded-2xl"><span className="grid place-items-center w-10 h-10 rounded-xl text-white font-semibold" style={{ background: SITES[u]?.hue ?? "var(--accent)" }}>{t[0]}</span><span className="text-[12px] truncate max-w-full">{t}</span></button>)}</div>
      {!online && <p className="muted text-[12px] flex items-center gap-1.5"><WifiOff size={13} /> Sin conexión: solo funcionan las páginas internas.</p>}
    </div></div>);
  else if (!online) page = <Msg icon={WifiOff} h="Sin conexión" t="Conéctate a una red Wi‑Fi desde Ajustes para abrir páginas." act={<button className="btn btn-primary" onClick={() => nav(HOME)}>Ir al inicio</button>} />;
  else if (q != null) page = (
    <div className="max-w-[640px] mx-auto p-6 flex flex-col gap-5"><SearchBox nav={nav} /><p className="muted text-[12px]">Resultados de ejemplo para «{q}» — el prototipo no busca en internet.</p>
      {[["Cairn OS — sistema operativo", "cairn.example", "Un sistema pequeño, claro y tuyo, sobre un microkernel."], ["Tarn — documentación", "tarn.example/docs", "Guía rápida del lenguaje de sistemas."], ["Noticias de ejemplo", "noticias.example", "Titulares ficticios para probar el diseño."]].map(([t, u, d]) => <div key={u}><div className="muted text-[11.5px]">{u}</div><Link nav={nav} to={u} className="text-[16px] font-medium" ><span style={{ color: "var(--accent-text)" }}>{t}</span></Link><p className="text-[13px] muted">{d}</p></div>)}</div>);
  else if (site) page = (
    <article className="max-w-[640px] mx-auto p-6 flex flex-col gap-4"><div className="rounded-2xl p-6 text-white" style={{ background: `linear-gradient(140deg, ${site.hue}, color-mix(in srgb, ${site.hue} 40%, #14163f))` }}><div className="text-[12px] opacity-80">{url}</div><h1 className="text-[24px] font-semibold mt-1">{site.h}</h1></div>
      {site.body.map((b, i) => <p key={i} className="text-[14px] leading-relaxed">{b}</p>)}
      {site.code && <pre className="rounded-xl p-4 text-[12.5px] overflow-auto" style={{ background: "rgba(14,16,44,.9)", color: "#e8eaff", fontFamily: "ui-monospace,Menlo,monospace" }}>{site.code}</pre>}
      <div className="flex gap-2 flex-wrap">{site.links.map((l) => <button key={l} className="btn btn-soft" onClick={() => nav(l)}>{l}</button>)}</div></article>);
  else page = <Msg icon={Globe} h="No se pudo cargar la página" t={`«${url}» no existe en este prototipo. Prueba con cairn.example, tarn.example/docs o noticias.example.`} act={<button className="btn btn-primary" onClick={() => nav(HOME)}>Ir al inicio</button>} />;
  return (
    <div className="h-full flex flex-col @container" style={{ background: "var(--surface)" }}>
      <TitleStrip height={40} lights={!compact} className="gap-1 pr-2">
        <div className="flex gap-1 min-w-0 overflow-x-auto" role="tablist">
          {tabs.map((t) => <div key={t.id} role="tab" aria-selected={t.id === cur} onClick={() => setCur(t.id)} className="flex items-center gap-2 pl-3 pr-1 h-[30px] rounded-lg text-[12px] flex-none max-w-[170px]" style={{ background: t.id === cur ? "var(--card-hover)" : "transparent", boxShadow: t.id === cur ? "0 0 0 1px var(--line)" : "none" }}><span className="truncate">{title(t)}</span><button className="icon-btn" style={{ width: 20, height: 20 }} aria-label="Cerrar pestaña" onClick={(e) => { e.stopPropagation(); closeTab(t.id); }}><X size={11} /></button></div>)}
        </div>
        <Ib icon={Plus} label="Nueva pestaña" onClick={newTab} />
      </TitleStrip>
      <div className="flex-none flex items-center gap-1 px-2 pb-2" style={{ borderBottom: "1px solid var(--line)" }}>
        <Ib icon={ChevronLeft} label="Atrás" disabled={tab.i === 0} onClick={() => step(-1)} /><Ib icon={ChevronRight} label="Adelante" disabled={tab.i >= tab.h.length - 1} onClick={() => step(1)} /><Ib icon={RefreshCw} label="Recargar" onClick={blip} /><Ib icon={Home} label="Inicio" onClick={() => nav(HOME)} />
        <form className="flex-1 min-w-0" onSubmit={(e) => { e.preventDefault(); nav(addr); }}><div className="field flex items-center gap-2" style={{ height: 32, borderRadius: 999, paddingLeft: 12 }}>{url.startsWith("cairn://") || !online ? <Lock size={13} className="muted" /> : <ShieldCheck size={13} style={{ color: "#1fa971" }} />}<input ref={inRef} value={addr} onChange={(e) => setAddr(e.target.value)} onFocus={(e) => e.target.select()} aria-label="Barra de direcciones" placeholder="Busca o escribe una dirección" className="flex-1 min-w-0 bg-transparent outline-none border-0 text-[13px]" /></div></form>
        <Ib icon={Star} label={marked ? "Quitar de marcadores" : "Añadir a marcadores"} onClick={toggleMark} style={marked ? { color: "#e7b043" } : undefined} />
      </div>
      <div className="relative h-[2px] flex-none overflow-hidden">{loading && <motion.div className="absolute inset-y-0 left-0" style={{ background: "var(--accent)" }} initial={{ width: "0%" }} animate={{ width: "100%" }} transition={{ duration: .45 }} />}</div>
      <div className="scroll-y flex-1 min-h-0">{page}</div>
    </div>
  );
}
function Msg({ icon: I, h, t, act }) { return <div className="min-h-full grid place-items-center p-8 text-center"><div className="flex flex-col items-center gap-3 max-w-[380px]"><span className="grid place-items-center w-14 h-14 rounded-2xl" style={{ background: "var(--accent-soft)", color: "var(--accent-text)" }}><I size={26} /></span><h2 className="text-[18px] font-semibold">{h}</h2><p className="muted text-[13px]">{t}</p>{act}</div></div>; }

/* ── Notas ── */
function NotesApp({ p, compact }) {
  const [notes, setNotes] = useState(() => { try { const r = JSON.parse(localStorage.getItem("cairn.notes")); if (Array.isArray(r) && r.length) return r; } catch {} return [{ id: 1, t: "Bienvenido a Notas", b: "Escribe aquí. Se guarda solo en este navegador.\n\n- Crea notas con +\n- Busca arriba\n- Fija las importantes", pin: true, at: Date.now() }, { id: 2, t: "Ideas para Cairn", b: "Servicios del microkernel por mensajes.\nProbar un tema oscuro con acento verde.", pin: false, at: Date.now() - 36e5 }]; });
  const [sel, setSel] = useState(notes[0]?.id), [q, setQ] = useState(""), [list, setList] = useState(true);
  useEffect(() => { try { localStorage.setItem("cairn.notes", JSON.stringify(notes)); } catch {} }, [notes]);
  const cur = notes.find((n) => n.id === sel);
  const upd = (patch) => setNotes((ns) => ns.map((n) => (n.id === sel ? { ...n, ...patch, at: Date.now() } : n)));
  const add = () => { const id = Date.now(); setNotes((n) => [{ id, t: "", b: "", pin: false, at: id }, ...n]); setSel(id); setList(false); };
  const del = () => { const rest = notes.filter((n) => n.id !== sel); setNotes(rest); setSel(rest[0]?.id); };
  const shown = notes.filter((n) => norm_(n.t + n.b).includes(norm_(q))).sort((a, b) => (b.pin - a.pin) || b.at - a.at);
  const showList = !compact || list;
  return (
    <div className="h-full flex flex-col" style={{ background: "var(--surface)" }}>
      <TitleStrip height={46} lights={!compact}><b className="text-[14px]">Notas</b><span className="flex-1" />
        <button className="icon-btn" aria-label="Nueva nota" onClick={add}><Plus size={16} /></button>
        <button className="icon-btn" aria-label={cur?.pin ? "Desfijar" : "Fijar"} disabled={!cur} onClick={() => upd({ pin: !cur.pin })} style={cur?.pin ? { color: "var(--accent-text)" } : undefined}><Pin size={16} /></button>
        <button className="icon-btn" aria-label="Eliminar nota" disabled={!cur} onClick={del}><Trash2 size={16} /></button>
      </TitleStrip>
      <div className="flex-1 min-h-0 flex" style={{ borderTop: "1px solid var(--line)" }}>
        {showList && <aside className={`${compact ? "flex-1" : "w-[230px] flex-none"} flex flex-col`} style={{ borderRight: "1px solid var(--line)", background: "var(--side)" }}>
          <div className="p-2"><input className="field" style={{ height: 32, fontSize: 12.5 }} placeholder="Buscar" aria-label="Buscar notas" value={q} onChange={(e) => setQ(e.target.value)} /></div>
          <div className="scroll-y flex-1 px-2 pb-2 flex flex-col gap-1">
            {shown.map((n) => <button key={n.id} onClick={() => { setSel(n.id); setList(false); }} className="text-left rounded-xl px-3 py-2" style={{ background: sel === n.id ? "var(--accent-soft)" : "transparent" }}>
              <div className="flex items-center gap-1.5 text-[13px] font-medium truncate">{n.pin && <Pin size={11} />}<span className="truncate">{n.t || "Sin título"}</span></div>
              <div className="muted text-[11.5px] truncate">{fmtWhen(n.at, p)} · {n.b.split("\n")[0] || "Sin texto"}</div></button>)}
            {!shown.length && <p className="muted text-[12px] p-3">Sin notas.</p>}
          </div></aside>}
        {(!compact || !list) && (cur ? <div className="flex-1 min-w-0 flex flex-col p-5 gap-2">
          {compact && <button className="btn btn-soft self-start" onClick={() => setList(true)}><ChevronLeft size={14} /> Notas</button>}
          <input value={cur.t} onChange={(e) => upd({ t: e.target.value })} placeholder="Título" aria-label="Título" className="bg-transparent outline-none border-0 text-[22px] font-semibold" />
          <textarea value={cur.b} onChange={(e) => upd({ b: e.target.value })} placeholder="Escribe algo…" aria-label="Contenido" className="flex-1 resize-none bg-transparent outline-none border-0 text-[14px] leading-relaxed" />
          <span className="muted text-[11px]">{cur.b.split(/\s+/).filter(Boolean).length} palabras · editada {fmtWhen(cur.at, p)}</span>
        </div> : <div className="flex-1 grid place-items-center muted text-[13px]">Crea una nota con +</div>)}
      </div>
    </div>
  );
}

/* ── Calculadora ── */
function CalcApp({ compact }) {
  const [expr, setExpr] = useState(""), [res, setRes] = useState(""), [hist, setHist] = useState([]), [showH, setShowH] = useState(false);
  const calc = (s) => { const t = s.replace(/×/g, "*").replace(/÷/g, "/").replace(/−/g, "-").replace(/,/g, ".").replace(/(\d+(?:\.\d+)?)%/g, "($1/100)"); if (!/^[\d+\-*/().\s]+$/.test(t) || !t.trim()) return null; try { const v = Function(`"use strict";return (${t})`)(); return Number.isFinite(v) ? +v.toPrecision(12) : null; } catch { return null; } };
  const live = calc(expr);
  const press = (k) => {
    if (k === "C") { setExpr(""); setRes(""); }
    else if (k === "⌫") setExpr((e) => e.slice(0, -1));
    else if (k === "=") { const v = calc(expr); if (v == null) { setRes("Error"); return; } setHist((h) => [[expr, v], ...h].slice(0, 20)); setExpr(String(v).replace(".", ",")); setRes(""); }
    else setExpr((e) => (res === "Error" ? "" : e) + k);
  };
  useEffect(() => { setRes(live == null ? (res === "Error" ? "Error" : "") : String(live).replace(".", ",")); }, [expr]);
  useEffect(() => {
    const f = (e) => { if (e.target.tagName === "INPUT" || e.target.tagName === "TEXTAREA") return; const m = { "*": "×", "/": "÷", "-": "−", Enter: "=", Backspace: "⌫", Escape: "C", ".": ",", ",": "," }; const k = m[e.key] ?? e.key; if (/^[\d+−×÷=⌫C,%()]$/.test(k)) { e.preventDefault(); press(k); } };
    window.addEventListener("keydown", f); return () => window.removeEventListener("keydown", f);
  });
  const keys = ["C", "(", ")", "÷", "7", "8", "9", "×", "4", "5", "6", "−", "1", "2", "3", "+", "%", "0", ",", "="];
  return (
    <div className="h-full flex flex-col relative" style={{ background: "var(--surface)" }}>
      <TitleStrip height={44} lights={!compact}><span className="flex-1" /><button className="icon-btn" aria-label="Historial" onClick={() => setShowH((s) => !s)}><Clock size={16} /></button></TitleStrip>
      <div className="flex-none px-5 pb-3 text-right min-h-[96px] flex flex-col justify-end"><div className="muted text-[15px] num truncate min-h-[22px]">{res && expr ? expr : ""}</div><div className="font-display text-[38px] font-semibold num truncate" aria-live="polite">{res || expr || "0"}</div></div>
      <div className="flex-1 min-h-0 grid grid-cols-4 gap-2 p-3">{keys.map((k) => <button key={k} onClick={() => press(k)} aria-label={k} className="rounded-2xl text-[19px] font-medium transition active:scale-95" style={k === "=" ? { background: "var(--accent)", color: "#fff" } : /[÷×−+]/.test(k) ? { background: "var(--accent-soft)", color: "var(--accent-text)" } : k === "C" ? { background: "rgba(229,86,95,.16)", color: "#e5565f" } : { background: "var(--card)", boxShadow: "inset 0 0 0 1px var(--line)" }}>{k}</button>)}</div>
      <AnimatePresence>{showH && <motion.div initial={{ y: "100%" }} animate={{ y: 0 }} exit={{ y: "100%" }} transition={{ type: "spring", stiffness: 320, damping: 32 }} className="absolute inset-x-0 bottom-0 top-[44px] p-4 flex flex-col gap-1 scroll-y" style={{ background: "var(--pop)", backdropFilter: "blur(20px)" }}>
        <div className="flex items-center"><b className="flex-1 text-[14px]">Historial</b><button className="btn btn-soft" onClick={() => setHist([])}>Borrar</button></div>
        {hist.map(([e, v], i) => <button key={i} className="text-right py-1.5" onClick={() => { setExpr(String(v).replace(".", ",")); setShowH(false); }}><div className="muted text-[12px]">{e}</div><div className="text-[17px] num">= {String(v).replace(".", ",")}</div></button>)}
        {!hist.length && <p className="muted text-[12.5px] pt-6 text-center">Aún no hay operaciones.</p>}</motion.div>}</AnimatePresence>
    </div>
  );
}

/* ── Monitor del sistema ── */
const PROCS = [["kernel-tarn", "núcleo", 2.1, 18], ["ipc-broker", "servicio", 1.4, 22], ["display-srv", "servicio", 4.8, 96], ["fs-srv", "servicio", 1.1, 41], ["net-srv", "servicio", 0.9, 28], ["input-srv", "servicio", 0.4, 12], ["audio-srv", "servicio", 0.6, 19], ["shell-cairn", "escritorio", 3.2, 140]];
const Card = ({ title, v, unit, data, color }) => <div className="card rounded-2xl p-4"><div className="flex items-baseline justify-between mb-2"><span className="text-[12.5px] muted">{title}</span><span className="font-display text-[22px] font-semibold num">{v.toFixed(0)}<small className="text-[12px] muted"> {unit}</small></span></div><Spark data={data} color={color} h={60} /></div>;
function MonitorApp({ p, compact }) {
  const { fs } = useCtx();
  const sim = useSim(48), [tab, setTab] = useState("rend"), [sort, setSort] = useState("cpu");
  const cpu = sim.cpu[sim.cpu.length - 1], mem = sim.mem[sim.mem.length - 1];
  const used = fs.nodes.filter((n) => !n.trashed).reduce((s, n) => s + (n.size ?? 0), 0) / 1e9 + totalGb(p);
  const procs = PROCS.map(([n, t, c, m], i) => [n, t, Math.max(0.1, c * (0.6 + (cpu / 40) * (0.5 + ((i * 37) % 10) / 10))), m]).sort((a, b) => (sort === "cpu" ? b[2] - a[2] : b[3] - a[3]));
  return (
    <div className="h-full flex flex-col @container" style={{ background: "var(--surface)" }}>
      <TitleStrip height={46} lights={!compact}><b className="text-[14px] whitespace-nowrap">Monitor del sistema</b><span className="flex-1" /><div className="segmented dense" style={{ width: 230 }} role="group" aria-label="Vista">{[["rend", "Rendimiento"], ["proc", "Procesos"]].map(([id, l]) => <button key={id} aria-pressed={tab === id} onClick={() => setTab(id)} className={tab === id ? "on" : ""}>{l}</button>)}</div></TitleStrip>
      <div className="scroll-y flex-1 p-4 pt-1 flex flex-col gap-3">
        {tab === "rend" ? <>
          <div className="grid gap-3 @md:grid-cols-2"><Card title="Procesador" v={cpu} unit="%" data={sim.cpu} color="var(--accent)" /><Card title="Memoria" v={mem} unit="%" data={sim.mem} color="#2bb3a3" /></div>
          <div className="card rounded-2xl p-4 flex items-center gap-4"><Ring value={(used / 64) * 100} size={72}>{Math.round((used / 64) * 100)}%</Ring><div><div className="text-[14px] font-medium">Almacenamiento</div><div className="muted text-[12.5px]">{used.toFixed(1)} GB de 64 GB usados</div></div></div>
          <div className="card rounded-2xl p-4 grid grid-cols-2 @md:grid-cols-4 gap-3 text-[12.5px]">{[["Núcleo", "Tarn microkernel"], ["Servicios", String(PROCS.length)], ["Red", p.network ?? "Sin conexión"], ["Tiempo activo", "0 h 12 min"]].map(([k, v]) => <div key={k}><div className="muted">{k}</div><div className="font-medium truncate">{v}</div></div>)}</div>
        </> : <div className="card rounded-2xl overflow-hidden">
          <div className="grid grid-cols-[1fr_90px_80px_80px] px-4 h-9 items-center text-[11.5px] muted" style={{ borderBottom: "1px solid var(--line)" }}><span>Proceso</span><span>Tipo</span><button className="text-left" onClick={() => setSort("cpu")} style={sort === "cpu" ? { color: "var(--accent-text)" } : undefined}>CPU</button><button className="text-left" onClick={() => setSort("mem")} style={sort === "mem" ? { color: "var(--accent-text)" } : undefined}>Memoria</button></div>
          {procs.map(([n, t, c, m]) => <div key={n} className="grid grid-cols-[1fr_90px_80px_80px] px-4 h-9 items-center text-[12.5px]" style={{ borderBottom: "1px solid var(--line)" }}><span className="truncate font-medium">{n}</span><span className="muted">{t}</span><span className="num">{c.toFixed(1)} %</span><span className="num">{m} MB</span></div>)}
        </div>}
        <p className="muted text-[11.5px]">Datos simulados para el prototipo; los servicios mostrados son ilustrativos.</p>
      </div>
    </div>
  );
}


function AppContent({ app, p, set, count, primaryLabel, onPrimary, reset, openApp }) {
  const { compact } = useCtx();
  const now = useNow(30000);
  if (app.id === "welcome") {
    return (
      <div className="flex flex-col items-center text-center gap-3 py-1">
        {p.user.name.trim() ? <Avatar user={p.user} size={76} /> : <CairnIcon size={76} />}
        <div>
          <h2 className="font-display font-bold text-[24px] leading-tight">{p.user.name.trim() ? `Hola, ${p.user.name.trim().split(/\s+/)[0]}` : compact ? "Bienvenido a Cairn" : "Bienvenido a Cairn Desktop"}</h2>
          <p className="accent-text font-semibold mt-1">Tu sistema. Tus reglas.</p>
        </div>
        <p className="muted text-[13.5px] max-w-[40ch] first-letter:uppercase">{fmtDate(now, p)}. Tu escritorio usa el tema {byId(MODES, p.mode).label.toLowerCase()}, el acento {byId(ACCENTS, p.accent).label.toLowerCase()} y {count} aplicaciones.</p>
        <div className="flex flex-wrap justify-center gap-2 mt-1">
          <button id="btn-explorar" type="button" className="btn btn-primary" onClick={onPrimary}><LayoutGrid size={16} />{primaryLabel}</button>
          <button id="btn-reiniciar-escritorio" type="button" className="btn btn-soft" onClick={reset}><RotateCcw size={16} />Reiniciar onboarding</button>
        </div>
      </div>
    );
  }
  if (app.id === "ajustes") return <SettingsApp p={p} set={set} reset={reset} compact={compact} />;
  if (app.id === "archivos") return <FileManager p={p} compact={compact} openApp={openApp} />;
  if (app.id === "terminal") return <TerminalApp p={p} set={set} compact={compact} openApp={openApp} />;
  if (app.id === "codigo") return <CodeApp p={p} compact={compact} openApp={openApp} />;
  if (app.id === "fotos") return <PhotosApp p={p} compact={compact} />;
  if (app.id === "navegador") return <BrowserApp p={p} compact={compact} />;
  if (app.id === "notas") return <NotesApp p={p} compact={compact} />;
  if (app.id === "calculadora") return <CalcApp compact={compact} />;
  if (app.id === "monitor") return <MonitorApp p={p} compact={compact} />;
  return (
    <div className="flex flex-col items-center text-center gap-2.5 py-3">
      <AppIcon app={app} className="w-16 h-16" />
      <h2 className="font-display font-bold text-[20px]">{app.name}</h2>
      <p className="muted text-[13.5px] max-w-[36ch]">{app.desc}. Ventana de muestra: aquí se abrirá {app.name} cuando la aplicación exista.</p>
    </div>
  );
}

/* ══════════════════════════════════════════════════════════════════
   ARCHIVOS · modelo de archivos virtual y miniaturas
   ══════════════════════════════════════════════════════════════════ */

const KINDS = {
  folder: { label: "Carpeta", hue: "#5457d6", icon: Folder },
  image: { label: "Imagen", hue: "#3aa0e8", icon: ImageIcon },
  doc: { label: "Documento", hue: "#4a86f5", icon: FileText },
  sheet: { label: "Hoja de cálculo", hue: "#1fa971", icon: Table2 },
  slides: { label: "Presentación", hue: "#e8763a", icon: Presentation },
  pdf: { label: "PDF", hue: "#e5565f", icon: FileDown },
  text: { label: "Texto", hue: "#8a8fb5", icon: FileText },
  audio: { label: "Audio", hue: "#d65ab0", icon: AudioLines },
  video: { label: "Vídeo", hue: "#b46cf2", icon: Film },
  zip: { label: "Comprimido", hue: "#c9803a", icon: Archive },
};
const FM_TAGS = [
  { id: "importante", label: "Importante", color: "#e5565f" }, { id: "trabajo", label: "Trabajo", color: "#3a8ae8" },
  { id: "personal", label: "Personal", color: "#1fa971" }, { id: "ideas", label: "Ideas", color: "#9a6cf0" },
];
const FM_ASSOC = { doc: "wordcraft", sheet: "gridcraft", slides: "deckcraft", pdf: "pdfcraft", image: "fotos", audio: "playcraft", video: "playcraft", text: "codigo" };
const FM_NEW = [
  { kind: "folder", label: "Carpeta", base: "Carpeta sin título" }, { kind: "text", label: "Documento de texto", base: "Texto sin título.txt" },
  { kind: "doc", label: "Documento", base: "Documento sin título.odt" }, { kind: "sheet", label: "Hoja de cálculo", base: "Hoja sin título.ods" },
  { kind: "slides", label: "Presentación", base: "Presentación sin título.odp" },
];
const DISK_GB = 256; // Dato ficticio de diseño.
const MIN_ = 60000, HOUR_ = 3600000, DAY_ = 86400000;

function seedFiles() {
  const now = Date.now(), out = [];
  const d = (id, parent, name, ago = 3 * DAY_, extra = {}) => out.push({ id, parent, name, kind: "folder", mtime: now - ago, tags: [], ...extra });
  const f = (id, parent, name, kind, size, ago, extra = {}) => out.push({ id, parent, name, kind, size, mtime: now - ago, tags: [], ...extra });
  d("home", null, "Inicio");
  d("escritorio", "home", "Escritorio", 40 * MIN_, { pinned: true });
  f("e1", "escritorio", "Notas rápidas.md", "text", 2100, 40 * MIN_, { content: "# Notas rápidas\n\n- Probar la tienda de aplicaciones\n- Revisar el gestor de archivos\n- Elegir el color de acento definitivo" });
  f("e2", "escritorio", "Captura 2026-11-14.png", "image", 1840000, 2 * DAY_, { wp: "bruma", crop: true });
  d("documentos", "home", "Documentos", 3 * HOUR_, { pinned: true });
  f("d1", "documentos", "Informe trimestral.odt", "doc", 184000, 3 * HOUR_, { tags: ["trabajo"] });
  f("d2", "documentos", "Presupuesto 2027.ods", "sheet", 96000, 5 * HOUR_, { tags: ["trabajo"] });
  f("d3", "documentos", "Presentación de producto.odp", "slides", 5400000, 1 * DAY_);
  f("d4", "documentos", "Contrato Insula.pdf", "pdf", 612000, 4 * DAY_, { tags: ["importante"] });
  f("d5", "documentos", "Notas de reunión.md", "text", 4300, 2 * DAY_, { tags: ["trabajo"], content: "# Reunión de diseño\n\nPuntos tratados:\n\n1. Identidad visual de Cairn\n2. Flujo de bienvenida\n3. Próximos pasos del escritorio" });
  f("d6", "documentos", "Ideas.txt", "text", 1200, 6 * DAY_, { tags: ["ideas"], content: "Ideas sueltas\n\n- Espacios de trabajo por proyecto\n- Vista rápida con la barra espaciadora\n- Etiquetas de colores en todo el sistema" });
  d("docs-cairn", "documentos", "Cairn OS", 1 * DAY_);
  f("c1", "docs-cairn", "Plan de diseño.md", "text", 3800, 1 * DAY_, { tags: ["importante"], content: "# Plan de diseño de Cairn OS\n\nArchivo de ejemplo del prototipo.\n\n## Prioridades\n\n1. Escritorio y barra superior\n2. Gestor de archivos\n3. Ajustes" });
  f("c2", "docs-cairn", "Guía de identidad.pdf", "pdf", 2300000, 1 * DAY_);
  f("c3", "docs-cairn", "Hoja de ruta.odp", "slides", 3100000, 3 * DAY_);
  d("descargas", "home", "Descargas", 20 * MIN_, { pinned: true });
  f("w1", "descargas", "instalador-cairn.zip", "zip", 641728512, 20 * MIN_);
  f("w2", "descargas", "referencia-ui.png", "image", 920000, 1 * DAY_, { wp: "lago", crop: true });
  f("w3", "descargas", "factura-noviembre.pdf", "pdf", 148000, 5 * DAY_, { tags: ["personal"] });
  f("w4", "descargas", "fuentes.zip", "zip", 18200000, 9 * DAY_);
  d("imagenes", "home", "Imágenes", 2 * DAY_, { pinned: true });
  f("i1", "imagenes", "Lago al amanecer.jpg", "image", 3400000, 2 * DAY_, { wp: "lago" });
  f("i2", "imagenes", "Montañas.jpg", "image", 2900000, 4 * DAY_, { wp: "alba", crop: true });
  f("i3", "imagenes", "Cairn icono.png", "image", 210000, 1 * DAY_, { art: "cairn", tags: ["importante"] });
  f("i4", "imagenes", "Cumbre nocturna.jpg", "image", 4100000, 8 * DAY_, { wp: "noche", crop: true, tags: ["personal"] });
  d("fondos", "imagenes", "Fondos de pantalla", 7 * DAY_);
  [["Lago alpino.jpg", "lago"], ["Alba.jpg", "alba"], ["Noche clara.jpg", "noche"], ["Bruma.jpg", "bruma"]].forEach(([nm, wp], i) => f(`f${i}`, "fondos", nm, "image", 2600000 + i * 310000, (7 + i) * DAY_, { wp }));
  d("musica", "home", "Música", 12 * DAY_);
  [["Mañana en calma.mp3", 7800000], ["Montaña.flac", 31000000], ["Lofi para programar.mp3", 9400000], ["Entrevista.wav", 52000000]].forEach(([nm, sz], i) => f(`m${i}`, "musica", nm, "audio", sz, (12 + i) * DAY_));
  d("videos", "home", "Vídeos", 5 * DAY_);
  f("v1", "videos", "Demo de Cairn.mp4", "video", 248000000, 5 * DAY_, { tags: ["trabajo"] });
  f("v2", "videos", "Tutorial de bienvenida.mp4", "video", 132000000, 8 * DAY_);
  d("proyectos", "home", "Proyectos", 1 * DAY_);
  d("microkernel", "proyectos", "microkernel", 1 * DAY_);
  f("k1", "microkernel", "README.md", "text", 900, 1 * DAY_, { content: "# microkernel\n\nArchivo de ejemplo del prototipo. Aquí vivirían las notas del núcleo de Cairn OS." });
  f("k2", "microkernel", "notas de diseño.md", "text", 2600, 2 * DAY_, { tags: ["ideas"], content: "# Notas de diseño\n\nArchivo de ejemplo del prototipo." });
  f("k3", "microkernel", "ipc.tarn", "text", 640, 1 * DAY_, { tags: ["trabajo"], content: "// Archivo de ejemplo del prototipo (sintaxis ilustrativa).\nmodule kernel.ipc\n\ntype Mensaje = { origen: Pid, destino: Pid, carga: Bytes }\n\nfn enviar(msg: Mensaje) -> Result<(), IpcError> {\n    let cola = colas.obtener(msg.destino)?\n    cola.empujar(msg)\n    planificador.despertar(msg.destino)\n    return Ok(())\n}\n\nfn recibir(pid: Pid) -> Option<Mensaje> {\n    // Bloquea hasta que llegue algo\n    return colas.obtener(pid)?.sacar()\n}\n" });
  f("k4", "microkernel", "main.tarn", "text", 420, 2 * DAY_, { content: "// Archivo de ejemplo del prototipo (sintaxis ilustrativa).\nmodule kernel.main\n\nconst VERSION = \"0.1\"\n\nfn iniciar() {\n    memoria.preparar()\n    planificador.arrancar()\n    servicio.lanzar(\"archivos\")\n    servicio.lanzar(\"compositor\")\n    log.info(\"Cairn {VERSION} listo\")\n}\n" });
  f("p2", "proyectos", "hola.js", "text", 300, 3 * DAY_, { content: "// Ejemplo de JavaScript\nconst saludo = (nombre) => `Hola, ${nombre}`;\n\nfor (const n of [\"Cairn\", \"Tarn\"]) {\n  console.log(saludo(n));\n}\n" });
  f("w5", "descargas", "config.json", "text", 180, 4 * DAY_, { content: "{\n  \"tema\": \"auto\",\n  \"acento\": \"indigo\",\n  \"dock\": \"flotante\",\n  \"telemetria\": false\n}\n" });
  f("p1", "proyectos", "Sitio web.zip", "zip", 22400000, 6 * DAY_);
  return out;
}

const norm_ = (s) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
function descendantsOf(ns, id) {
  const out = [], q = [id];
  while (q.length) { const x = q.pop(); ns.forEach((n) => { if (n.parent === x) { out.push(n.id); q.push(n.id); } }); }
  return out;
}
function isTrashedDeep(m, id) {
  for (let n = m.get(id); n; n = m.get(n.parent)) if (n.trashed) return true;
  return false;
}
function folderSize(ns, id) {
  let t = 0;
  ns.forEach((n) => { if (n.parent === id && !n.trashed) t += n.kind === "folder" ? folderSize(ns, n.id) : n.size ?? 0; });
  return t;
}
function pathOf(m, id) {
  const out = [];
  for (let n = m.get(id); n; n = m.get(n.parent)) out.unshift(n);
  return out;
}
function splitExt(name) { const i = name.lastIndexOf("."); return i > 0 ? [name.slice(0, i), name.slice(i)] : [name, ""]; }
function uniqueName(ns, parent, name) {
  const sib = new Set(ns.filter((n) => n.parent === parent && !n.trashed).map((n) => n.name));
  if (!sib.has(name)) return name;
  const [b, e] = splitExt(name);
  let k = 2;
  while (sib.has(`${b} ${k}${e}`)) k++;
  return `${b} ${k}${e}`;
}
function copyName(ns, parent, name) {
  const [b, e] = splitExt(name);
  return uniqueName(ns, parent, `${b} copia${e}`);
}
const fmtBytes = (n) => {
  if (n < 1000) return `${n} B`;
  const u = ["KB", "MB", "GB", "TB"]; let i = -1;
  do { n /= 1000; i++; } while (n >= 1000 && i < u.length - 1);
  return `${n >= 100 || i === 0 ? Math.round(n) : n.toFixed(1)} ${u[i]}`;
};
function fmtWhen(ms, p) {
  const loc = localeOf(p), d = new Date(ms), now = new Date();
  const days = Math.floor((new Date(now.getFullYear(), now.getMonth(), now.getDate()) - new Date(d.getFullYear(), d.getMonth(), d.getDate())) / DAY_);
  try {
    const t = new Intl.DateTimeFormat(loc, { hour: "numeric", minute: "2-digit", hour12: p.time === "12h" }).format(d);
    if (days <= 0) return `Hoy, ${t}`;
    if (days === 1) return `Ayer, ${t}`;
    if (days < 7) return new Intl.DateTimeFormat(loc, { weekday: "long" }).format(d);
    return new Intl.DateTimeFormat(loc, { day: "numeric", month: "short", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" }).format(d);
  } catch { return d.toLocaleDateString(); }
}

function useFileSystem() {
  const [nodes, setNodes] = useState(seedFiles);
  const counter = useRef(1000);
  const nid = () => `n${++counter.current}`;
  const api = {
    nodes,
    reset: () => setNodes(seedFiles()),
    create(parent, kind, name, content) {
      const id = nid();
      setNodes((ns) => [...ns, { id, parent, name: uniqueName(ns, parent, name), kind, size: kind === "folder" ? undefined : content?.length ?? 0, mtime: Date.now(), tags: [], content: kind === "text" ? content ?? "" : undefined }]);
      return id;
    },
    write: (id, content) => setNodes((ns) => ns.map((n) => (n.id === id ? { ...n, content, size: content.length, mtime: Date.now() } : n))),
    rename(id, name) {
      const nm = name.trim(); if (!nm) return;
      setNodes((ns) => { const n = ns.find((x) => x.id === id); if (!n) return ns; return ns.map((x) => (x.id === id ? { ...x, name: uniqueName(ns.filter((y) => y.id !== id), n.parent, nm), mtime: Date.now() } : x)); });
    },
    trash: (ids) => setNodes((ns) => ns.map((n) => (ids.includes(n.id) ? { ...n, trashed: true, ttime: Date.now() } : n))),
    restore(ids) {
      setNodes((ns) => { const m = new Map(ns.map((n) => [n.id, n])); return ns.map((n) => {
        if (!ids.includes(n.id)) return n;
        const par = m.get(n.parent), ok = par && !isTrashedDeep(m, par.id);
        return { ...n, trashed: false, parent: ok ? n.parent : "home" };
      }); });
    },
    purge(ids) {
      setNodes((ns) => { const kill = new Set(ids); ids.forEach((id) => descendantsOf(ns, id).forEach((x) => kill.add(x))); return ns.filter((n) => !kill.has(n.id)); });
    },
    emptyTrash() {
      setNodes((ns) => { const kill = new Set(); ns.filter((n) => n.trashed).forEach((n) => { kill.add(n.id); descendantsOf(ns, n.id).forEach((x) => kill.add(x)); }); return ns.filter((n) => !kill.has(n.id)); });
    },
    move(ids, parent) {
      setNodes((ns) => ns.map((n) => {
        if (!ids.includes(n.id) || n.parent === parent || n.id === parent || descendantsOf(ns, n.id).includes(parent)) return n;
        return { ...n, parent, mtime: Date.now(), name: uniqueName(ns.filter((y) => y.id !== n.id), parent, n.name) };
      }));
    },
    copy(ids, parent) {
      setNodes((ns) => {
        const add = [];
        const clone = (n, par, top) => {
          const id = nid();
          add.push({ ...n, id, parent: par, trashed: false, mtime: Date.now(), tags: [...n.tags], name: top ? copyName([...ns, ...add], par, n.name) : n.name });
          ns.filter((c) => c.parent === n.id && !c.trashed).forEach((c) => clone(c, id, false));
        };
        ids.forEach((id) => { const n = ns.find((x) => x.id === id); if (n) clone(n, parent, true); });
        return [...ns, ...add];
      });
    },
    duplicate(ids) { ids.forEach((id) => { const n = nodes.find((x) => x.id === id); if (n) api.copy([id], n.parent); }); },
    setTag: (ids, tag, on) => setNodes((ns) => ns.map((n) => (ids.includes(n.id) ? { ...n, tags: on ? [...new Set([...n.tags, tag])] : n.tags.filter((t) => t !== tag) } : n))),
    pin: (id, on) => setNodes((ns) => ns.map((n) => (n.id === id ? { ...n, pinned: on } : n))),
  };
  return api;
}

/* ── Miniaturas ── */
function FolderArt({ count = 0 }) {
  const id = useId().replace(/\W/g, "");
  const peeks = Math.min(3, count);
  return (
    <svg viewBox="0 0 120 96" className="w-full h-full" aria-hidden="true">
      <defs>
        <linearGradient id={`fa${id}`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" style={{ stopColor: "color-mix(in srgb, var(--accent) 52%, white)" }} /><stop offset="1" style={{ stopColor: "var(--accent)" }} /></linearGradient>
        <linearGradient id={`fb${id}`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" style={{ stopColor: "color-mix(in srgb, var(--accent) 78%, black)" }} /><stop offset="1" style={{ stopColor: "color-mix(in srgb, var(--accent) 62%, black)" }} /></linearGradient>
      </defs>
      <path d="M8 16 Q8 8 16 8 H44 Q50 8 54 13 L58 18 H104 Q112 18 112 26 V78 Q112 88 102 88 H18 Q8 88 8 78 Z" fill={`url(#fb${id})`} />
      {peeks >= 3 && <rect x="26" y="15" width="70" height="44" rx="4" fill="#fff" opacity=".7" transform="rotate(-6 60 40)" />}
      {peeks >= 2 && <rect x="22" y="14" width="74" height="44" rx="4" fill="#fff" opacity=".85" transform="rotate(4 60 40)" />}
      {peeks >= 1 && <g><rect x="24" y="16" width="72" height="44" rx="4" fill="#fff" /><rect x="32" y="24" width="30" height="4" rx="2" fill="#cfd2ec" /><rect x="32" y="33" width="52" height="3" rx="1.5" fill="#e1e3f3" /><rect x="32" y="40" width="44" height="3" rx="1.5" fill="#e1e3f3" /></g>}
      <path d="M8 34 Q8 28 16 28 H104 Q112 28 112 36 V80 Q112 88 104 88 H16 Q8 88 8 80 Z" fill={`url(#fa${id})`} />
      <path d="M8 36 Q8 29 16 29 H104 Q112 29 112 36" fill="none" stroke="#fff" strokeOpacity=".5" strokeWidth="1.3" />
    </svg>
  );
}

function PageArt({ kind }) {
  const hue = KINDS[kind].hue;
  const line = (w) => <i className="block rounded-full" style={{ height: 3, width: w, background: "#d9dbee" }} />;
  const slides = kind === "slides";
  return (
    <div className="relative overflow-hidden flex flex-col flex-none" aria-hidden="true"
      style={{ height: slides ? undefined : "100%", width: slides ? "84%" : undefined, aspectRatio: slides ? "4 / 3" : "3 / 4", maxHeight: "100%", borderRadius: 7, background: "#fff", boxShadow: "0 8px 18px -8px rgba(10,12,40,.5), 0 0 0 1px rgba(10,12,40,.08)" }}>
      <i className="block flex-none" style={{ height: slides ? "34%" : "15%", background: `linear-gradient(135deg, color-mix(in srgb, ${hue} 70%, white), ${hue})` }} />
      <div className="flex-1 min-h-0 p-[11%] flex flex-col gap-[6%]">
        {kind === "sheet" ? (
          <div className="flex-1 grid grid-cols-3 grid-rows-4 gap-px" style={{ background: "#dfe1f1" }}>{Array.from({ length: 12 }, (_, i) => <i key={i} style={{ background: i < 3 ? "#eef0fa" : "#fff" }} />)}</div>
        ) : slides ? <>{line("70%")}{line("45%")}</> : kind === "pdf" ? <>{line("80%")}{line("100%")}{line("60%")}<span className="mt-auto text-[8px] font-bold" style={{ color: hue }}>PDF</span></> : <>{line("70%")}{line("100%")}{line("92%")}{line("100%")}{line("55%")}</>}
      </div>
    </div>
  );
}

function FileArt({ n }) {
  const hue = KINDS[n.kind].hue;
  const grad = `linear-gradient(150deg, color-mix(in srgb, ${hue} 55%, white), ${hue})`;
  if (n.kind === "image") {
    return n.art === "cairn"
      ? <div className="h-full aspect-[4/3] max-w-full rounded-lg grid place-items-center" style={{ background: "linear-gradient(150deg,#2a2d7a,#14163f)", boxShadow: "0 8px 18px -8px rgba(10,12,40,.5)" }}><CairnMark size={46} /></div>
      : <div className="relative h-full aspect-[4/3] max-w-full rounded-lg overflow-hidden" style={{ boxShadow: "0 8px 18px -8px rgba(10,12,40,.5), 0 0 0 1px rgba(255,255,255,.2)" }}><Wallpaper id={n.wp ?? "lago"} portrait={n.crop} className="absolute inset-0 w-full h-full" /></div>;
  }
  if (n.kind === "audio") {
    const seed = n.name.length;
    return (
      <div className="h-full aspect-square rounded-xl grid place-items-center" style={{ background: grad, boxShadow: "0 8px 18px -8px rgba(10,12,40,.5)" }} aria-hidden="true">
        <span className="flex items-center gap-[3px]" style={{ height: "46%" }}>{Array.from({ length: 9 }, (_, i) => <i key={i} className="block w-[3px] rounded-full bg-white" style={{ height: `${28 + ((i * 37 + seed * 13) % 70)}%`, opacity: 0.9 }} />)}</span>
      </div>
    );
  }
  if (n.kind === "video") {
    return (
      <div className="h-full aspect-[4/3] max-w-full rounded-lg grid place-items-center" style={{ background: grad, boxShadow: "0 8px 18px -8px rgba(10,12,40,.5)" }} aria-hidden="true">
        <span className="grid place-items-center rounded-full" style={{ width: "34%", aspectRatio: "1", background: "rgba(255,255,255,.35)", backdropFilter: "blur(6px)" }}><Play size={16} fill="#fff" color="#fff" /></span>
      </div>
    );
  }
  if (n.kind === "zip") {
    return <div className="h-full aspect-square rounded-xl grid place-items-center text-white" style={{ background: grad, boxShadow: "0 8px 18px -8px rgba(10,12,40,.5)" }} aria-hidden="true"><Archive size={26} /></div>;
  }
  return <PageArt kind={n.kind} />;
}

function MiniIcon({ n, size = 28, count = 0 }) {
  const k = KINDS[n.kind];
  if (n.kind === "folder") return <span className="flex-none" style={{ width: size, height: size * 0.8 }}><FolderArt count={count} /></span>;
  return <AppIcon app={{ icon: k.icon, hue: k.hue }} className="flex-none" style={{ width: size, height: size }} />;
}

const fmApp = (id) => SYSTEM_APPS.find((a) => a.id === id) ?? CATALOG.find((a) => a.id === id);

/* ── Archivos · piezas auxiliares ── */

function RenameInput({ initial, onDone, className = "" }) {
  const ref = useRef(null);
  const [v, setV] = useState(initial);
  const done = useRef(false);
  useEffect(() => {
    const el = ref.current; if (!el) return;
    el.focus();
    const [b] = splitExt(initial);
    el.setSelectionRange(0, b.length);
  }, []);
  const finish = (ok) => { if (done.current) return; done.current = true; onDone(ok ? v : null); };
  return (
    <input ref={ref} value={v} aria-label="Nuevo nombre" onChange={(e) => setV(e.target.value)}
      onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onPointerDown={(e) => e.stopPropagation()}
      onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") finish(true); else if (e.key === "Escape") finish(false); }}
      onBlur={() => finish(true)}
      className={`field !h-7 !px-2 !py-0 !text-[12.5px] w-full min-w-0 ${className}`} />
  );
}

function CtxMenu({ x, y, items, onClose, bounds }) {
  const ref = useRef(null);
  const [pos, setPos] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const el = ref.current; if (!el) return;
    const r = el.getBoundingClientRect();
    setPos({ left: Math.max(6, Math.min(x, bounds.w - r.width - 6)), top: Math.max(6, Math.min(y, bounds.h - r.height - 6)) });
  }, [x, y]);
  return (
    <>
      <div className="absolute inset-0 z-[80]" onPointerDown={onClose} onContextMenu={(e) => { e.preventDefault(); onClose(); }} />
      <motion.div ref={ref} role="menu" className="pop absolute z-[81] w-[256px] p-1.5" style={pos}
        initial={{ opacity: 0, scale: 0.96 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.12 }}>
        {items.map((it, i) => {
          if (!it) return <hr key={i} className="my-1 border-t hairline" />;
          if (it.tags) {
            return (
              <div key={i} className="flex items-center gap-2 px-2.5 py-1.5" role="group" aria-label="Etiquetas">
                {FM_TAGS.map((t) => {
                  const on = it.active.includes(t.id);
                  return (
                    <button key={t.id} type="button" role="menuitemcheckbox" aria-checked={on} aria-label={t.label} title={t.label}
                      onClick={() => { it.run(t.id, !on); onClose(); }}
                      className="w-[22px] h-[22px] rounded-full grid place-items-center transition-transform hover:scale-110" style={{ background: t.color }}>
                      {on && <Check size={12} strokeWidth={3.5} color="#fff" />}
                    </button>
                  );
                })}
              </div>
            );
          }
          return (
            <button key={it.label} type="button" role="menuitem" disabled={it.disabled} className="menu-item" style={it.danger ? { color: "#e5565f" } : undefined}
              onClick={() => { onClose(); it.run(); }}>
              <it.icon size={16} className={it.danger ? "" : "muted"} /><span className="whitespace-nowrap">{it.label}</span>
              {it.hint && <span className="ml-auto muted text-[11px] whitespace-nowrap">{it.hint}</span>}
            </button>
          );
        })}
      </motion.div>
    </>
  );
}

function TagDots({ tags, size = 8 }) {
  if (!tags?.length) return null;
  return (
    <span className="inline-flex items-center" aria-label={`Etiquetas: ${tags.map((t) => FM_TAGS.find((x) => x.id === t)?.label).join(", ")}`}>
      {tags.map((t, i) => <i key={t} className="block rounded-full" style={{ width: size, height: size, marginLeft: i ? -size * 0.3 : 0, background: FM_TAGS.find((x) => x.id === t)?.color, boxShadow: "0 0 0 1.5px var(--surface-solid, rgba(255,255,255,.9))" }} />)}
    </span>
  );
}

function QuickLook({ node, count, p, onClose, onNav, openWith, canOpen }) {
  const k = KINDS[node.kind];
  const app = FM_ASSOC[node.kind];
  useEffect(() => {
    const h = (e) => {
      if (e.key === "Escape" || e.key === " ") { e.preventDefault(); e.stopPropagation(); onClose(); }
      else if (e.key === "ArrowRight" || e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); onNav(1); }
      else if (e.key === "ArrowLeft" || e.key === "ArrowUp") { e.preventDefault(); e.stopPropagation(); onNav(-1); }
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, [onClose, onNav]);
  return (
    <motion.div className="absolute inset-0 z-[90] grid place-items-center p-4" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.15 }}
      style={{ background: "rgba(8,10,34,.46)", backdropFilter: "blur(10px)", WebkitBackdropFilter: "blur(10px)" }} onPointerDown={onClose}>
      <motion.div role="dialog" aria-label={`Vista rápida de ${node.name}`} className="glass rounded-2xl flex flex-col overflow-hidden w-full" style={{ maxWidth: 520, maxHeight: "100%" }}
        initial={{ scale: 0.92, y: 12 }} animate={{ scale: 1, y: 0 }} exit={{ scale: 0.95 }} transition={{ type: "spring", stiffness: 380, damping: 30 }} onPointerDown={(e) => e.stopPropagation()}>
        <div className="flex items-center gap-2 px-3.5 h-11 border-b hairline flex-none">
          <MiniIcon n={node} size={22} />
          <span className="font-semibold text-[13px] truncate flex-1">{node.name}</span>
          {count > 1 && (
            <>
              <button type="button" className="icon-btn" aria-label="Anterior" onClick={() => onNav(-1)}><ChevronLeft size={16} /></button>
              <button type="button" className="icon-btn" aria-label="Siguiente" onClick={() => onNav(1)}><ChevronRight size={16} /></button>
            </>
          )}
          <button type="button" className="icon-btn" aria-label="Cerrar vista rápida" onClick={onClose}><X size={16} /></button>
        </div>
        <div className="scroll-y flex-1 min-h-0 p-4 flex flex-col items-center gap-3">
          {node.content != null && node.kind === "text" ? (
            <pre className="w-full rounded-xl p-3.5 text-[12.5px] leading-relaxed whitespace-pre-wrap" style={{ background: "var(--card)", fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace" }}>{node.content || "Documento vacío."}</pre>
          ) : (
            <div className="w-full flex justify-center" style={{ height: 220 }}><FileArt n={node} /></div>
          )}
          <dl className="w-full grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-[12.5px]">
            <dt className="muted">Tipo</dt><dd className="font-semibold text-right">{k.label}</dd>
            <dt className="muted">Tamaño</dt><dd className="font-semibold text-right">{fmtBytes(node.size ?? 0)}</dd>
            <dt className="muted">Modificado</dt><dd className="font-semibold text-right">{fmtWhen(node.mtime, p)}</dd>
          </dl>
        </div>
        {app && (
          <div className="p-3 border-t hairline flex-none">
            <button type="button" className="btn btn-primary w-full" disabled={!canOpen} onClick={openWith}>
              <ExternalLink size={16} />{canOpen ? `Abrir con ${fmApp(app)?.name}` : "Instala una aplicación para abrirlo"}
            </button>
          </div>
        )}
      </motion.div>
    </motion.div>
  );
}

function DetailsPane({ node, nodes, selCount, p, onTag, onRename, onOpenWith, canOpen }) {
  if (!node) {
    return (
      <div className="h-full grid place-items-center text-center p-6 muted text-[12.5px]">
        <div><PanelRight size={26} className="mx-auto mb-2 opacity-60" />{selCount > 1 ? `${selCount} elementos seleccionados` : "Selecciona un archivo para ver sus detalles"}</div>
      </div>
    );
  }
  const k = KINDS[node.kind];
  const kids = node.kind === "folder" ? nodes.filter((n) => n.parent === node.id && !n.trashed).length : 0;
  const size = node.kind === "folder" ? folderSize(nodes, node.id) : node.size ?? 0;
  const assoc = FM_ASSOC[node.kind];
  const rows = [["Tipo", k.label], [node.kind === "folder" ? "Contenido" : "Tamaño", node.kind === "folder" ? `${kids} elemento${kids === 1 ? "" : "s"}` : fmtBytes(size)], ["Modificado", fmtWhen(node.mtime, p)]];
  if (node.kind === "folder") rows.splice(2, 0, ["Tamaño", fmtBytes(size)]);
  return (
    <div className="scroll-y h-full p-4 flex flex-col gap-4">
      <div className="rounded-xl grid place-items-center p-3" style={{ background: "var(--card)", height: 150 }}>
        {node.kind === "folder" ? <div className="h-full aspect-[5/4]"><FolderArt count={kids} /></div> : <FileArt n={node} />}
      </div>
      <div>
        <p className="font-display font-bold text-[15px] leading-snug break-words">{node.name}</p>
        <p className="muted text-[12px]">{k.label}{node.kind !== "folder" && ` · ${fmtBytes(size)}`}</p>
      </div>
      <dl className="flex flex-col">
        {rows.map(([a, b]) => <div key={a} className="flex justify-between gap-3 py-1.5 border-b hairline last:border-0 text-[12.5px]"><dt className="muted">{a}</dt><dd className="font-semibold text-right">{b}</dd></div>)}
      </dl>
      <div>
        <p className="text-[11.5px] font-semibold muted uppercase tracking-wider mb-2">Etiquetas</p>
        <div className="flex flex-wrap gap-1.5">
          {FM_TAGS.map((t) => {
            const on = node.tags.includes(t.id);
            return (
              <button key={t.id} type="button" aria-pressed={on} onClick={() => onTag(t.id, !on)} className="chip !h-7 !text-[12px] !gap-1.5" aria-checked={on} role="checkbox">
                <i className="block w-2 h-2 rounded-full" style={{ background: t.color }} />{t.label}
              </button>
            );
          })}
        </div>
      </div>
      <div className="flex flex-col gap-2 mt-auto">
        {assoc && <button type="button" className="btn btn-primary" disabled={!canOpen} onClick={onOpenWith}><ExternalLink size={16} />{canOpen ? `Abrir con ${fmApp(assoc)?.name}` : "Sin aplicación instalada"}</button>}
        <button type="button" className="btn btn-soft" onClick={onRename}><Pencil size={16} />Renombrar</button>
      </div>
    </div>
  );
}

/* ── Archivos · elementos y barra lateral ── */
const FM_ICONS = { escritorio: Monitor, documentos: FileText, descargas: FileDown, imagenes: ImageIcon, musica: AudioLines, videos: Film, proyectos: Code };

function FmItem({ n, mode, compact, selected, renaming, count, p, h, dropOn, showLoc }) {
  const sub = n.kind === "folder" ? `${count} elemento${count === 1 ? "" : "s"}` : fmtBytes(n.size ?? 0);
  const common = {
    role: "option", "aria-selected": selected, "data-id": n.id, "data-drop": dropOn || undefined, draggable: !renaming && !compact,
    onClick: (e) => h.click(e, n), onDoubleClick: () => h.open(n), onContextMenu: (e) => h.ctx(e, n),
    onDragStart: (e) => h.dragStart(e, n), onDragOver: n.kind === "folder" ? (e) => h.dragOver(e, n.id) : undefined,
    onDragLeave: n.kind === "folder" ? () => h.dragLeave(n.id) : undefined, onDrop: n.kind === "folder" ? (e) => h.drop(e, n.id) : undefined,
  };
  const name = renaming ? <RenameInput initial={n.name} onDone={(v) => h.renameDone(n, v)} /> : null;
  if (mode === "grid") {
    return (
      <div {...common} className="fm-item flex flex-col items-center gap-1 p-2 select-none cursor-default">
        <div className="relative w-full flex items-center justify-center" style={{ height: compact ? 70 : 86 }}>
          {n.kind === "folder" ? <div style={{ height: "100%", aspectRatio: "5 / 4" }}><FolderArt count={count} /></div> : <FileArt n={n} />}
          {n.tags.length > 0 && <span className="absolute bottom-0 right-2"><TagDots tags={n.tags} /></span>}
        </div>
        {name ?? <span className="text-[12.5px] font-medium text-center leading-tight w-full line-clamp-2 break-words">{n.name}</span>}
        <span className="muted text-[11px] leading-none">{sub}</span>
      </div>
    );
  }
  if (compact) {
    return (
      <div {...common} className="fm-item flex items-center gap-3 px-2.5 h-[56px] select-none cursor-default">
        <MiniIcon n={n} size={36} count={count} />
        <div className="flex-1 min-w-0">
          {name ?? <p className="text-[14px] font-medium truncate">{n.name}</p>}
          <p className="muted text-[12px] truncate">{sub} · {fmtWhen(n.mtime, p)}</p>
        </div>
        <TagDots tags={n.tags} />
        <button type="button" className="icon-btn !w-9 !h-9" aria-label={`Más acciones de ${n.name}`} onClick={(e) => { e.stopPropagation(); h.ctx(e, n, true); }}><MoreHorizontal size={18} /></button>
      </div>
    );
  }
  return (
    <div {...common} className="fm-item grid items-center gap-3 px-2.5 h-[40px] select-none cursor-default" style={{ gridTemplateColumns: "minmax(0,1fr) 128px 76px" }}>
      <div className="flex items-center gap-2.5 min-w-0">
        <MiniIcon n={n} size={24} count={count} />
        {name ?? <span className="text-[13px] font-medium truncate">{n.name}</span>}
        <TagDots tags={n.tags} />
      </div>
      <span className="muted text-[12.5px] truncate">{fmtWhen(n.mtime, p)}</span>
      <span className="muted text-[12.5px] num text-right">{n.kind === "folder" ? "—" : fmtBytes(n.size ?? 0)}</span>
    </div>
  );
}

function FmNav({ id, icon: Icon, label, count, loc, go, dnd, color }) {
  return (
    <button type="button" className="fm-nav" aria-current={loc === id ? "page" : undefined} onClick={() => go(id)} {...(dnd ? dnd(id) : {})}>
      <Icon size={16} style={{ color: color ?? "var(--accent-text)" }} className="flex-none" /><span className="truncate">{label}</span>
      {count > 0 && <span className="count">{count}</span>}
    </button>
  );
}

function FmSidebar({ loc, go, pinned, trashCount, dnd, usedGb, filesGb, handlers, compact }) {
  const pct = Math.min(100, (usedGb / DISK_GB) * 100);
  return (
    <nav aria-label="Ubicaciones" className="scroll-y flex flex-col h-full px-2.5 pb-3" style={{ paddingTop: compact ? 10 : 0 }}>
      {!compact && <div className="flex-none" style={{ height: 46 }} {...handlers} />}
      <FmNav id="recent" icon={Clock} label="Recientes" loc={loc} go={go} />
      <FmNav id="home" icon={Home} label="Inicio" loc={loc} go={go} dnd={dnd} />
      <p className="fm-head">Favoritos</p>
      {pinned.map((n) => <FmNav key={n.id} id={n.id} icon={FM_ICONS[n.id] ?? Folder} label={n.name} loc={loc} go={go} dnd={dnd} />)}
      <p className="fm-head">Etiquetas</p>
      {FM_TAGS.map((t) => <FmNav key={t.id} id={`tag:${t.id}`} icon={Tag} color={t.color} label={t.label} loc={loc} go={go} />)}
      <div className="mt-2" />
      <FmNav id="trash" icon={Trash2} label="Papelera" count={trashCount} loc={loc} go={go} dnd={dnd} />
      <div className="mt-auto pt-4 px-1">
        <div className="card p-3">
          <div className="flex items-center gap-2 text-[12px] font-semibold"><HardDrive size={14} className="accent-text" />Disco de Cairn</div>
          <div className="h-1.5 rounded-full overflow-hidden mt-2" style={{ background: "var(--track)" }}>
            <motion.i className="block h-full rounded-full" style={{ background: "linear-gradient(90deg, var(--accent), color-mix(in srgb, var(--accent) 50%, white))" }} initial={false} animate={{ width: `${pct}%` }} />
          </div>
          <p className="muted text-[11.5px] mt-1.5 num">{usedGb.toFixed(1)} GB de {DISK_GB} GB</p>
          <p className="muted text-[11px] num">Tus archivos: {fmtBytes(filesGb * 1e9)}</p>
        </div>
      </div>
    </nav>
  );
}

/* ── Archivos · aplicación ── */
const WinCtx = createContext(null);
const SORTS = [{ id: "name", label: "Nombre" }, { id: "date", label: "Fecha de modificación" }, { id: "size", label: "Tamaño" }, { id: "kind", label: "Tipo" }];

function useFmCore({ p, openApp, compact }) {
  const { fs } = useCtx();
  const { nodes } = fs;
  const map = useMemo(() => new Map(nodes.map((n) => [n.id, n])), [nodes]);
  const live = useMemo(() => {
    const bad = new Set();
    nodes.forEach((n) => { if (n.trashed) { bad.add(n.id); descendantsOf(nodes, n.id).forEach((x) => bad.add(x)); } });
    return { bad, list: nodes.filter((n) => !bad.has(n.id)) };
  }, [nodes]);
  const counts = useMemo(() => { const c = new Map(); live.list.forEach((n) => c.set(n.parent, (c.get(n.parent) ?? 0) + 1)); return c; }, [live]);
  const [loc, setLoc] = useState("home");
  const [hist, setHist] = useState({ s: ["home"], i: 0 });
  const [mroot, setMroot] = useState(true);
  const [view, setView] = useState("grid");
  const [sort, setSort] = useState({ key: "name", dir: 1 });
  const [q, setQ] = useState("");
  const [sel, setSel] = useState([]);
  const [anchor, setAnchor] = useState(null);
  const [renaming, setRenaming] = useState(null);
  const [menu, setMenu] = useState(null);
  const [ql, setQl] = useState(null);
  const [clip, setClip] = useState(null);
  const [toast, setToast] = useState(null);
  const [dropOn, setDropOn] = useState(null);
  const [selectMode, setSelectMode] = useState(false);
  const dragRef = useRef([]);

  const isFolder = map.has(loc) && !map.get(loc).trashed;
  useEffect(() => { if (map.has(loc) ? live.bad.has(loc) : !["recent", "trash"].includes(loc) && !loc.startsWith("tag:")) setLoc("home"); }, [map, live, loc]);
  useEffect(() => { if (!toast) return; const t = setTimeout(() => setToast(null), 5200); return () => clearTimeout(t); }, [toast]);

  const notify = (text, undo) => setToast({ id: Math.random(), text, undo });
  const clearSel = () => { setSel([]); setAnchor(null); };
  const go = (l) => {
    setLoc(l); setQ(""); clearSel(); setRenaming(null); setSelectMode(false); setMroot(false);
    setHist((h) => ({ s: [...h.s.slice(0, h.i + 1), l], i: h.i + 1 }));
  };
  const jump = (i) => { setLoc(hist.s[i]); setHist({ ...hist, i }); setQ(""); clearSel(); setMroot(false); };
  const back = () => hist.i > 0 && jump(hist.i - 1);
  const fwd = () => hist.i < hist.s.length - 1 && jump(hist.i + 1);

  const eff = loc === "recent" || loc === "trash" ? { key: "date", dir: -1 } : sort;
  const items = useMemo(() => {
    let base;
    if (loc === "trash") base = nodes.filter((n) => n.trashed);
    else if (loc === "recent") base = live.list.filter((n) => n.kind !== "folder").sort((a, b) => b.mtime - a.mtime).slice(0, 40);
    else if (loc.startsWith("tag:")) base = live.list.filter((n) => n.tags.includes(loc.slice(4)));
    else base = live.list.filter((n) => n.parent === loc);
    const term = norm_(q.trim());
    if (term) {
      const pool = isFolder ? descendantsOf(nodes, loc).map((id) => map.get(id)).filter((x) => x && !live.bad.has(x.id)) : base;
      base = pool.filter((n) => norm_(n.name).includes(term));
    }
    const cmp = { name: (a, b) => a.name.localeCompare(b.name, "es", { numeric: true }), date: (a, b) => a.mtime - b.mtime, size: (a, b) => (a.kind === "folder" ? folderSize(nodes, a.id) : a.size ?? 0) - (b.kind === "folder" ? folderSize(nodes, b.id) : b.size ?? 0), kind: (a, b) => KINDS[a.kind].label.localeCompare(KINDS[b.kind].label, "es") || a.name.localeCompare(b.name, "es") }[eff.key];
    return [...base].sort((a, b) => ((eff.key === "name" || eff.key === "kind") && (a.kind === "folder") !== (b.kind === "folder") ? (a.kind === "folder" ? -1 : 1) : cmp(a, b) * eff.dir));
  }, [nodes, live, loc, q, eff.key, eff.dir, isFolder]);

  const installed = useMemo(() => new Set([...SYSTEM_APPS, ...pickedApps(p)].map((a) => a.id)), [p.apps, p.network]);
  const canOpen = (n) => installed.has(FM_ASSOC[n.kind]);
  const openWith = (n) => { const id = FM_ASSOC[n.kind]; if (id && installed.has(id)) { setQl(null); openApp(id, n.id); } };
  const open = (n) => { if (n.trashed || loc === "trash") { if (n.kind !== "folder") setQl(n.id); else notify("Restaura la carpeta para abrirla."); return; } if (n.kind === "folder") go(n.id); else if (canOpen(n)) openWith(n); else setQl(n.id); };

  const select = (e, n) => {
    const ids = items.map((x) => x.id);
    if (e.shiftKey && anchor && ids.includes(anchor)) { const a = ids.indexOf(anchor), b = ids.indexOf(n.id); setSel(ids.slice(Math.min(a, b), Math.max(a, b) + 1)); }
    else if (e.ctrlKey || e.metaKey || selectMode) { setSel((s) => (s.includes(n.id) ? s.filter((x) => x !== n.id) : [...s, n.id])); setAnchor(n.id); }
    else { setSel([n.id]); setAnchor(n.id); }
  };
  const targetsOf = (n) => (sel.includes(n.id) ? sel : [n.id]);

  const trashIds = (ids) => { fs.trash(ids); clearSel(); notify(ids.length === 1 ? `«${map.get(ids[0])?.name}» está en la papelera` : `${ids.length} elementos en la papelera`, () => fs.restore(ids)); };
  const del = (ids) => {
    if (!ids.length) return;
    if (loc === "trash") { fs.purge(ids); clearSel(); notify(ids.length === 1 ? "Eliminado definitivamente" : `${ids.length} elementos eliminados definitivamente`); }
    else trashIds(ids);
  };
  const paste = () => {
    if (!clip || !isFolder) return;
    if (clip.cut) { fs.move(clip.ids, loc); setClip(null); } else fs.copy(clip.ids, loc);
    notify(`${clip.ids.length} elemento${clip.ids.length === 1 ? "" : "s"} ${clip.cut ? "movido" : "copiado"}${clip.ids.length === 1 ? "" : "s"} aquí`);
  };
  const newItem = (def) => {
    if (!isFolder) { notify("Abre una carpeta para crear algo nuevo."); return; }
    setQ(""); const id = fs.create(loc, def.kind, def.base); setSel([id]); setAnchor(id); setRenaming(id);
  };
  const setTags = (ids, tag, on) => fs.setTag(ids, tag, on);

  const dnd = (id) => ({
    onDragOver: (e) => { if (dragRef.current.length && !dragRef.current.includes(id) && !(id === "trash" && loc === "trash")) { e.preventDefault(); setDropOn(id); } },
    onDragLeave: () => setDropOn((d) => (d === id ? null : d)),
    onDrop: (e) => { e.preventDefault(); setDropOn(null); const ids = dragRef.current; dragRef.current = []; if (!ids.length) return; if (id === "trash") trashIds(ids); else { fs.move(ids, id); notify(`Movido a «${map.get(id)?.name}»`); } },
    "data-drop": dropOn === id || undefined,
  });
  const handlers = {
    click: (e, n) => { e.stopPropagation(); if (compact && !selectMode) open(n); else select(e, n); },
    open, renameDone: (n, v) => { setRenaming(null); if (v != null && v.trim() && v.trim() !== n.name) fs.rename(n.id, v); },
    dragStart: (e, n) => { const ids = targetsOf(n); if (!sel.includes(n.id)) { setSel([n.id]); setAnchor(n.id); } dragRef.current = ids; e.dataTransfer.setData("text/plain", ids.join(",")); e.dataTransfer.effectAllowed = "move"; },
    dragOver: (e, id) => dnd(id).onDragOver(e), dragLeave: (id) => setDropOn((d) => (d === id ? null : d)), drop: (e, id) => dnd(id).onDrop(e),
  };
  return { fs, nodes, map, live, counts, loc, setLoc, go, back, fwd, hist, mroot, setMroot, view, setView, sort, setSort, eff, q, setQ, sel, setSel, anchor, setAnchor, clearSel, renaming, setRenaming, menu, setMenu, ql, setQl, clip, setClip, toast, setToast, notify, dropOn, selectMode, setSelectMode, dragRef, isFolder, items, installed, canOpen, openWith, open, select, targetsOf, del, trashIds, paste, newItem, setTags, dnd, handlers };
}

function FmEmpty({ loc, q }) {
  const t = q ? ["Sin resultados", `Nada coincide con «${q}».`] : loc === "trash" ? ["La papelera está vacía", "Lo que elimines aparecerá aquí."] : loc === "recent" ? ["Aún no hay archivos recientes", "Los archivos que abras o edites aparecerán aquí."] : loc.startsWith("tag:") ? ["Sin elementos con esta etiqueta", "Etiqueta archivos con clic derecho."] : ["Esta carpeta está vacía", "Usa «Nuevo» o arrastra archivos hasta aquí."];
  return (
    <div data-empty="1" className="h-full min-h-[220px] grid place-items-center text-center p-6">
      <div data-empty="1"><div className="mx-auto w-24 h-20 opacity-90" data-empty="1">{q ? <Search size={56} className="mx-auto muted" /> : <FolderArt count={0} />}</div>
        <p className="font-display font-bold text-[16px] mt-3">{t[0]}</p><p className="muted text-[13px] mt-1">{t[1]}</p></div>
    </div>
  );
}

function FileManager({ p, compact, openApp }) {
  const c = useFmCore({ p, openApp, compact });
  const win = useContext(WinCtx);
  const rootRef = useRef(null), scrollRef = useRef(null);
  const [details, setDetails] = useState(false);
  const [sbOpen, setSbOpen] = useState(false);
  const { fs, nodes, map, live, counts, loc, items, sel, view, eff } = c;
  const inTrash = loc === "trash";
  const bounds = () => ({ w: rootRef.current?.clientWidth ?? 600, h: rootRef.current?.clientHeight ?? 400 });
  const rel = (x, y) => { const r = rootRef.current.getBoundingClientRect(); return { x: x - r.left, y: y - r.top }; };
  const dragWin = win && !compact ? { onPointerDown: (e) => { if (e.target === e.currentTarget) win.startDrag(e); }, onDoubleClick: (e) => { if (e.target === e.currentTarget) win.toggleMax(); } } : {};
  const pinned = live.list.filter((n) => n.kind === "folder" && n.pinned);
  const trashCount = nodes.filter((n) => n.trashed).length;
  const filesGb = live.list.reduce((s, n) => s + (n.kind === "folder" ? 0 : n.size ?? 0), 0) / 1e9;
  const usedGb = totalGb(p) + filesGb;
  const selNode = sel.length === 1 ? map.get(sel[0]) : null;
  const qlNode = c.ql ? map.get(c.ql) : null;
  const qlList = items.filter((n) => n.kind !== "folder");

  const sortItems = SORTS.map((s) => ({ icon: ArrowUpDown, label: s.label, hint: c.sort.key === s.id ? (c.sort.dir > 0 ? "↑" : "↓") : undefined, run: () => c.setSort((v) => ({ key: s.id, dir: v.key === s.id ? -v.dir : 1 })) }));
  const newItems = FM_NEW.map((d) => ({ icon: d.kind === "folder" ? FolderPlus : FilePlus, label: d.label, run: () => c.newItem(d) }));
  const itemMenu = (n) => {
    const ids = c.targetsOf(n), one = ids.length === 1;
    if (inTrash) return [{ icon: Undo2, label: "Restaurar", run: () => { fs.restore(ids); c.clearSel(); } }, { icon: Trash2, label: "Eliminar definitivamente", danger: true, run: () => c.del(ids) }];
    const assoc = FM_ASSOC[n.kind];
    return [
      { icon: n.kind === "folder" ? Folder : Eye, label: n.kind === "folder" ? "Abrir" : "Vista rápida", run: () => c.open(n), hint: n.kind === "folder" ? "Enter" : "Espacio" },
      assoc && one && { icon: ExternalLink, label: `Abrir con ${fmApp(assoc).name}`, disabled: !c.canOpen(n), hint: c.canOpen(n) ? undefined : "No instalada", run: () => c.openWith(n) },
      null,
      one && { icon: Pencil, label: "Renombrar", hint: "F2", run: () => { c.setSel([n.id]); c.setRenaming(n.id); } },
      { icon: Copy, label: "Duplicar", run: () => fs.duplicate(ids) },
      { icon: Copy, label: "Copiar", hint: "Ctrl+C", run: () => { c.setClip({ ids, cut: false }); c.notify("Copiado al portapapeles"); } },
      { icon: Scissors, label: "Cortar", hint: "Ctrl+X", run: () => { c.setClip({ ids, cut: true }); c.notify("Listo para mover"); } },
      null,
      { tags: true, active: one ? n.tags : [], run: (t, on) => c.setTags(ids, t, on) },
      n.kind === "folder" && one && { icon: Pin, label: n.pinned ? "Quitar de favoritos" : "Fijar en favoritos", run: () => fs.pin(n.id, !n.pinned) },
      null,
      { icon: Trash2, label: "Mover a la papelera", danger: true, hint: "Supr", run: () => c.del(ids) },
    ].filter((x) => x !== false);
  };
  const bgMenu = () => [
    ...(c.isFolder ? [...newItems.slice(0, 2), null, { icon: ClipboardPaste, label: "Pegar", disabled: !c.clip, hint: "Ctrl+V", run: c.paste }] : []),
    ...(inTrash ? [{ icon: Trash2, label: "Vaciar papelera", danger: true, disabled: !trashCount, run: () => { fs.emptyTrash(); c.notify("Papelera vaciada"); } }] : []),
    ...(items.length ? [null, { icon: CheckSquare, label: "Seleccionar todo", hint: "Ctrl+A", run: () => c.setSel(items.map((x) => x.id)) }] : []),
  ].filter((x, i, a) => !(x === null && (i === 0 || a[i + 1] === undefined)));
  const onCtx = (e, n, anchorBtn) => {
    e.preventDefault(); e.stopPropagation();
    if (!c.sel.includes(n.id)) { c.setSel([n.id]); c.setAnchor(n.id); }
    const pt = anchorBtn ? rel(e.currentTarget.getBoundingClientRect().left, e.currentTarget.getBoundingClientRect().bottom) : rel(e.clientX, e.clientY);
    c.setMenu({ ...pt, items: cleanHints(itemMenu(n)) });
  };
  const onBgCtx = (e) => { if (e.target.closest("[data-id]")) return; e.preventDefault(); const it = bgMenu(); if (it.length) c.setMenu({ ...rel(e.clientX, e.clientY), items: it }); };
  const anchorMenu = (e, items) => { const r = e.currentTarget.getBoundingClientRect(), b = rootRef.current.getBoundingClientRect(); c.setMenu({ x: r.left - b.left, y: r.bottom - b.top + 4, items: cleanHints(items) }); };
  const cleanHints = (items) => (compact ? items.map((i) => (i && i.hint && i.hint !== "No instalada" ? { ...i, hint: undefined } : i)) : items);
  const h = { ...c.handlers, ctx: onCtx };

  useEffect(() => { const id = sel[sel.length - 1]; if (id) scrollRef.current?.querySelector(`[data-id="${id}"]`)?.scrollIntoView({ block: "nearest" }); }, [sel]);

  const onKey = (e) => {
    if (/^(INPUT|TEXTAREA)$/.test(e.target.tagName)) return;
    const mod = e.ctrlKey || e.metaKey, ids = items.map((x) => x.id), last = sel[sel.length - 1];
    if (e.key === "Enter" && selNode) { e.preventDefault(); c.open(selNode); }
    else if (e.key === "F2" && selNode && !inTrash) { e.preventDefault(); c.setRenaming(selNode.id); }
    else if ((e.key === "Delete" || (e.key === "Backspace" && mod)) && sel.length) { e.preventDefault(); c.del(sel); }
    else if (e.key === " " && selNode && selNode.kind !== "folder") { e.preventDefault(); c.setQl(selNode.id); }
    else if (mod && e.key.toLowerCase() === "a") { e.preventDefault(); c.setSel(ids); }
    else if (mod && e.key.toLowerCase() === "c" && sel.length) { e.preventDefault(); c.setClip({ ids: sel, cut: false }); c.notify("Copiado al portapapeles"); }
    else if (mod && e.key.toLowerCase() === "x" && sel.length) { e.preventDefault(); c.setClip({ ids: sel, cut: true }); c.notify("Listo para mover"); }
    else if (mod && e.key.toLowerCase() === "v") { e.preventDefault(); c.paste(); }
    else if (mod && e.shiftKey && e.key.toLowerCase() === "n") { e.preventDefault(); c.newItem(FM_NEW[0]); }
    else if (e.altKey && e.key === "ArrowLeft") { e.preventDefault(); c.back(); }
    else if (e.altKey && e.key === "ArrowRight") { e.preventDefault(); c.fwd(); }
    else if (e.key === "Escape") { c.clearSel(); c.setQ(""); }
    else if (e.key.startsWith("Arrow") && ids.length) {
      e.preventDefault();
      const cols = view === "grid" && scrollRef.current ? Math.max(1, Math.floor((scrollRef.current.clientWidth - 12) / 116)) : 1;
      const d = { ArrowLeft: view === "grid" ? -1 : 0, ArrowRight: view === "grid" ? 1 : 0, ArrowUp: -cols, ArrowDown: cols }[e.key];
      const i = last ? ids.indexOf(last) : -1, j = i < 0 ? 0 : Math.max(0, Math.min(ids.length - 1, i + d));
      if (e.shiftKey && c.anchor) { const a = ids.indexOf(c.anchor); c.setSel(ids.slice(Math.min(a, j), Math.max(a, j) + 1)); }
      else { c.setSel([ids[j]]); c.setAnchor(ids[j]); }
    }
  };

  const locLabel = loc === "recent" ? "Recientes" : loc === "trash" ? "Papelera" : loc.startsWith("tag:") ? `Etiqueta · ${FM_TAGS.find((t) => t.id === loc.slice(4))?.label}` : map.get(loc)?.name ?? "Inicio";
  const crumbs = c.isFolder ? pathOf(map, loc) : [];
  const shown = crumbs.length > 3 ? crumbs.slice(-3) : crumbs;

  const body = (
    <div ref={scrollRef} className="scroll-y flex-1 min-h-0 min-w-0 p-2" role="listbox" aria-label={locLabel} aria-multiselectable="true"
      onClick={(e) => { if (!e.target.closest("[data-id]")) c.clearSel(); }} onContextMenu={onBgCtx}>
      {!items.length ? <FmEmpty loc={loc} q={c.q} /> : view === "grid" ? (
        <div style={{ display: "grid", gridTemplateColumns: `repeat(auto-fill, minmax(${compact ? 96 : 112}px, 1fr))`, gap: 4 }}>
          {items.map((n) => <FmItem key={n.id} n={n} mode="grid" compact={compact} p={p} h={h} selected={sel.includes(n.id)} renaming={c.renaming === n.id} count={counts.get(n.id) ?? 0} dropOn={c.dropOn === n.id} />)}
        </div>
      ) : (
        <div className="flex flex-col">
          {!compact && (
            <div className="grid gap-3 px-2.5 h-8 items-center sticky top-0 z-[1] text-[11.5px] font-semibold muted" style={{ gridTemplateColumns: "minmax(0,1fr) 128px 76px", background: "var(--surface)" }}>
              {[["name", "Nombre"], ["date", "Modificado"], ["size", "Tamaño"]].map(([k, l]) => (
                <button key={k} type="button" className={`text-left flex items-center gap-1 hover:text-[color:var(--text)] ${k === "size" ? "justify-end" : ""}`} onClick={() => !(loc === "recent" || inTrash) && c.setSort((v) => ({ key: k, dir: v.key === k ? -v.dir : 1 }))}>
                  {l}{eff.key === k && <ChevronDown size={12} style={{ transform: eff.dir > 0 ? "rotate(180deg)" : "none" }} />}
                </button>
              ))}
            </div>
          )}
          {items.map((n) => <FmItem key={n.id} n={n} mode="list" compact={compact} p={p} h={h} selected={sel.includes(n.id)} renaming={c.renaming === n.id} count={counts.get(n.id) ?? 0} dropOn={c.dropOn === n.id} />)}
        </div>
      )}
    </div>
  );

  const viewToggle = (
    <div role="radiogroup" aria-label="Vista" className="segmented dense flex-none" style={{ width: 84 }}>
      {[["grid", LayoutGrid, "Cuadrícula"], ["list", List, "Lista"]].map(([id, Ico, l]) => (
        <button key={id} type="button" role="radio" aria-checked={view === id} aria-label={l} title={l} onClick={() => c.setView(id)}>
          {view === id && <motion.i layoutId="fm-view-pill" className="pill" transition={{ type: "spring", stiffness: 500, damping: 36 }} />}
          <span><Ico size={15} /></span>
        </button>
      ))}
    </div>
  );
  const searchField = (cls = "") => (
    <label className={`relative flex items-center ${cls}`}>
      <Search size={14} className="muted absolute left-2.5 pointer-events-none" />
      <input type="search" value={c.q} onChange={(e) => c.setQ(e.target.value)} placeholder={c.isFolder ? "Buscar aquí" : "Buscar"} aria-label="Buscar archivos"
        className="field !h-8 !pl-8 !pr-2 !text-[13px] w-full" onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") { c.setQ(""); e.currentTarget.blur(); } }} />
    </label>
  );
  const pasteBar = c.clip && c.isFolder && (
    <div className="flex items-center gap-2 px-3 py-2 border-t hairline flex-none">
      <span className="text-[12.5px] flex-1">{c.clip.ids.length} elemento{c.clip.ids.length === 1 ? "" : "s"} {c.clip.cut ? "para mover" : "copiado" + (c.clip.ids.length === 1 ? "" : "s")}</span>
      <button type="button" className="btn btn-soft !h-8" onClick={() => c.setClip(null)}>Cancelar</button>
      <button type="button" className="btn btn-primary !h-8" onClick={c.paste}><ClipboardPaste size={15} />Pegar aquí</button>
    </div>
  );

  let main;
  if (compact && c.mroot) {
    main = (
      <div className="flex flex-col h-full min-h-0" data-compact="1">
        <div className="px-3 pt-1 pb-2 flex-none">{searchField()}</div>
        {c.q.trim() ? (
          <>{body}</>
        ) : (
          <div className="flex-1 min-h-0">
            <FmSidebar compact loc={null} go={c.go} pinned={pinned} trashCount={trashCount} dnd={null} usedGb={usedGb} filesGb={filesGb} />
          </div>
        )}
      </div>
    );
  } else if (compact) {
    const par = c.isFolder ? map.get(loc)?.parent : null;
    main = (
      <div className="flex flex-col h-full min-h-0" data-compact="1">
        <div className="flex items-center gap-1 px-2 h-12 flex-none">
          <button type="button" className="icon-btn" aria-label="Atrás" onClick={() => (par && map.has(par) ? c.go(par) : c.setMroot(true))}><ChevronLeft size={20} /></button>
          <h2 className="font-display font-bold text-[17px] flex-1 truncate">{locLabel}</h2>
          {c.selectMode ? <button type="button" className="btn btn-soft !h-8" onClick={() => { c.setSelectMode(false); c.clearSel(); }}>Listo</button> : (
            <>
              <button type="button" className="icon-btn" aria-label={view === "grid" ? "Ver como lista" : "Ver como cuadrícula"} onClick={() => c.setView(view === "grid" ? "list" : "grid")}>{view === "grid" ? <List size={18} /> : <LayoutGrid size={18} />}</button>
              <button type="button" className="icon-btn" aria-label="Más opciones" onClick={(e) => anchorMenu(e, [
                ...(c.isFolder ? [...newItems.slice(0, 2), null] : []), { icon: CheckSquare, label: "Seleccionar elementos", run: () => c.setSelectMode(true) }, null, ...sortItems,
                ...(inTrash ? [null, { icon: Trash2, label: "Vaciar papelera", danger: true, disabled: !trashCount, run: () => { fs.emptyTrash(); c.notify("Papelera vaciada"); } }] : []),
              ])}><MoreHorizontal size={18} /></button>
            </>
          )}
        </div>
        <div className="px-3 pb-2 flex-none">{searchField()}</div>
        {body}
        {c.selectMode && sel.length > 0 && (
          <div className="flex items-center justify-around gap-1 px-2 py-2 border-t hairline flex-none">
            {(inTrash ? [[Undo2, "Restaurar", () => { fs.restore(sel); c.clearSel(); }]] : [[Copy, "Duplicar", () => fs.duplicate(sel)], [Copy, "Copiar", () => { c.setClip({ ids: sel, cut: false }); c.notify("Copiado"); c.setSelectMode(false); c.clearSel(); }], [Scissors, "Cortar", () => { c.setClip({ ids: sel, cut: true }); c.notify("Listo para mover"); c.setSelectMode(false); c.clearSel(); }]]).concat([[Trash2, inTrash ? "Eliminar" : "Papelera", () => c.del(sel)]]).map(([I, l, f]) => (
              <button key={l} type="button" className="flex flex-col items-center gap-1 text-[11px] font-medium px-3 py-1" onClick={f}><I size={20} />{l}</button>
            ))}
          </div>
        )}
        {pasteBar}
      </div>
    );
  } else {
    main = (
      <div className="flex h-full min-h-0 min-w-0">
        <aside className="w-[196px] flex-none border-r hairline h-full min-h-0" style={{ background: "var(--side)" }}>
          <FmSidebar loc={loc} go={c.go} pinned={pinned} trashCount={trashCount} dnd={c.dnd} usedGb={usedGb} filesGb={filesGb} handlers={dragWin} />
        </aside>
        <div className="flex-1 min-w-0 flex flex-col">
          <div className="flex items-center gap-1.5 px-3 h-[52px] flex-none border-b hairline select-none" {...dragWin}>
            <button type="button" className="icon-btn" aria-label="Atrás" disabled={c.hist.i === 0} style={{ opacity: c.hist.i === 0 ? 0.35 : 1 }} onClick={c.back}><ChevronLeft size={18} /></button>
            <button type="button" className="icon-btn" aria-label="Adelante" disabled={c.hist.i >= c.hist.s.length - 1} style={{ opacity: c.hist.i >= c.hist.s.length - 1 ? 0.35 : 1 }} onClick={c.fwd}><ChevronRight size={18} /></button>
            <nav aria-label="Ruta" className="flex items-center min-w-0 flex-1 overflow-hidden ml-1 gap-0.5" {...dragWin}>
              {c.isFolder ? shown.map((n, i) => (
                <React.Fragment key={n.id}>
                  {i > 0 && <ChevronRight size={13} className="muted flex-none" />}
                  <button type="button" className="fm-crumb truncate" aria-current={n.id === loc ? "page" : undefined} onClick={() => c.go(n.id)} {...c.dnd(n.id)}>{n.name}</button>
                </React.Fragment>
              )) : <span className="font-semibold text-[13px] px-2 truncate">{locLabel}</span>}
            </nav>
            {searchField("w-[170px] flex-none")}
            <button type="button" className="icon-btn" aria-label="Ordenar" title="Ordenar" disabled={loc === "recent" || inTrash} onClick={(e) => anchorMenu(e, sortItems)}><ArrowUpDown size={17} /></button>
            {viewToggle}
            {inTrash ? <button type="button" className="btn btn-soft !h-8" disabled={!trashCount} onClick={() => { fs.emptyTrash(); c.notify("Papelera vaciada"); }}><Trash2 size={15} />Vaciar</button>
              : <button type="button" className="btn btn-primary !h-8 !px-3" disabled={!c.isFolder} onClick={(e) => anchorMenu(e, newItems)}><Plus size={15} />Nuevo</button>}
            <button type="button" className="icon-btn" aria-label="Panel de detalles" aria-pressed={details} title="Detalles" style={details ? { color: "var(--accent-text)", background: "var(--accent-soft)" } : undefined} onClick={() => setDetails((v) => !v)}><PanelRight size={17} /></button>
          </div>
          <div className="flex flex-1 min-h-0">
            {body}
            <AnimatePresence initial={false}>
              {details && (
                <motion.aside key="det" className="flex-none overflow-hidden border-l hairline" initial={{ width: 0 }} animate={{ width: 240 }} exit={{ width: 0 }} transition={{ type: "spring", stiffness: 420, damping: 40 }}>
                  <div style={{ width: 240 }} className="h-full">
                    <DetailsPane node={selNode} nodes={nodes} selCount={sel.length} p={p} canOpen={selNode ? c.canOpen(selNode) : false}
                      onTag={(t, on) => selNode && c.setTags([selNode.id], t, on)} onRename={() => selNode && c.setRenaming(selNode.id)} onOpenWith={() => selNode && c.openWith(selNode)} />
                  </div>
                </motion.aside>
              )}
            </AnimatePresence>
          </div>
          {pasteBar}
          <div className="h-7 flex-none flex items-center gap-3 px-4 border-t hairline text-[11.5px] muted num">
            <span>{items.length} elemento{items.length === 1 ? "" : "s"}</span>
            {sel.length > 0 && <span>{sel.length} seleccionado{sel.length === 1 ? "" : "s"}</span>}
            <span className="ml-auto">{(DISK_GB - usedGb).toFixed(0)} GB disponibles</span>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div ref={rootRef} tabIndex={0} onKeyDown={onKey} className="relative h-full w-full min-h-0 overflow-hidden outline-none" style={{ background: "var(--surface-fm, transparent)" }}>
      {main}
      <AnimatePresence>{c.menu && <CtxMenu key="m" {...c.menu} bounds={bounds()} onClose={() => c.setMenu(null)} />}</AnimatePresence>
      <AnimatePresence>
        {qlNode && <QuickLook key="ql" node={qlNode} count={qlList.length} p={p} canOpen={c.canOpen(qlNode)} onClose={() => c.setQl(null)} openWith={() => c.openWith(qlNode)}
          onNav={(d) => { const i = qlList.findIndex((x) => x.id === qlNode.id); const nx = qlList[(i + d + qlList.length) % qlList.length]; if (nx) { c.setQl(nx.id); c.setSel([nx.id]); } }} />}
      </AnimatePresence>
      <AnimatePresence>
        {c.toast && (
          <motion.div key={c.toast.id} role="status" className="glass absolute left-1/2 bottom-4 z-[95] rounded-full flex items-center gap-3 pl-4 pr-2 h-10 text-[13px] font-medium max-w-[92%]" style={{ x: "-50%" }}
            initial={{ opacity: 0, y: 16 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 8 }}>
            <span className="truncate">{c.toast.text}</span>
            {c.toast.undo && <button type="button" className="btn btn-soft !h-7 !px-3 !text-[12.5px]" onClick={() => { c.toast.undo(); c.setToast(null); }}><Undo2 size={13} />Deshacer</button>}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

/* ══ AJUSTES ══ */
const SET_GROUPS = [
  { group: "Personal", items: [
    { id: "cuenta", label: "Tu cuenta", icon: User, color: "#5b5fe0", desc: "Nombre, usuario y contraseña", kw: "usuario nombre contrasena avatar inicio de sesion perfil" },
    { id: "red", label: "Red y Wi‑Fi", icon: Wifi, color: "#3a8ae8", desc: "Conéctate a una red", kw: "internet conexion wifi inalambrica" },
    { id: "apariencia", label: "Apariencia", icon: Palette, color: "#d65ab0", desc: "Tema, acento, fondo y dock", kw: "tema oscuro claro color fondo pantalla transparencia dock" },
    { id: "idioma", label: "Idioma y región", icon: Languages, color: "#1fa971", desc: "Idioma, teclado y hora", kw: "idioma region teclado hora formato" },
  ] },
  { group: "Sistema", items: [
    { id: "apps", label: "Aplicaciones", icon: LayoutGrid, color: "#e8763a", desc: "Tienda e instaladas", kw: "tienda instalar programas software" },
    { id: "almacenamiento", label: "Almacenamiento", icon: HardDrive, color: "#7d83a8", desc: "Uso del disco", kw: "disco espacio papelera archivos" },
    { id: "privacidad", label: "Privacidad y seguridad", icon: ShieldCheck, color: "#2fa59f", desc: "Actualizaciones, cifrado y permisos", kw: "actualizaciones cifrado telemetria permisos aislamiento" },
    { id: "atajos", label: "Atajos de teclado", icon: Keyboard, color: "#c9803a", desc: "Combinaciones útiles", kw: "teclas combinaciones ctrl" },
    { id: "acerca", label: "Acerca de Cairn", icon: Info, color: "#6a6fe0", desc: "Versión y marca", kw: "version microkernel tarn marca logo reiniciar" },
  ] },
];
const SET_ALL = SET_GROUPS.flatMap((g) => g.items);

function SetChip({ s, size = 26 }) {
  const I = s.icon;
  return <span className="set-chip" style={{ width: size, height: size, background: `linear-gradient(160deg, color-mix(in srgb, ${s.color} 72%, white), ${s.color})` }}><I size={size * 0.58} strokeWidth={2.2} /></span>;
}

function Kbd({ children }) {
  return <kbd className="num inline-flex items-center justify-center min-w-[24px] h-6 px-1.5 rounded-md text-[11.5px] font-semibold" style={{ background: "var(--card)", boxShadow: "inset 0 0 0 1px var(--line-strong), 0 1px 0 var(--line-strong)", fontFamily: "inherit" }}>{children}</kbd>;
}

function SettingsStorage({ p }) {
  const { fs } = useCtx();
  const live = useMemo(() => { const bad = new Set(); fs.nodes.forEach((n) => { if (n.trashed) { bad.add(n.id); descendantsOf(fs.nodes, n.id).forEach((x) => bad.add(x)); } }); return fs.nodes.filter((n) => !bad.has(n.id)); }, [fs.nodes]);
  const files = live.reduce((s, n) => s + (n.kind === "folder" ? 0 : n.size ?? 0), 0) / 1e9;
  const trash = fs.nodes.filter((n) => n.trashed);
  const trashGb = trash.reduce((s, n) => s + (n.kind === "folder" ? folderSize(fs.nodes, n.id) : n.size ?? 0), 0) / 1e9;
  const apps = Math.max(0, totalGb(p) - BASE_SYSTEM_GB);
  const used = totalGb(p) + files + trashGb;
  const parts = [{ id: "s", name: "Sistema", v: BASE_SYSTEM_GB, c: "#7d83a8" }, { id: "a", name: "Aplicaciones", v: apps, c: "var(--accent)" }, { id: "f", name: "Tus archivos", v: files, c: "#1fa971" }, { id: "t", name: "Papelera", v: trashGb, c: "#e5565f" }];
  return (
    <div className="flex flex-col gap-4">
      <div className="card p-5">
        <div className="flex items-baseline justify-between gap-3 flex-wrap">
          <p className="font-display font-bold text-[28px] num leading-none">{used.toFixed(1)} GB <span className="muted font-medium text-[14px]">de {DISK_GB} GB</span></p>
          <span className="muted text-[12.5px] num">{(DISK_GB - used).toFixed(1)} GB libres</span>
        </div>
        <div className="flex h-3 rounded-full overflow-hidden gap-[2px] mt-4" style={{ background: "var(--track)" }} role="img" aria-label="Distribución del almacenamiento">
          {parts.map((x) => <motion.i key={x.id} className="block h-full" style={{ background: x.c }} initial={false} animate={{ width: `${Math.max(0.6, (x.v / DISK_GB) * 100)}%` }} transition={{ type: "spring", stiffness: 200, damping: 28 }} />)}
        </div>
        <ul className="grid grid-cols-1 @sm:grid-cols-2 gap-x-6 gap-y-2 mt-4">
          {parts.map((x) => <li key={x.id} className="flex items-center gap-2 text-[13px]"><i className="block w-2.5 h-2.5 rounded-full flex-none" style={{ background: x.c }} /><span className="flex-1">{x.name}</span><span className="muted num">{x.v.toFixed(1)} GB</span></li>)}
        </ul>
        <p className="muted text-[11.5px] mt-3">Cifras provisionales de diseño; el disco de {DISK_GB} GB es ilustrativo.</p>
      </div>
      <SettingRow icon={Trash2} title="Papelera" desc={trash.length ? `${trash.length} elemento${trash.length === 1 ? "" : "s"} · ${fmtBytes(trashGb * 1e9)}` : "La papelera está vacía"} off={!trash.length}
        control={<button id="btn-vaciar-papelera" type="button" className="btn btn-soft !h-9" disabled={!trash.length} onClick={fs.emptyTrash}>Vaciar</button>} />
      <div className="card p-5"><p className="font-semibold mb-3">Aplicaciones instaladas</p><StorageMeter p={p} /></div>
    </div>
  );
}

function SettingsShortcuts() {
  const groups = [
    ["Sistema", [["Buscar aplicaciones y acciones", ["Ctrl", "K"]], ["Cerrar paneles y menús", ["Esc"]]]],
    ["Archivos", [["Vista rápida", ["Espacio"]], ["Abrir", ["Enter"]], ["Renombrar", ["F2"]], ["Mover a la papelera", ["Supr"]], ["Seleccionar todo", ["Ctrl", "A"]], ["Copiar · Cortar · Pegar", ["Ctrl", "C / X / V"]], ["Nueva carpeta", ["Ctrl", "Mayús", "N"]], ["Atrás · Adelante", ["Alt", "← / →"]]]],
  ];
  return (
    <div className="flex flex-col gap-4">
      {groups.map(([g, rows]) => (
        <div key={g} className="card p-1.5">
          <p className="text-[11px] font-bold uppercase tracking-wider muted px-3 pt-2 pb-1">{g}</p>
          {rows.map(([l, keys]) => (
            <div key={l} className="flex items-center justify-between gap-3 px-3 py-2.5 border-b hairline last:border-0 text-[13.5px]"><span>{l}</span><span className="flex gap-1">{keys.map((k) => <Kbd key={k}>{k}</Kbd>)}</span></div>
          ))}
        </div>
      ))}
    </div>
  );
}

function SettingsAbout({ p, reset }) {
  const { openBrand, device } = useCtx();
  const rows = [["Sistema", "Cairn OS"], ["Versión", "0.1 · prototipo de interfaz"], ["Núcleo", "Microkernel escrito en Tarn"], ["Vista", device === "phone" ? "Móvil" : "PC"], ["Disco", `${DISK_GB} GB (ilustrativo)`]];
  return (
    <div className="flex flex-col gap-4">
      <div className="card p-6 flex flex-col items-center text-center gap-3">
        <CairnIcon size={84} />
        <div><h3 className="font-display font-bold text-[26px] leading-none">Cairn OS</h3><p className="accent-text font-semibold mt-1.5">Tu sistema. Tus reglas.</p></div>
        <p className="muted text-[12.5px] max-w-[44ch]">Este es un prototipo interactivo: las aplicaciones, los archivos y las cifras son datos de ejemplo.</p>
      </div>
      <div className="card px-4 py-1">
        {rows.map(([k, v]) => <div key={k} className="flex items-baseline justify-between gap-3 py-2.5 border-b hairline last:border-0 text-[13px]"><span className="muted">{k}</span><span className="font-semibold text-right">{v}</span></div>)}
      </div>
      <div className="card px-4 py-1">
        <p className="text-[11px] font-bold uppercase tracking-wider muted pt-3 pb-1">Tu configuración</p>
        {prefsDigest(p).map(([k, v]) => <div key={k} className="flex items-baseline justify-between gap-3 py-2 border-b hairline last:border-0 text-[13px]"><span className="muted flex-none">{k}</span><span className="font-semibold text-right">{v}</span></div>)}
      </div>
      <div className="flex flex-wrap gap-2">
        <button id="btn-marca-ajustes" type="button" className="btn btn-soft" onClick={openBrand}><Shapes size={16} />Identidad de marca</button>
        <button id="btn-reiniciar-ajustes" type="button" className="btn btn-soft" onClick={reset}><RotateCcw size={16} />Reiniciar onboarding</button>
      </div>
    </div>
  );
}

function SettingsBody({ id, p, set, reset, goSec }) {
  switch (id) {
    case "cuenta": return <StepUser p={p} set={set} />;
    case "red": return <StepWifi p={p} set={set} />;
    case "apariencia": return <StepAppearance p={p} set={set} />;
    case "idioma": return <StepLanguage p={p} set={set} />;
    case "apps": return <StepStore p={p} set={set} goTo={() => goSec("red")} />;
    case "privacidad": return <StepPrivacy p={p} set={set} />;
    case "almacenamiento": return <SettingsStorage p={p} />;
    case "atajos": return <SettingsShortcuts />;
    default: return <SettingsAbout p={p} reset={reset} />;
  }
}

function SettingsApp({ p, set, reset, compact }) {
  const win = useContext(WinCtx);
  const [sec, setSec] = useState(compact ? null : "cuenta");
  const [q, setQ] = useState("");
  const nq = norm_(q.trim());
  const match = (s) => !nq || norm_(`${s.label} ${s.kw} ${s.desc}`).includes(nq);
  const cur = SET_ALL.find((s) => s.id === sec);
  const dragWin = win && !compact ? { onPointerDown: (e) => { if (e.target === e.currentTarget) win.startDrag(e); }, onDoubleClick: (e) => { if (e.target === e.currentTarget) win.toggleMax(); } } : {};
  const name = p.user.name.trim();
  const userCard = (
    <button type="button" className="flex items-center gap-3 w-full text-left rounded-xl p-2.5 transition-colors hover:bg-[color:var(--card-hover)]" style={{ background: "var(--card)" }} onClick={() => setSec("cuenta")}>
      {name ? <Avatar user={p.user} size={40} /> : <CairnIcon size={40} />}
      <span className="min-w-0 flex-1"><span className="block font-semibold text-[14px] truncate">{name || "Tu cuenta"}</span><span className="block muted text-[12px] truncate">{p.user.username ? `@${p.user.username}` : "Cuenta local"}</span></span>
      {compact && <ChevronRight size={16} className="muted" />}
    </button>
  );
  const search = (
    <label className="relative flex items-center">
      <Search size={14} className="muted absolute left-2.5 pointer-events-none" />
      <input id="ajustes-buscar" type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar en Ajustes" aria-label="Buscar en Ajustes" className="field !h-9 !pl-8 !text-[13.5px] w-full" />
    </label>
  );
  const groups = SET_GROUPS.map((g) => ({ ...g, items: g.items.filter(match) })).filter((g) => g.items.length);
  const none = !groups.length && <p className="muted text-[13px] text-center py-6">Sin resultados para «{q}».</p>;

  if (compact) {
    return (
      <div className="h-full min-h-0 flex flex-col">
        <AnimatePresence mode="wait" initial={false}>
          {!sec ? (
            <motion.div key="list" className="scroll-y flex-1 min-h-0 px-4 pb-10 flex flex-col gap-4" initial={{ opacity: 0, x: -16 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: -16 }} transition={{ duration: 0.18 }}>
              {search}{!nq && userCard}
              {groups.map((g) => (
                <div key={g.group}>
                  <p className="fm-head !pt-0">{g.group}</p>
                  <div className="card p-1">
                    {g.items.map((s) => (
                      <button key={s.id} type="button" className="flex items-center gap-3 w-full h-[54px] px-2.5 rounded-xl text-left active:bg-[color:var(--card-hover)]" onClick={() => setSec(s.id)}>
                        <SetChip s={s} size={32} /><span className="flex-1 min-w-0"><span className="block font-medium text-[15px] truncate">{s.label}</span><span className="block muted text-[12px] truncate">{s.desc}</span></span><ChevronRight size={16} className="muted" />
                      </button>
                    ))}
                  </div>
                </div>
              ))}
              {none}
            </motion.div>
          ) : (
            <motion.div key={sec} className="flex-1 min-h-0 flex flex-col" initial={{ opacity: 0, x: 24 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: 24 }} transition={{ duration: 0.18 }}>
              <div className="flex items-center gap-1 px-2 h-12 flex-none">
                <button type="button" className="icon-btn" aria-label="Volver a Ajustes" onClick={() => setSec(null)}><ChevronLeft size={20} /></button>
                <SetChip s={cur} size={24} /><h2 className="font-display font-bold text-[17px] ml-1.5 truncate">{cur.label}</h2>
              </div>
              <div className="scroll-y flex-1 min-h-0 px-4 pb-14 pt-1"><SettingsBody id={sec} p={p} set={set} reset={reset} goSec={setSec} /></div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    );
  }
  return (
    <div className="flex h-full min-h-0">
      <aside className="w-[236px] flex-none border-r hairline h-full min-h-0 flex flex-col" style={{ background: "var(--side)" }}>
        <div className="flex-none" style={{ height: 46 }} {...dragWin} />
        <div className="px-3 flex flex-col gap-2.5 flex-none">{search}{!nq && userCard}</div>
        <nav aria-label="Secciones de Ajustes" className="scroll-y flex-1 min-h-0 px-3 pb-3">
          {groups.map((g) => (
            <div key={g.group}><p className="fm-head">{g.group}</p>
              {g.items.map((s) => (
                <button key={s.id} type="button" className="set-nav" aria-current={sec === s.id ? "page" : undefined} onClick={() => setSec(s.id)}><SetChip s={s} /><span className="truncate">{s.label}</span></button>
              ))}
            </div>
          ))}
          {none}
        </nav>
      </aside>
      <section className="flex-1 min-w-0 flex flex-col">
        <div className="flex items-center gap-3 px-6 h-[60px] flex-none border-b hairline" {...dragWin}>
          {cur && <SetChip s={cur} size={30} />}
          <div className="min-w-0 pointer-events-none"><h2 className="font-display font-bold text-[19px] leading-tight truncate">{cur?.label ?? "Ajustes"}</h2>{cur && <p className="muted text-[12px] truncate">{cur.desc}</p>}</div>
        </div>
        <div className="scroll-y flex-1 min-h-0">
          <AnimatePresence mode="wait" initial={false}>
            <motion.div key={sec} className="@container p-6 max-w-[660px] mx-auto" initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.16 }}>
              {cur ? <SettingsBody id={sec} p={p} set={set} reset={reset} goSec={setSec} /> : <p className="muted">Elige una sección.</p>}
            </motion.div>
          </AnimatePresence>
        </div>
      </section>
    </div>
  );
}


/* ── PC ─────────────────────────────────────────────────────────── */

function TL({ kind, label, onClick }) {
  const c = { close: "#ff5f57", min: "#febc2e", max: "#28c840" }[kind];
  const G = { close: X, min: Minus, max: Plus }[kind];
  return <button type="button" className="tl" aria-label={label} title={label} style={{ background: c }} onClick={onClick}><G size={9} strokeWidth={3.4} /></button>;
}

const APP_SIZES = { archivos: { w: 940, h: 590 }, ajustes: { w: 880, h: 590 }, navegador: { w: 1040, h: 640 }, codigo: { w: 1000, h: 620 }, terminal: { w: 780, h: 470 }, fotos: { w: 980, h: 610 }, notas: { w: 780, h: 520 }, calculadora: { w: 340, h: 540 }, monitor: { w: 860, h: 580 } };
const BARE_APPS = new Set(Object.keys(APP_SIZES));

const WIN_SP = { type: "spring", stiffness: 300, damping: 30 };
const WIN_MIN_W = 320, WIN_MIN_H = 220;

function SnapMenu({ win, onPick }) {
  const opts = [
    { id: "max", label: win.max ? "Restaurar" : "Maximizar", fill: win.max ? null : [0, 0, 1, 1] },
    { id: "l", label: "Ocupar la mitad izquierda", fill: [0, 0, 0.5, 1] },
    { id: "r", label: "Ocupar la mitad derecha", fill: [0.5, 0, 0.5, 1] },
  ];
  return (
    <div role="menu" aria-label="Disposición de la ventana" className="pop absolute z-[60] flex gap-1.5 p-2" style={{ left: 8, top: 38 }} onPointerDown={(e) => e.stopPropagation()}>
      {opts.map((o) => (
        <button key={o.id} type="button" role="menuitem" aria-label={o.label} title={o.label} onClick={() => onPick(o.id)}
          className="relative rounded-md hover:bg-[color:var(--card-hover)] p-1">
          <span className="block relative rounded-[4px]" style={{ width: 42, height: 28, boxShadow: "inset 0 0 0 1.5px var(--line-strong)" }}>
            {o.fill ? <i className="absolute block rounded-[3px]" style={{ left: `${o.fill[0] * 100}%`, top: `${o.fill[1] * 100}%`, width: `${o.fill[2] * 100}%`, height: `${o.fill[3] * 100}%`, background: "var(--accent)", opacity: 0.85, margin: 2, boxSizing: "border-box", transform: "scale(.94)" }} />
              : <i className="absolute block rounded-[3px]" style={{ left: "18%", top: "20%", width: "64%", height: "60%", background: "var(--accent)", opacity: 0.85 }} />}
          </span>
        </button>
      ))}
    </div>
  );
}

function Win({ win, app, rect, freeRect, active, areaRef, onGeom, onFocus, onClose, onMin, onToggleMax, setPreview, api, dockCenter, children }) {
  const bare = BARE_APPS.has(app.id);
  const x = useMotionValue(0), y = useMotionValue(0), scale = useMotionValue(1), opacity = useMotionValue(1);
  const [live, setLive] = useState(false);
  const [snapOpen, setSnapOpen] = useState(false);
  const hoverT = useRef(0);
  const free = !win.max && !win.snap;
  const rectRef = useRef(rect); rectRef.current = rect;

  useLayoutEffect(() => {
    const r = rectRef.current, from = win.from;
    if (from) {
      x.set(from.x - (r.x + r.w / 2)); y.set(from.y - (r.y + r.h / 2)); scale.set(0.12); opacity.set(0);
      animate(x, 0, WIN_SP); animate(y, 0, WIN_SP); animate(scale, 1, WIN_SP); animate(opacity, 1, { duration: 0.22 });
    } else {
      y.set(12); scale.set(0.95); opacity.set(0);
      animate(y, 0, WIN_SP); animate(scale, 1, WIN_SP); animate(opacity, 1, { duration: 0.2 });
    }
  }, []);

  const minimize = () => {
    const r = rectRef.current, c = dockCenter();
    const E = { duration: 0.36, ease: [0.5, 0, 0.9, 0.55] };
    if (c) Promise.all([animate(x, c.x - (r.x + r.w / 2), E), animate(y, c.y - (r.y + r.h / 2), E), animate(scale, 0.08, E), animate(opacity, 0, { duration: 0.3, delay: 0.06 })]).then(onMin);
    else Promise.all([animate(scale, 0.9, { duration: 0.18 }), animate(opacity, 0, { duration: 0.18 })]).then(onMin);
  };
  const close = () => Promise.all([animate(scale, 0.92, { duration: 0.16 }), animate(opacity, 0, { duration: 0.16 })]).then(onClose);
  useEffect(() => { api.current[win.id] = { minimize, close }; return () => { delete api.current[win.id]; }; });

  const startDrag = (e) => {
    if (e.button !== 0) return;
    onFocus();
    const box = areaRef.current.getBoundingClientRect();
    const sx = e.clientX, sy = e.clientY, r0 = rectRef.current, wasFree = free;
    let moved = false, base = null, zone = null;
    const move = (ev) => {
      const dx = ev.clientX - sx, dy = ev.clientY - sy;
      if (!moved) {
        if (Math.hypot(dx, dy) < 4) return;
        moved = true; setLive(true);
        if (wasFree) base = { ...r0 };
        else { const ratio = Math.min(0.9, Math.max(0.1, (sx - box.left - r0.x) / r0.w)); base = { w: freeRect.w, h: freeRect.h, x: sx - box.left - freeRect.w * ratio, y: r0.y }; }
      }
      const nx = Math.max(60 - base.w, Math.min(box.width - 60, base.x + dx)), ny = Math.max(0, Math.min(box.height - 40, base.y + dy));
      onGeom({ rect: { x: nx, y: ny, w: base.w, h: base.h }, max: false, snap: null });
      const px = ev.clientX - box.left, py = ev.clientY - box.top;
      const z = py <= 4 ? "max" : px <= 4 ? "l" : px >= box.width - 5 ? "r" : null;
      if (z !== zone) { zone = z; setPreview(z); }
    };
    const up = () => {
      window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up);
      setLive(false); setPreview(null);
      if (moved && zone) onGeom({ snapTo: zone });
    };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", up);
  };
  const startResize = (dir) => (e) => {
    e.stopPropagation(); e.preventDefault(); onFocus(); setLive(true);
    const box = areaRef.current.getBoundingClientRect(), sx = e.clientX, sy = e.clientY, r0 = { ...rectRef.current };
    const move = (ev) => {
      const dx = ev.clientX - sx, dy = ev.clientY - sy;
      let { x: nx, y: ny, w: nw, h: nh } = r0;
      if (dir.includes("e")) nw = Math.max(WIN_MIN_W, Math.min(box.width - r0.x, r0.w + dx));
      if (dir.includes("s")) nh = Math.max(WIN_MIN_H, Math.min(box.height - r0.y, r0.h + dy));
      if (dir.includes("w")) { nw = Math.max(WIN_MIN_W, r0.w - dx); nx = r0.x + (r0.w - nw); }
      if (dir.includes("n")) { nh = Math.max(WIN_MIN_H, r0.h - dy); ny = Math.max(0, r0.y + (r0.h - nh)); nh = r0.y + r0.h - ny; }
      onGeom({ rect: { x: nx, y: ny, w: nw, h: nh } });
    };
    const up = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); setLive(false); };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", up);
  };
  const wctx = useMemo(() => ({ startDrag, toggleMax: onToggleMax }), [win.max, win.snap, rect.x, rect.y, rect.w, rect.h]);
  const pick = (id) => { setSnapOpen(false); if (id === "max") onToggleMax(); else onGeom({ snapTo: id }); };
  const enter = () => { clearTimeout(hoverT.current); hoverT.current = setTimeout(() => setSnapOpen(true), 420); };
  const leave = () => { clearTimeout(hoverT.current); hoverT.current = setTimeout(() => setSnapOpen(false), 160); };
  const lights = (
    <span className={`tl-group flex gap-2 ${bare ? "absolute z-[30]" : ""}`} style={bare ? { left: 15, top: 15 } : undefined} onPointerDown={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onMouseLeave={leave}>
      <TL kind="close" label={`Cerrar ${app.name}`} onClick={close} />
      <TL kind="min" label={`Minimizar ${app.name}`} onClick={minimize} />
      <span onMouseEnter={enter}><TL kind="max" label={win.max ? `Restaurar ${app.name}` : `Maximizar ${app.name}`} onClick={() => { setSnapOpen(false); onToggleMax(); }} /></span>
    </span>
  );
  const H = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];
  const hs = { n: { top: 0, left: 12, right: 12, height: 5, cursor: "ns-resize" }, s: { bottom: 0, left: 12, right: 12, height: 5, cursor: "ns-resize" }, e: { right: 0, top: 12, bottom: 12, width: 5, cursor: "ew-resize" }, w: { left: 0, top: 12, bottom: 12, width: 5, cursor: "ew-resize" },
    ne: { top: 0, right: 0, width: 12, height: 12, cursor: "nesw-resize" }, nw: { top: 0, left: 0, width: 12, height: 12, cursor: "nwse-resize" }, se: { bottom: 0, right: 0, width: 12, height: 12, cursor: "nwse-resize" }, sw: { bottom: 0, left: 0, width: 12, height: 12, cursor: "nesw-resize" } };
  return (
    <motion.section role="dialog" aria-label={app.name} data-active={active} className="glass window absolute flex flex-col overflow-hidden pointer-events-auto"
      style={{ zIndex: 10 + win.z, x, y, scale, opacity, borderRadius: win.max ? 12 : undefined }}
      initial={false} animate={{ left: rect.x, top: rect.y, width: rect.w, height: rect.h }} transition={live ? { duration: 0 } : { type: "spring", stiffness: 380, damping: 38 }}
      onPointerDownCapture={onFocus}>
      {bare ? lights : (
        <header onPointerDown={startDrag} onDoubleClick={onToggleMax} className="flex items-center h-11 px-3.5 gap-3 border-b hairline flex-none select-none" style={{ cursor: "grab", touchAction: "none" }}>
          {lights}
          <span className="flex-1 text-center font-semibold text-[13px] truncate pr-12">{app.name}</span>
        </header>
      )}
      <WinCtx.Provider value={wctx}>
        {bare ? <div className="flex-1 min-h-0">{children}</div> : <div className="scroll-y p-5 flex-1 min-h-0">{children}</div>}
      </WinCtx.Provider>
      {snapOpen && <div onMouseEnter={() => clearTimeout(hoverT.current)} onMouseLeave={leave}><SnapMenu win={win} onPick={pick} /></div>}
      {free && H.map((d) => <i key={d} aria-hidden="true" className="absolute z-[40]" style={hs[d]} onPointerDown={startResize(d)} />)}
    </motion.section>
  );
}

function CalendarPop({ p, className = "", flat, noCard, value, onChange }) {
  const now = useNow(30000);
  const [view, setView] = useState(() => ({ y: (value ?? now).getFullYear(), m: (value ?? now).getMonth() }));
  const [pk, setPk] = useState(() => new Date(now.getFullYear(), now.getMonth(), now.getDate()));
  const pick = value ?? pk;
  const setPick = (d) => { setPk(d); onChange?.(d); };
  const loc = localeOf(p);
  const sundayFirst = p.region === "US";
  const first = new Date(view.y, view.m, 1);
  const lead = (first.getDay() + (sundayFirst ? 0 : 6)) % 7;
  const cells = Array.from({ length: 42 }, (_, i) => new Date(view.y, view.m, 1 - lead + i));
  const wd = Array.from({ length: 7 }, (_, i) => { try { return new Intl.DateTimeFormat(loc, { weekday: "narrow" }).format(new Date(2024, 0, (sundayFirst ? 7 : 1) + i)); } catch { return "·"; } });
  const same = (a, b) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  const fmt = (d, o) => { try { return new Intl.DateTimeFormat(loc, o).format(d); } catch { return ""; } };
  const shift = (d) => setView((v) => { const n = new Date(v.y, v.m + d, 1); return { y: n.getFullYear(), m: n.getMonth() }; });
  const today = () => { const t = new Date(); setView({ y: t.getFullYear(), m: t.getMonth() }); setPick(new Date(t.getFullYear(), t.getMonth(), t.getDate())); };
  return (
    <div role="dialog" aria-label="Calendario" className={`${flat ? "" : "pop p-3.5"} flex flex-col gap-3 ${className}`}>
      <div className="flex items-center gap-1">
        <h3 className="font-display font-bold text-[16px] flex-1 first-letter:uppercase px-1">{fmt(first, { month: "long", year: "numeric" })}</h3>
        <button type="button" className="icon-btn !w-8 !h-8" aria-label="Mes anterior" onClick={() => shift(-1)}><ChevronLeft size={17} /></button>
        <button id="btn-cal-hoy" type="button" className="btn btn-soft !h-8 !px-3 !text-[12.5px]" onClick={today}>Hoy</button>
        <button type="button" className="icon-btn !w-8 !h-8" aria-label="Mes siguiente" onClick={() => shift(1)}><ChevronRight size={17} /></button>
      </div>
      <div className="grid grid-cols-7 gap-y-0.5 text-center" role="grid" aria-label="Días del mes">
        {wd.map((d, i) => <span key={i} className="muted text-[11px] font-semibold uppercase h-6 grid place-items-center">{d}</span>)}
        {cells.map((d) => {
          const out = d.getMonth() !== view.m, isToday = same(d, now), on = same(d, pick);
          return (
            <button key={d.toISOString()} type="button" role="gridcell" aria-selected={on} aria-label={fmt(d, { dateStyle: "full" })} onClick={() => { setPick(d); if (out) setView({ y: d.getFullYear(), m: d.getMonth() }); }}
              className="h-9 mx-auto w-9 rounded-full grid place-items-center text-[13px] num font-medium transition-colors hover:bg-[color:var(--card-hover)]"
              style={isToday ? { background: "var(--accent)", color: "#fff", fontWeight: 700 } : on ? { boxShadow: "inset 0 0 0 1.5px var(--accent)" } : { opacity: out ? 0.38 : 1 }}>{d.getDate()}</button>
          );
        })}
      </div>
      {!noCard && <div className="card p-3">
        <p className="text-[13px] font-semibold first-letter:uppercase">{fmt(pick, { weekday: "long", day: "numeric", month: "long" })}</p>
        <p className="muted text-[12px] mt-0.5">{same(pick, now) ? "Hoy no tienes eventos." : "Sin eventos."}</p>
      </div>}
    </div>
  );
}

/* ── Panel «Hoy» y centro de control (solo escritorio) ── */
const dayKey = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const addDays = (d, n) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
const startOfDay = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());

function seedEvents() {
  const t = new Date(), a = dayKey(t), b = dayKey(addDays(t, 1));
  return [
    { id: "s1", day: a, start: 18 * 60, end: 18 * 60 + 30, title: "Revisar el escritorio de Cairn" },
    { id: "s2", day: a, start: 19 * 60, end: 20 * 60, title: "Presentación al equipo" },
    { id: "s3", day: a, start: 21 * 60, end: 23 * 60, title: "Probar el gestor de archivos" },
    { id: "s4", day: b, start: 10 * 60, end: 11 * 60, title: "Decidir el color de acento" },
  ];
}
function useEvents() {
  const [events, setEvents] = useState(() => {
    try { const v = JSON.parse(localStorage.getItem("cairn.events") ?? "null"); if (Array.isArray(v)) return v; } catch { /* sin almacenamiento */ }
    return seedEvents();
  });
  useEffect(() => { try { localStorage.setItem("cairn.events", JSON.stringify(events)); } catch { /* sin almacenamiento */ } }, [events]);
  return [events, setEvents];
}
function parseEvent(text, base) {
  let t = text.trim(), day = startOfDay(base);
  if (/\bmañana\b/i.test(t)) { day = addDays(startOfDay(new Date()), 1); t = t.replace(/\bmañana\b/i, " "); }
  let start = null;
  const m = t.match(/(?:\ba las\s+)?\b(\d{1,2})(?::(\d{2}))?\s*(am|pm|h)\b|(?:\ba las\s+)?\b(\d{1,2}):(\d{2})\b/i);
  if (m) {
    let h = Number(m[1] ?? m[4]); const mi = Number(m[2] ?? m[5] ?? 0), ap = (m[3] ?? "").toLowerCase();
    if (ap === "pm" && h < 12) h += 12; if (ap === "am" && h === 12) h = 0;
    if (h < 24 && mi < 60) { start = h * 60 + mi; t = t.replace(m[0], " "); }
  }
  t = t.replace(/\s+/g, " ").trim();
  if (!t) return null;
  return { id: `e${Date.now()}${Math.floor(Math.random() * 99)}`, day: dayKey(day), start, end: start == null ? null : start + 60, title: t.charAt(0).toUpperCase() + t.slice(1) };
}
const minLabel = (m, p) => fmtTime(new Date(2000, 0, 1, Math.floor(m / 60), m % 60), p);

function TodayPanel({ p, events, setEvents }) {
  const now = useNow(1000);
  const [sel, setSel] = useState(() => startOfDay(new Date()));
  const [expanded, setExpanded] = useState(false);
  const [draft, setDraft] = useState("");
  const loc = localeOf(p);
  const tp = timeParts(now, p);
  const fmt = (d, o) => { try { return new Intl.DateTimeFormat(loc, o).format(d); } catch { return ""; } };
  const sundayFirst = p.region === "US";
  const wk0 = addDays(sel, -((sel.getDay() + (sundayFirst ? 0 : 6)) % 7));
  const week = Array.from({ length: 7 }, (_, i) => addDays(wk0, i));
  const same = (a, b) => dayKey(a) === dayKey(b);
  const nowMin = now.getHours() * 60 + now.getMinutes();
  const dayLabel = (d) => (same(d, now) ? "Hoy" : same(d, addDays(startOfDay(now), 1)) ? "Mañana" : fmt(d, { weekday: "long", day: "numeric", month: "long" }));
  const days = [sel, addDays(sel, 1)];
  const add = () => { const ev = parseEvent(draft, sel); if (!ev) return; setEvents((es) => [...es, ev]); setDraft(""); const d = new Date(`${ev.day}T00:00:00`); setSel(d); };
  return (
    <div role="dialog" aria-label="Hoy y agenda" className="pop overflow-hidden flex flex-col" style={{ width: 372, maxHeight: "calc(100vh - 80px)" }}>
      <div className="relative flex-none px-5 pt-5 pb-4 text-white overflow-hidden" style={{ minHeight: 112 }}>
        <Wallpaper id={p.wallpaper} className="absolute inset-0 w-full h-full" />
        <div className="absolute inset-0" style={{ background: "linear-gradient(100deg, rgba(10,12,40,.72), rgba(10,12,40,.12))", backdropFilter: "blur(3px)" }} />
        <div className="relative">
          <p className="font-display font-bold num leading-none" style={{ fontSize: 42, textShadow: "0 2px 10px rgba(0,0,0,.35)" }}>
            {tp.main}<span style={{ color: "#ffb877", fontSize: 24 }}>:{String(now.getSeconds()).padStart(2, "0")}</span>{tp.period && <span className="text-[15px] ml-1.5 font-semibold">{tp.period}</span>}
          </p>
          <p className="mt-1.5 text-[14px] font-medium first-letter:uppercase" style={{ textShadow: "0 1px 6px rgba(0,0,0,.4)" }}>{fmt(now, { weekday: "long", day: "numeric", month: "long" })}</p>
        </div>
      </div>
      <div className="flex items-center px-2 pt-2 flex-none">
        <div className="flex-1 grid grid-cols-7">
          {week.map((d) => {
            const isT = same(d, now), on = same(d, sel), has = events.some((e) => e.day === dayKey(d));
            return (
              <button key={d.toISOString()} type="button" aria-label={fmt(d, { dateStyle: "full" })} aria-pressed={on} onClick={() => setSel(d)} className="flex flex-col items-center gap-0.5 py-1.5 rounded-xl hover:bg-[color:var(--card-hover)]">
                <span className="muted text-[11px] font-semibold uppercase">{fmt(d, { weekday: "narrow" })}</span>
                <span className="w-9 h-9 rounded-full grid place-items-center text-[14px] num font-semibold" style={isT ? { background: "var(--accent)", color: "#fff" } : on ? { boxShadow: "inset 0 0 0 1.5px var(--accent)" } : undefined}>{d.getDate()}</span>
                <i className="block w-1 h-1 rounded-full" style={{ background: has ? "var(--accent-text)" : "transparent" }} />
              </button>
            );
          })}
        </div>
      </div>
      <div className="flex items-center justify-between px-5 pt-1 pb-1 flex-none">
        <h3 className="font-display font-bold text-[15px] first-letter:uppercase">{expanded ? fmt(sel, { month: "long", year: "numeric" }) : "Próximamente"}</h3>
        <button id="btn-expandir-agenda" type="button" className="btn btn-soft !h-8 !px-3 !text-[12.5px]" aria-expanded={expanded} onClick={() => setExpanded((v) => !v)}>
          <ChevronDown size={15} style={{ transform: expanded ? "rotate(180deg)" : "none", transition: "transform .2s" }} />{expanded ? "Contraer" : "Expandir"}
        </button>
      </div>
      <div className="scroll-y flex-1 min-h-0 px-3 pb-2">
        {expanded && <div className="px-1 pb-2"><CalendarPop p={p} flat noCard value={sel} onChange={setSel} /></div>}
        {days.map((d) => {
          const list = events.filter((e) => e.day === dayKey(d)).sort((a, b) => (a.start ?? -1) - (b.start ?? -1));
          return (
            <section key={dayKey(d)} aria-label={dayLabel(d)} className="mb-2">
              <h4 className="text-[12px] font-semibold muted px-2 py-1.5 first-letter:uppercase">{dayLabel(d)}</h4>
              {!list.length && <p className="muted text-[12.5px] px-2 pb-1">Sin eventos.</p>}
              <ul className="flex flex-col gap-1.5">
                {list.map((e) => {
                  const live = same(d, now) && e.start != null && nowMin >= e.start && nowMin < (e.end ?? e.start + 60);
                  return (
                    <li key={e.id} className="group flex items-stretch rounded-xl overflow-hidden min-h-[48px]" style={{ background: live ? "var(--accent-soft)" : "var(--card)", boxShadow: live ? "inset 0 0 0 1.5px color-mix(in srgb, var(--accent) 55%, transparent)" : undefined }}>
                      <div className="w-[70px] flex-none flex flex-col justify-center items-start pl-3 text-[11.5px] num leading-tight" style={live ? { background: "var(--accent)", color: "#fff" } : { color: "var(--muted)" }}>
                        {e.start == null ? <span>Todo el día</span> : <><span className="font-semibold">{minLabel(e.start, p)}</span><span className="opacity-80">{minLabel(e.end, p)}</span></>}
                      </div>
                      <span className="flex-1 min-w-0 self-center px-3 text-[13.5px] font-medium break-words py-2">{e.title}</span>
                      <button type="button" aria-label={`Eliminar ${e.title}`} className="px-2.5 muted opacity-0 group-hover:opacity-100 focus-visible:opacity-100 transition-opacity" onClick={() => setEvents((es) => es.filter((x) => x.id !== e.id))}><X size={15} /></button>
                    </li>
                  );
                })}
              </ul>
            </section>
          );
        })}
      </div>
      <form className="p-3 flex-none border-t hairline" onSubmit={(e) => { e.preventDefault(); add(); }}>
        <input id="inp-evento" value={draft} onChange={(e) => setDraft(e.target.value)} placeholder="Añade un evento… ej. «Café 17:30»" aria-label="Añadir evento o recordatorio" className="field !h-10 w-full !text-[13.5px]" />
      </form>
    </div>
  );
}

function Slider({ id, icon: Icon, label, value, onChange, onIcon }) {
  return (
    <div className="flex items-center gap-3">
      <button type="button" className="icon-btn !w-8 !h-8 flex-none" aria-label={onIcon ? `${label}: silenciar` : label} onClick={onIcon}><Icon size={18} /></button>
      <input id={id} type="range" min="0" max="100" step="1" value={value} aria-label={label} className="slider flex-1" style={{ "--fill": `${value}%` }} onChange={(e) => onChange(Number(e.target.value))} />
      <span className="muted text-[12px] num w-8 text-right">{value}</span>
    </div>
  );
}

function QuickPanel({ p, set, reset, qs, setQs, bright, setBright, vol, setVol }) {
  const [more, setMore] = useState(false);
  const wifi = p.wifiOn;
  const tg = (k) => setQs((q) => ({ ...q, [k]: !q[k] }));
  const plane = () => {
    if (!qs.plane) { setQs((q) => ({ ...q, plane: true, bt: false })); if (p.wifiOn) set("wifiOn", false); set("network", null); }
    else setQs((q) => ({ ...q, plane: false }));
  };
  const wifiTap = () => { if (qs.plane) setQs((q) => ({ ...q, plane: false })); set("wifiOn", !p.wifiOn); if (p.wifiOn) set("network", null); };
  const tiles = [
    { id: "cc-wifi", icon: wifi ? Wifi : WifiOff, title: "Wi‑Fi", sub: wifi ? p.network ?? "Sin red" : "Desactivado", on: wifi, run: wifiTap },
    { id: "cc-bt", icon: Bluetooth, title: "Bluetooth", sub: qs.bt ? "Activado" : "Desactivado", on: qs.bt, run: () => !qs.plane && tg("bt") },
    { id: "cc-avion", icon: Plane, title: "Modo avión", sub: qs.plane ? "Activado" : "Desactivado", on: qs.plane, run: plane },
    { id: "cc-contraste", icon: Contrast, title: "Contraste", sub: qs.contrast ? "Alto" : "Normal", on: qs.contrast, run: () => tg("contrast") },
    { id: "cc-ahorro", icon: Leaf, title: "Ahorro", sub: qs.saver ? "Brillo reducido" : "Desactivado", on: qs.saver, run: () => tg("saver") },
    { id: "cc-subtitulos", icon: Captions, title: "Subtítulos", sub: qs.caps ? "Activados" : "Desactivados", on: qs.caps, run: () => tg("caps") },
  ];
  return (
    <div role="dialog" aria-label="Centro de control" className="pop p-3.5 flex flex-col gap-3.5" style={{ width: 372, maxHeight: "calc(100vh - 80px)", overflowY: "auto" }}>
      <div className="grid grid-cols-3 gap-2">
        {tiles.map((t) => (
          <button key={t.id} id={t.id} type="button" role="switch" aria-checked={t.on} onClick={t.run} className="flex flex-col items-start gap-5 rounded-2xl p-3 text-left transition-all active:scale-[0.97] min-w-0"
            style={t.on ? { background: "linear-gradient(150deg, color-mix(in srgb, var(--accent) 80%, white), var(--accent))", color: "#fff", boxShadow: "0 8px 18px -10px var(--accent)" } : { background: "var(--card)", boxShadow: "inset 0 0 0 1px var(--line)" }}>
            <t.icon size={19} />
            <span className="block min-w-0 w-full"><span className="block font-semibold text-[12.5px] leading-tight truncate">{t.title}</span><span className="block text-[11px] truncate" style={{ opacity: 0.75 }}>{t.sub}</span></span>
          </button>
        ))}
      </div>
      <div className="flex flex-col gap-2.5 px-1">
        <Slider id="cc-brillo" icon={Sun} label="Brillo" value={bright} onChange={setBright} />
        <Slider id="cc-volumen" icon={vol === 0 ? VolumeX : Volume2} label="Volumen" value={vol} onChange={setVol} onIcon={() => setVol(vol === 0 ? 40 : 0)} />
      </div>
      <button id="btn-cc-mas" type="button" className="btn btn-soft !h-9 !text-[13px]" aria-expanded={more} onClick={() => setMore((v) => !v)}>
        <ChevronDown size={15} style={{ transform: more ? "rotate(180deg)" : "none", transition: "transform .2s" }} />{more ? "Menos ajustes" : "Apariencia y más"}
      </button>
      {more && <ControlCenter lean p={p} set={set} reset={reset} quick={{}} setQuick={() => {}} />}
    </div>
  );
}

/* ══ WIDGETS ══ */
const W_DIM = { s: { w: 168, h: 168 }, m: { w: 352, h: 168 }, l: { w: 352, h: 352 } };
const W_SIZE_LABEL = { s: "Pequeño", m: "Mediano", l: "Grande" };

function useTrayStats() {
  const s = useSim(8);
  return { cpu: s.cpu[s.cpu.length - 1], mem: s.mem[s.mem.length - 1] };
}
function useSim(n = 40) {
  const [d, setD] = useState(() => ({ cpu: Array.from({ length: n }, (_, i) => 22 + 10 * Math.sin(i / 4)), mem: Array.from({ length: n }, () => 41) }));
  useEffect(() => {
    const t = setInterval(() => setD((o) => {
      const step = (a, lo, hi, k) => { const v = a[a.length - 1] + (Math.random() - 0.5) * k; return [...a.slice(1), Math.max(lo, Math.min(hi, v))]; };
      return { cpu: step(o.cpu, 4, 92, 18), mem: step(o.mem, 30, 70, 2.4) };
    }), 1000);
    return () => clearInterval(t);
  }, []);
  return d;
}

function Spark({ data, color = "var(--accent)", h = 44, fill = true }) {
  const w = 200, pts = data.map((v, i) => [(i / (data.length - 1)) * w, h - (v / 100) * (h - 4) - 2]);
  const line = pts.map((q, i) => `${i ? "L" : "M"}${q[0].toFixed(1)} ${q[1].toFixed(1)}`).join(" ");
  return (
    <svg viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" className="w-full" style={{ height: h }} aria-hidden="true">
      {fill && <path d={`${line} L${w} ${h} L0 ${h}Z`} fill={color} opacity=".16" />}
      <path d={line} fill="none" stroke={color} strokeWidth="2" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

function Ring({ value, size = 64, stroke = 7, children }) {
  const r = (size - stroke) / 2, c = 2 * Math.PI * r;
  return (
    <span className="relative inline-grid place-items-center flex-none" style={{ width: size, height: size }}>
      <svg width={size} height={size} className="absolute inset-0 -rotate-90" aria-hidden="true">
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--track)" strokeWidth={stroke} />
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--accent)" strokeWidth={stroke} strokeLinecap="round" strokeDasharray={c} strokeDashoffset={c * (1 - Math.min(100, value) / 100)} style={{ transition: "stroke-dashoffset .6s" }} />
      </svg>
      <span className="relative font-display font-bold text-[15px] num">{children}</span>
    </span>
  );
}

function WClock({ size, x }) {
  const now = useNow(1000), p = x.p;
  if (size === "s") {
    const s = now.getSeconds(), m = now.getMinutes() + s / 60, h = (now.getHours() % 12) + m / 60;
    const hand = (deg, len, wd, col) => <line x1="50" y1="50" x2="50" y2={50 - len} stroke={col} strokeWidth={wd} strokeLinecap="round" transform={`rotate(${deg} 50 50)`} />;
    return (
      <svg viewBox="0 0 100 100" className="w-full h-full" role="img" aria-label={`Reloj ${fmtTime(now, p)}`}>
        {Array.from({ length: 12 }, (_, i) => <line key={i} x1="50" y1="8" x2="50" y2={i % 3 ? 12 : 15} stroke="var(--muted)" strokeWidth={i % 3 ? 1.2 : 2} strokeLinecap="round" transform={`rotate(${i * 30} 50 50)`} />)}
        {hand(h * 30, 25, 3.6, "var(--text)")}{hand(m * 6, 36, 2.6, "var(--text)")}{hand(s * 6, 40, 1.4, "var(--accent)")}
        <circle cx="50" cy="50" r="3" fill="var(--accent)" />
      </svg>
    );
  }
  const t = timeParts(now, p);
  let wd = "", dm = "";
  try { wd = new Intl.DateTimeFormat(localeOf(p), { weekday: "long" }).format(now); dm = new Intl.DateTimeFormat(localeOf(p), { day: "numeric", month: "long" }).format(now); } catch { /* */ }
  return (
    <div className="h-full flex flex-col justify-between">
      <span className="muted text-[12.5px] font-semibold capitalize">{wd}</span>
      <span className="font-display font-bold leading-none num" style={{ fontSize: 52 }}>{t.main}<span className="text-[15px] font-semibold ml-2 muted">{t.period}</span></span>
      <span className="muted text-[13px]">{dm}</span>
    </div>
  );
}

function WAgenda({ size, x }) {
  const now = useNow(30000), p = x.p, today = dayKey(now), nowMin = now.getHours() * 60 + now.getMinutes();
  const up = x.events.filter((e) => e.day > today || (e.day === today && (e.end ?? e.start ?? 1440) > nowMin)).sort((a, b) => (a.day + String(a.start ?? 0).padStart(5, "0")).localeCompare(b.day + String(b.start ?? 0).padStart(5, "0"))).slice(0, size === "l" ? 6 : 2);
  return (
    <div className="h-full flex flex-col gap-2 min-h-0">
      <div className="flex items-center gap-2 text-[12.5px] font-semibold"><CalendarDays size={15} className="accent-text" />Agenda</div>
      {!up.length && <p className="muted text-[13px]">No tienes eventos próximos.</p>}
      <ul className="flex flex-col gap-1.5 min-h-0 overflow-hidden">
        {up.map((e) => (
          <li key={e.id} className="flex items-center gap-2.5 rounded-xl px-2.5 py-1.5" style={{ background: "var(--card)" }}>
            <i className="block w-1 self-stretch rounded-full" style={{ background: "var(--accent)" }} />
            <span className="num text-[12px] muted w-[44px] flex-none">{e.start == null ? "Todo el día" : minLabel(e.start, p)}</span>
            <span className="text-[13px] font-medium truncate">{e.title}</span>
            {e.day !== today && <span className="ml-auto muted text-[11px] flex-none">Mañana</span>}
          </li>
        ))}
      </ul>
    </div>
  );
}

function WNotes({ size, x, id }) {
  const key = `cairn.wnote.${id}`;
  const [v, setV] = useState(() => { try { return localStorage.getItem(key) ?? "Nota rápida: escribe aquí lo que no quieras olvidar."; } catch { return ""; } });
  useEffect(() => { try { localStorage.setItem(key, v); } catch { /* */ } }, [v]);
  return (
    <div className="h-full flex flex-col gap-1.5">
      <div className="flex items-center gap-2 text-[12.5px] font-semibold" style={{ color: "#7a5a12" }}><StickyNote size={15} />Notas</div>
      <textarea value={v} onChange={(e) => setV(e.target.value)} aria-label="Nota rápida" spellcheck="false" className="flex-1 min-h-0 w-full resize-none bg-transparent outline-none text-[13.5px] leading-snug" style={{ color: "#4a3a0a" }} />
    </div>
  );
}

function WPerf({ size }) {
  const sim = useSim(), cpu = Math.round(sim.cpu[sim.cpu.length - 1]), mem = Math.round(sim.mem[sim.mem.length - 1]);
  if (size === "s") return (
    <div className="h-full flex flex-col justify-between">
      <span className="flex items-center gap-2 text-[12.5px] font-semibold"><Cpu size={15} className="accent-text" />Sistema</span>
      <div className="flex items-center gap-3 self-center"><Ring value={cpu} size={62}>{cpu}</Ring><Ring value={mem} size={62}>{mem}</Ring></div>
      <span className="muted text-[11px] flex justify-around"><span>CPU %</span><span>RAM %</span></span>
    </div>
  );
  return (
    <div className="h-full flex flex-col gap-2">
      <span className="flex items-center gap-2 text-[12.5px] font-semibold"><Cpu size={15} className="accent-text" />Rendimiento <span className="muted font-medium text-[11px] ml-auto">simulado</span></span>
      <div className="flex-1 min-h-0 grid grid-cols-2 gap-3">
        {[["CPU", cpu, sim.cpu], ["Memoria", mem, sim.mem]].map(([l, v, d]) => (
          <div key={l} className="rounded-xl p-2.5 flex flex-col justify-between" style={{ background: "var(--card)" }}>
            <span className="flex justify-between text-[12px]"><span className="muted font-semibold">{l}</span><span className="num font-bold">{v}%</span></span><Spark data={d} />
          </div>
        ))}
      </div>
    </div>
  );
}

function WStorage({ size, x }) {
  const used = totalGb(x.p) + x.files, pct = (used / DISK_GB) * 100;
  if (size === "s") return (
    <div className="h-full flex flex-col justify-between">
      <span className="flex items-center gap-2 text-[12.5px] font-semibold"><HardDrive size={15} className="accent-text" />Disco</span>
      <Ring value={pct} size={72} stroke={8}>{Math.round(pct)}%</Ring>
      <span className="muted text-[11.5px] num self-center">{used.toFixed(1)} de {DISK_GB} GB</span>
    </div>
  );
  return (
    <div className="h-full flex flex-col justify-between">
      <span className="flex items-center gap-2 text-[12.5px] font-semibold"><HardDrive size={15} className="accent-text" />Almacenamiento</span>
      <div className="flex items-end justify-between"><span className="font-display font-bold text-[34px] leading-none num">{used.toFixed(1)}<span className="text-[14px] muted font-semibold ml-1">GB</span></span><span className="muted text-[12px] num">{(DISK_GB - used).toFixed(0)} GB libres</span></div>
      <div className="h-2 rounded-full overflow-hidden" style={{ background: "var(--track)" }}><i className="block h-full rounded-full" style={{ width: `${Math.max(2, pct)}%`, background: "var(--accent)" }} /></div>
    </div>
  );
}

function WPhotos({ size, x }) {
  const imgs = x.images, [i, setI] = useState(0);
  useEffect(() => { if (imgs.length < 2) return undefined; const t = setInterval(() => setI((v) => v + 1), 5000); return () => clearInterval(t); }, [imgs.length]);
  const cur = imgs[i % Math.max(1, imgs.length)];
  return (
    <button type="button" aria-label="Abrir Fotos" onClick={() => x.open("fotos", cur?.id)} className="absolute inset-0 overflow-hidden block text-left" style={{ borderRadius: "inherit" }}>
      <AnimatePresence initial={false}>
        {cur && <motion.div key={cur.id} className="absolute inset-0" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 1 }}><Wallpaper id={cur.wp ?? "lago"} portrait={size === "s" || cur.crop} className="absolute inset-0 w-full h-full" /></motion.div>}
      </AnimatePresence>
      <span className="absolute left-3 bottom-2.5 text-white text-[12px] font-semibold" style={{ textShadow: "0 1px 6px rgba(0,0,0,.55)" }}>{cur?.name ?? "Sin fotos"}</span>
    </button>
  );
}

function WWeather({ size }) {
  const days = [["Vie", CloudRain, 15], ["Sáb", Cloud, 16], ["Dom", Sun, 19], ["Lun", CloudSun, 18], ["Mar", CloudRain, 14]];
  return (
    <div className="h-full flex flex-col justify-between">
      <div className="flex items-start justify-between">
        <div><p className="text-[12.5px] font-semibold flex items-center gap-1.5"><MapPin size={13} className="accent-text" />Bogotá</p><p className="font-display font-bold leading-none num mt-1.5" style={{ fontSize: size === "s" ? 38 : 46 }}>17°</p></div>
        <CloudSun size={size === "s" ? 30 : 38} className="accent-text" />
      </div>
      {size === "s" ? <p className="muted text-[12px]">Parcialmente nublado</p> : (
        <div className="flex justify-between">{days.map(([d, I, t]) => <span key={d} className="flex flex-col items-center gap-1 text-[11.5px]"><span className="muted font-semibold">{d}</span><I size={18} /><span className="num font-semibold">{t}°</span></span>)}</div>
      )}
      <p className="muted text-[10.5px]">Datos de ejemplo</p>
    </div>
  );
}

function WShortcuts({ x }) {
  return (
    <div className="h-full flex flex-col gap-2.5">
      <span className="text-[12.5px] font-semibold flex items-center gap-2"><LayoutGrid size={15} className="accent-text" />Atajos</span>
      <div className="flex-1 flex items-center justify-between">
        {["archivos", "navegador", "fotos", "codigo", "terminal"].map((id) => { const a = SYSTEM_APPS.find((q) => q.id === id); return (
          <button key={id} type="button" aria-label={`Abrir ${a.name}`} onClick={() => x.open(id)} className="flex flex-col items-center gap-1.5 active:scale-95 transition-transform"><AppIcon app={a} className="w-[46px] h-[46px]" /><span className="text-[10.5px] font-medium">{a.name}</span></button>
        ); })}
      </div>
    </div>
  );
}

const WIDGET_TYPES = [
  { type: "reloj", name: "Reloj", desc: "Analógico o digital", icon: Clock, sizes: ["s", "m"], C: WClock },
  { type: "agenda", name: "Agenda", desc: "Tus próximos eventos", icon: CalendarDays, sizes: ["m", "l"], C: WAgenda },
  { type: "notas", name: "Notas", desc: "Nota rápida editable", icon: StickyNote, sizes: ["s", "m", "l"], C: WNotes, tint: "#ffe9a6" },
  { type: "rendimiento", name: "Rendimiento", desc: "CPU y memoria", icon: Cpu, sizes: ["s", "m"], C: WPerf },
  { type: "almacenamiento", name: "Almacenamiento", desc: "Uso del disco", icon: HardDrive, sizes: ["s", "m"], C: WStorage },
  { type: "fotos", name: "Fotos", desc: "Presentación de tus imágenes", icon: ImageIcon, sizes: ["s", "m", "l"], C: WPhotos, bleed: true },
  { type: "clima", name: "Clima", desc: "Tiempo (datos de ejemplo)", icon: CloudSun, sizes: ["s", "m"], C: WWeather },
  { type: "atajos", name: "Atajos", desc: "Abre tus apps de un toque", icon: LayoutGrid, sizes: ["m"], C: WShortcuts },
];
const wType = (t) => WIDGET_TYPES.find((q) => q.type === t);

function defaultWidgets(w) {
  const x = Math.max(8, w - 352 - 16);
  return [
    { id: "w1", type: "reloj", size: "m", x, y: 64 },
    { id: "w2", type: "almacenamiento", size: "s", x, y: 64 + 184 },
    { id: "w3", type: "rendimiento", size: "s", x: x + 184, y: 64 + 184 },
  ];
}
function useWidgets(w) {
  const [widgets, setWidgets] = useState(() => {
    try { const v = JSON.parse(localStorage.getItem("cairn.widgets") ?? "null"); if (Array.isArray(v)) return v; } catch { /* sin almacenamiento */ }
    return defaultWidgets(w);
  });
  useEffect(() => { try { localStorage.setItem("cairn.widgets", JSON.stringify(widgets)); } catch { /* sin almacenamiento */ } }, [widgets]);
  return [widgets, setWidgets];
}
const snap8 = (v) => Math.round(v / 8) * 8;
function freeSpot(widgets, d, w, h, topH) {
  const hit = (x, y) => widgets.some((q) => { const o = W_DIM[q.size]; return x < q.x + o.w + 8 && x + d.w + 8 > q.x && y < q.y + o.h + 8 && y + d.h + 8 > q.y; });
  for (let y = topH + 16; y + d.h <= h - 90; y += 92) for (let x = w - 16 - d.w; x >= 8; x -= 92) if (!hit(x, y)) return { x: snap8(x), y: snap8(y) };
  return { x: snap8((w - d.w) / 2), y: topH + 80 };
}

function WidgetLayer({ widgets, setWidgets, editing, ctx, w, h, topH, onMenu }) {
  const [live, setLive] = useState(null);
  const clampPos = (x, y, d) => ({ x: Math.max(8, Math.min(w - d.w - 8, x)), y: Math.max(topH + 8, Math.min(h - d.h - 8, y)) });
  const startDrag = (e, wd) => {
    if (!editing || e.button !== 0 || e.target.closest("[data-wctl]")) return;
    e.preventDefault();
    const d = W_DIM[wd.size], sx = e.clientX, sy = e.clientY, o = clampPos(wd.x, wd.y, d);
    setLive(wd.id);
    setWidgets((ws) => [...ws.filter((q) => q.id !== wd.id), ws.find((q) => q.id === wd.id)]);
    const move = (ev) => { const c = clampPos(snap8(o.x + ev.clientX - sx), snap8(o.y + ev.clientY - sy), d); setWidgets((ws) => ws.map((q) => (q.id === wd.id ? { ...q, ...c } : q))); };
    const up = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); setLive(null); };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", up);
  };
  const cycle = (wd) => { const T = wType(wd.type); const i = T.sizes.indexOf(wd.size); setWidgets((ws) => ws.map((q) => (q.id === wd.id ? { ...q, size: T.sizes[(i + 1) % T.sizes.length] } : q))); };
  return (
    <div className="absolute inset-0" style={{ zIndex: editing ? 91 : 5, pointerEvents: "none" }}>
      {widgets.map((wd) => {
        const T = wType(wd.type); if (!T) return null;
        const d = W_DIM[wd.size], r = { ...clampPos(wd.x, wd.y, d), ...d };
        return (
          <motion.div key={wd.id} role="group" aria-label={T.name} className="glass widget absolute overflow-hidden pointer-events-auto"
            style={{ padding: T.bleed ? 0 : 16, background: T.tint ? "linear-gradient(160deg,#fff3c4,#ffe08a)" : undefined, cursor: editing ? "grab" : undefined, touchAction: editing ? "none" : undefined }}
            initial={false} animate={{ left: r.x, top: r.y, width: r.w, height: r.h, scale: live === wd.id ? 1.03 : 1 }} transition={live === wd.id ? { duration: 0 } : { type: "spring", stiffness: 380, damping: 36 }}
            onPointerDown={(e) => startDrag(e, wd)} onContextMenu={(e) => { e.preventDefault(); onMenu({ x: e.clientX, y: e.clientY, widget: wd.id }); }}>
            <div className="w-full h-full" style={{ pointerEvents: editing ? "none" : undefined }}><T.C size={wd.size} x={ctx} id={wd.id} /></div>
            {editing && (
              <>
                <i aria-hidden="true" className="absolute inset-0 pointer-events-none" style={{ borderRadius: "inherit", boxShadow: "inset 0 0 0 2px var(--accent)" }} />
                <button data-wctl type="button" aria-label={`Quitar ${T.name}`} className="absolute top-2 left-2 w-7 h-7 rounded-full grid place-items-center text-white" style={{ background: "#e5565f", boxShadow: "0 2px 8px rgba(0,0,0,.35)" }} onClick={() => setWidgets((ws) => ws.filter((q) => q.id !== wd.id))}><Minus size={15} strokeWidth={3} /></button>
                {T.sizes.length > 1 && <button data-wctl type="button" aria-label={`Cambiar tamaño de ${T.name} (${W_SIZE_LABEL[wd.size]})`} title={`Tamaño: ${W_SIZE_LABEL[wd.size]}`} className="absolute bottom-2 right-2 h-7 px-2 rounded-full flex items-center gap-1 text-[11px] font-semibold text-white" style={{ background: "var(--accent)", boxShadow: "0 2px 8px rgba(0,0,0,.35)" }} onClick={() => cycle(wd)}><Maximize2 size={12} />{W_SIZE_LABEL[wd.size]}</button>}
              </>
            )}
          </motion.div>
        );
      })}
    </div>
  );
}

function WidgetGallery({ onAdd, onDone, onReset, ctx }) {
  return (
    <motion.div role="dialog" aria-label="Galería de widgets" className="glass absolute z-[96] left-1/2 bottom-4 rounded-[28px] p-4 flex flex-col gap-3" style={{ x: "-50%", width: "min(920px, calc(100% - 32px))" }}
      initial={{ opacity: 0, y: 40 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 40 }} transition={{ type: "spring", stiffness: 340, damping: 32 }}>
      <div className="flex items-center gap-3">
        <div className="flex-1"><h2 className="font-display font-bold text-[17px]">Widgets</h2><p className="muted text-[12.5px]">Arrastra los del escritorio para moverlos; usa los botones de cada uno para cambiar su tamaño o quitarlo.</p></div>
        <button id="btn-widgets-reset" type="button" className="btn btn-soft !h-9" onClick={onReset}><RotateCcw size={15} />Restablecer</button>
        <button id="btn-widgets-hecho" type="button" className="btn btn-primary !h-9" onClick={onDone}><Check size={16} />Hecho</button>
      </div>
      <div className="flex gap-3 overflow-x-auto pb-1" style={{ scrollbarWidth: "thin" }}>
        {WIDGET_TYPES.map((T) => {
          const sz = T.sizes[0], d = W_DIM[sz], k = 0.46;
          return (
            <div key={T.type} className="flex-none flex flex-col gap-2 items-start">
              <div className="relative overflow-hidden rounded-[16px] glass" style={{ width: d.w * k, height: d.h * k }} aria-hidden="true">
                <div className="absolute left-0 top-0 pointer-events-none" style={{ width: d.w, height: d.h, transform: `scale(${k})`, transformOrigin: "0 0", padding: T.bleed ? 0 : 16, background: T.tint ? "linear-gradient(160deg,#fff3c4,#ffe08a)" : undefined }}><T.C size={sz} x={ctx} id={`prev-${T.type}`} /></div>
              </div>
              <div className="flex items-center gap-2 w-full">
                <span className="min-w-0 flex-1"><span className="block text-[13px] font-semibold leading-tight">{T.name}</span><span className="block muted text-[11.5px] truncate">{T.desc}</span></span>
                <button type="button" className="icon-btn !w-8 !h-8" aria-label={`Añadir ${T.name}`} style={{ background: "var(--accent)", color: "#fff" }} onClick={() => onAdd(T)}><Plus size={16} /></button>
              </div>
            </div>
          );
        })}
      </div>
    </motion.div>
  );
}

function DockItem({ app, base, mouse, magnify, vertical, running, minimized, bounce, onOpen, onContext }) {
  const ref = useRef(null);
  const [scope, hop] = useAnimate();
  useEffect(() => { if (bounce && scope.current) hop(scope.current, vertical ? { x: [0, 12, 0, 6, 0] } : { y: [0, -18, 0, -9, 0] }, { duration: 0.75, ease: "easeOut" }); }, [bounce]);
  const dist = useTransform(mouse, (v) => { const r = ref.current?.getBoundingClientRect(); return r ? v - (r.left + r.width / 2) : 9999; });
  const target = useTransform(dist, [-120, 0, 120], [base, base * 1.65, base]);
  const spring = useSpring(target, { mass: 0.1, stiffness: 170, damping: 14 });
  const [hot, setHot] = useState(false);
  const size = magnify ? spring : base;
  return (
    <motion.button ref={ref} type="button" aria-label={`Abrir ${app.name}`} data-dock-id={app.id} onClick={onOpen} onContextMenu={onContext} whileTap={{ scale: 0.92 }}
      whileHover={magnify ? undefined : { y: vertical ? 0 : -4, x: vertical ? 4 : 0 }}
      onPointerEnter={() => setHot(true)} onPointerLeave={() => setHot(false)} onFocus={() => setHot(true)} onBlur={() => setHot(false)}
      className="relative block flex-none" style={{ width: size, height: size }}>
      <span ref={scope} className="block w-full h-full"><AppIcon app={app} className="w-full h-full" /></span>
      {running && <i className="absolute block rounded-full" style={{ ...(vertical ? { left: -7, top: "50%", width: 3, height: 10, marginTop: -5 } : { bottom: -7, left: "50%", width: 4, height: 4, marginLeft: -2 }), background: minimized ? "transparent" : "var(--accent-text)", boxShadow: minimized ? "inset 0 0 0 1.2px var(--accent-text)" : "none", opacity: minimized ? 0.8 : 1 }} />}
      {hot && <span className={`tip ${vertical ? "tip-right" : "tip-top"}`}>{app.name}</span>}
    </motion.button>
  );
}

function Desktop({ p, set, reset, w, h }) {
  const { openBrand, canFrame, device, setDevice, setLaunch, fs } = useCtx();
  const now = useNow(10000);
  const commands = useCommands({ set, reset });
  const picked = useMemo(() => pickedApps(p), [p.apps, p.network]);
  const apps = useMemo(() => [...SYSTEM_APPS, ...picked], [picked]);
  const dockApps = useMemo(() => [...SYSTEM_APPS, ...picked.slice(0, 5)], [picked]);
  const [wins, setWins] = useState([{ id: "welcome", desk: "d1", min: false, max: false, snap: null, rect: null, from: null, n: 0, z: 1 }]);
  const winApi = useRef({});
  const nc = useRef(1);
  const [preview, setPreview] = useState(null);
  const [bounce, setBounce] = useState(null);
  const [dmenu, setDmenu] = useState(null);
  const [widgets, setWidgets] = useWidgets(w);
  const [editing, setEditing] = useState(false);
  const [dtMenu, setDtMenu] = useState(null);
  const [panel, setPanel] = useState(null);
  const dk = useDesks();
  const media = useMedia();
  const notifs = useNotifications();
  const [flash, setFlash] = useState(null);
  const [anchor, setAnchor] = useState(null);
  const flashMsg = (icon, text) => { if (notifs.dnd) return; const n = Math.random(); setFlash({ icon, text, n }); setTimeout(() => setFlash((f) => (f?.n === n ? null : f)), 2200); };
  const timer = useTimer((total) => notifs.push({ app: "sistema", title: "Temporizador terminado", body: `Han pasado ${Math.round(total / 60)} min.` }));
  const clip = useClipboard(() => flashMsg(ClipboardList, "Copiado al portapapeles"));
  const [quick, setQuick] = useState({ sound: true });
  const wifi = p.wifiOn && Boolean(p.network);
  const [events, setEvents] = useEvents();
  const [qs, setQs] = useState({ bt: true, plane: false, contrast: false, saver: false, caps: false });
  const [bright, setBright] = useState(100);
  const [vol, setVol] = useState(40);
  const areaRef = useRef(null);
  const zc = useRef(1);
  const mouse = useMotionValue(-9999);
  const bar = p.dock === "barra", side = p.dock === "lateral", float = p.dock === "flotante";
  const topH = bar ? 0 : 48;
  const n = dockApps.length;
  const base = bar ? 32 : side ? Math.max(28, Math.min(44, Math.floor((h - 150) / (n * 1.12)))) : Math.max(30, Math.min(48, Math.floor((w - 120) / (n * 1.15))));
  const inset = { t: 8, r: 8, l: side ? base + 36 : 8, b: float ? base + 40 : 8 };
  const appOf = (id) => [WELCOME_APP, ...apps].find((a) => a.id === id);

  const aw = w, ah = h - topH - (bar ? 52 : 0);
  const maxRect = { x: inset.l, y: inset.t, w: aw - inset.l - inset.r, h: ah - inset.t - inset.b };
  const snapRect = (sd) => { const hw = Math.floor((maxRect.w - 8) / 2); return { x: sd === "l" ? maxRect.x : maxRect.x + hw + 8, y: maxRect.y, w: hw, h: maxRect.h }; };
  const defaultRect = (id, n) => {
    const sz = APP_SIZES[id] ?? (id === "welcome" ? { w: 480, h: 430 } : { w: 460, h: 380 }), off = (n % 5) * 24;
    const ww = Math.min(sz.w, aw - 16), y = 14 + off, hh = Math.max(240, Math.min(sz.h, ah - y - (float ? base + 28 : 10)));
    return { x: Math.max(8, Math.min(aw - ww - 8, (aw - ww) / 2 + off)), y, w: ww, h: hh };
  };
  const freeRectOf = (win) => win.rect ?? defaultRect(win.id, win.n);
  const rectOf = (win) => (win.max ? maxRect : win.snap ? snapRect(win.snap) : freeRectOf(win));
  const dockCenter = (id) => {
    const el = document.querySelector(`[data-dock-id="${id}"]`), box = areaRef.current?.getBoundingClientRect();
    if (!el || !box) return null;
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2 - box.left, y: r.top + r.height / 2 - box.top };
  };
  const open = (id, arg) => {
    setLaunch({ id, arg, n: Math.random() });
    setPanel(null);
    const z = ++zc.current, from = dockCenter(id);
    const exists = wins.find((x) => x.id === id);
    if (exists && !exists.min && exists.desk !== dk.desk) dk.setDesk(exists.desk);
    if (!exists) setBounce({ id, n: Math.random() });
    setWins((ws) => (ws.some((x) => x.id === id) ? ws.map((x) => (x.id === id ? { ...x, min: false, z, desk: x.min ? dk.desk : x.desk, from: x.min ? from : null } : x)) : [...ws, { id, desk: dk.desk, min: false, max: false, snap: null, rect: null, from, n: nc.current++, z }]));
  };
  const close = (id) => setWins((ws) => ws.filter((x) => x.id !== id));
  const patch = (id, f) => setWins((ws) => ws.map((x) => (x.id === id ? { ...x, ...f(x) } : x)));
  const focus = (id) => { const z = ++zc.current; patch(id, () => ({ z })); };
  const geom = (id, g) => patch(id, () => ({
    ...(g.rect ? { rect: g.rect } : {}), ...(g.max !== undefined ? { max: g.max } : {}), ...(g.snap !== undefined ? { snap: g.snap } : {}),
    ...(g.snapTo ? (g.snapTo === "max" ? { max: true, snap: null } : { snap: g.snapTo, max: false }) : {}),
  }));
  const top = [...wins].filter((x) => !x.min && x.desk === dk.desk).sort((a, b) => b.z - a.z)[0];
  const title = top ? appOf(top.id)?.name : "Escritorio";
  const dockClick = (id) => {
    const wn = wins.find((x) => x.id === id);
    if (!wn || wn.min) open(id);
    else if (wn.desk !== dk.desk) { dk.setDesk(wn.desk); focus(id); }
    else if (top?.id === id) winApi.current[id]?.minimize();
    else { focus(id); setBounce(null); }
  };
  const wctx = useMemo(() => ({
    p, events, open,
    files: fs.nodes.filter((n) => !n.trashed && n.kind !== "folder").reduce((a, n) => a + (n.size ?? 0), 0) / 1e9,
    images: fs.nodes.filter((n) => !n.trashed && n.kind === "image" && n.wp),
  }), [p, events, fs.nodes, wins]);
  const addWidget = (T) => {
    const sz = T.sizes.includes("m") && T.type !== "rendimiento" && T.type !== "reloj" ? "m" : T.sizes[0], d = W_DIM[sz];
    setWidgets((ws) => [...ws, { id: `w${Date.now()}`, type: T.type, size: sz, ...freeSpot(ws, d, w, h, topH) }]);
  };
  const dockCtx = (e, id) => { e.preventDefault(); setPanel(null); setDmenu({ id, x: e.clientX, y: e.clientY }); };

  const appOfN = (id) => appOf(id) ?? SYS_APP;
  const switchDesk = (id) => { dk.setDesk(id); flashMsg(Layers, `Escritorio ${dk.no(id)}`); };
  const addDesk = () => { dk.add(); flashMsg(Layers, `Escritorio ${dk.desks.length + 1}`); };
  const removeDesk = (id) => { const fb = dk.remove(id); if (fb) setWins((ws) => ws.map((x) => (x.desk === id ? { ...x, desk: fb } : x))); };
  const focusWin = (id) => { const wn = wins.find((x) => x.id === id); if (!wn) return; setPanel(null); if (wn.min) open(id); else { if (wn.desk !== dk.desk) dk.setDesk(wn.desk); focus(id); } };
  const layoutWin = (id, how) => { geom(id, { snapTo: how }); focus(id); setPanel(null); };
  const hereWin = (id) => wins.find((x) => x.id === id)?.desk === dk.desk && winApi.current[id];
  const minWin = (id) => (hereWin(id) ? winApi.current[id].minimize() : patch(id, () => ({ min: true })));
  const closeWin = (id) => (hereWin(id) ? winApi.current[id].close() : close(id));
  const openNotif = (n) => { setPanel(null); if (n.app && appOf(n.app)) open(n.app); notifs.dismiss(n.id); };
  const recentFiles = useMemo(() => fs.nodes.filter((x) => x.kind !== "folder" && !x.trashed).sort((a, b) => b.mtime - a.mtime).slice(0, 6), [fs.nodes]);
  const openFile = (f) => { const a = FM_ASSOC[f.kind]; if (a && appOf(a)) open(a, f.id); else open("archivos"); };
  const stepRef = useRef(); stepRef.current = (d) => { const id = dk.step(d); flashMsg(Layers, `Escritorio ${dk.no(id)}`); };
  useEffect(() => {
    const h = (e) => { const d = e.detail ?? {}; notifs.push({ app: d.app ?? "sistema", title: d.title ?? "Aviso", body: d.body ?? "" }); };
    window.addEventListener("cairn:notify", h);
    const t = setTimeout(() => notifs.push({ app: "sistema", title: "Cairn OS", body: "Las tres islas están listas: Espacios, isla dinámica y bandeja." }), 2200);
    return () => { window.removeEventListener("cairn:notify", h); clearTimeout(t); };
  }, []);
  useOnChange(() => flashMsg(vol === 0 ? VolumeX : Volume2, `Volumen ${vol} %`), [vol]);
  useOnChange(() => flashMsg(wifi ? Wifi : WifiOff, wifi ? `Conectado a ${p.network}` : "Wi‑Fi desactivado"), [wifi]);
  useEffect(() => {
    const k = (e) => {
      if (e.ctrlKey && e.altKey && e.key === "ArrowRight") { e.preventDefault(); stepRef.current(1); }
      else if (e.ctrlKey && e.altKey && e.key === "ArrowLeft") { e.preventDefault(); stepRef.current(-1); }
      else if (e.ctrlKey && e.altKey && e.key === "ArrowUp") { e.preventDefault(); setPanel((v) => (v === "spaces" ? null : "spaces")); }
      else if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "v") { e.preventDefault(); setAnchor(null); setPanel((v) => (v === "clip" ? null : "clip")); }
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);
  useEffect(() => {
    const k = (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") { e.preventDefault(); setPanel("search"); }
      else if (e.key === "Escape") { setPanel(null); setEditing(false); setDtMenu(null); setDmenu(null); }
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);

  const toggle = (name) => setPanel((v) => (v === name ? null : name));
  const toggleAt = (name, e) => { if (e?.currentTarget) { const r = e.currentTarget.getBoundingClientRect(); setAnchor(r.left + r.width / 2); } toggle(name); };
  const rightPos = (wd) => ({ top: 52, right: Math.max(12, Math.min(w - wd - 12, w - (anchor ?? w - 60) - wd / 2)) });
  const pos = bar ? { sys: { left: 8, bottom: 60 }, cc: { right: 8, bottom: 60 }, cal: { right: 8, bottom: 60 } } : { sys: { left: 12, top: 52 }, cc: { right: 12, top: 52 }, cal: { left: "50%", top: 52 } };
  const sysItems = [
    { icon: Info, label: "Acerca de Cairn", run: openBrand },
    { icon: Settings, label: "Ajustes del sistema", run: () => open("ajustes") },
    { icon: Sparkles, label: "Ver bienvenida", run: () => open("welcome") },
    { icon: LayoutGrid, label: "Editar widgets", run: () => setEditing(true) },
    null,
    { icon: RotateCcw, label: "Reiniciar onboarding", run: reset },
  ];

  const menuBtn = (
    <button id="btn-menu-sistema" type="button" aria-haspopup="menu" aria-expanded={panel === "sys"} onClick={() => toggle("sys")} className="mb-btn">
      <CairnMark size={16} />{bar && "Cairn"}
    </button>
  );
  const tray = (
    <div className="flex items-center gap-0.5">
      <button id="btn-buscar" type="button" className="mb-btn !px-2" aria-label="Buscar (Ctrl+K)" title="Buscar (Ctrl+K)" aria-expanded={panel === "search"} onClick={() => toggle("search")}><Search size={15} /></button>
      <button id="btn-centro" type="button" className="mb-btn !px-2" aria-label="Centro de control" title="Centro de control" aria-expanded={panel === "cc"} onClick={() => toggle("cc")}><SlidersHorizontal size={15} /></button>
      <span className="flex items-center gap-2 px-2" aria-hidden="true">{wifi ? <Wifi size={15} /> : <WifiOff size={15} className="muted" />}<BatteryFull size={17} /></span>
      <button id="btn-reloj-barra" type="button" className="mb-btn font-semibold num whitespace-nowrap" aria-expanded={panel === "cal"} onClick={() => toggle("cal")}>{fmtShort(now, p)} {fmtTime(now, p)}</button>
    </div>
  );
  const dockItems = (vertical) => dockApps.map((a) => (
    <DockItem key={a.id} app={a} base={base} mouse={mouse} magnify={float} vertical={vertical} running={wins.some((x) => x.id === a.id)} minimized={wins.some((x) => x.id === a.id && x.min)} bounce={bounce?.id === a.id ? bounce.n : 0} onOpen={() => dockClick(a.id)} onContext={(e) => dockCtx(e, a.id)} />
  ));

  return (
    <motion.div className="absolute inset-0" style={{ filter: qs.contrast ? "contrast(1.12) saturate(1.08)" : undefined }} initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.35 }}>
      <div aria-hidden="true" className="absolute inset-0 z-[200] pointer-events-none" style={{ background: "#000", opacity: ((100 - bright) / 100) * 0.65 + (qs.saver ? 0.12 : 0), transition: "opacity .15s" }} />
      {!bar && (
        <>
          <div className="absolute z-[60] flex items-center" style={{ left: 12, top: 7 }}>
            <div className="glass topbar-pill pl-1 pr-1.5 gap-0.5" style={{ maxWidth: Math.max(160, w / 2 - 130) }}>
              <button id="btn-menu-sistema" type="button" aria-haspopup="menu" aria-expanded={panel === "sys"} aria-label="Menú de Cairn" onClick={() => toggle("sys")} className="mb-btn !px-2 !rounded-full"><CairnMark size={19} /></button>
              <button id="btn-espacios" type="button" aria-haspopup="dialog" aria-expanded={panel === "spaces"} aria-label="Espacios y ventanas (Ctrl+Alt+↑)" title="Espacios y ventanas (Ctrl+Alt+↑)" onClick={(e) => toggleAt("spaces", e)} className="mb-btn !rounded-full !px-2.5 min-w-0">
                <span className="font-display font-semibold text-[13.5px] truncate">{title}</span>
                {dk.desks.length > 1 && <span className="flex items-center gap-[3px]" role="img" aria-label={`Escritorio ${dk.no(dk.desk)} de ${dk.desks.length}`}>{dk.desks.map((d) => <i key={d.id} className="block h-[5px] rounded-full transition-all" style={{ width: d.id === dk.desk ? 14 : 5, background: "currentColor", opacity: d.id === dk.desk ? 0.9 : 0.35 }} />)}</span>}
                <Layers size={13} className="muted flex-none" />
              </button>
            </div>
          </div>
          <DynamicIsland time={fmtTime(now, p)} date={fmtShort(now, p)} todayKey={dayKey(now)} nowMin={now.getHours() * 60 + now.getMinutes()} events={events} media={media} timer={timer} flash={flash} files={recentFiles} onOpenFile={openFile} onAgenda={() => setPanel("cal")} suppress={panel !== null} />
          <div className="absolute z-[60] flex items-center" style={{ right: 12, top: 7 }}>
            <TrayIsland panel={panel} onToggle={toggleAt} wifi={wifi} vol={vol} onVolume={(d) => setVol((v) => Math.max(0, Math.min(100, v + d)))} notifCount={notifs.items.length} dnd={notifs.dnd} mediaOn={media.playing} timerOn={timer.running || timer.done} useStats={useTrayStats} />
          </div>
        </>
      )}

      <div aria-hidden="true" className="absolute inset-0 z-[1]" onContextMenu={(e) => { e.preventDefault(); setPanel(null); setDmenu(null); setDtMenu({ x: e.clientX, y: e.clientY }); }} />
      {editing && <motion.div aria-hidden="true" className="absolute inset-0 z-[85]" style={{ background: "rgba(8,10,34,.38)", backdropFilter: "blur(3px)", WebkitBackdropFilter: "blur(3px)" }} initial={{ opacity: 0 }} animate={{ opacity: 1 }} />}
      <WidgetLayer widgets={widgets} setWidgets={setWidgets} editing={editing} ctx={wctx} w={w} h={h} topH={topH} onMenu={(m) => { setPanel(null); setDmenu(null); setDtMenu(m); }} />

      <div ref={areaRef} className="absolute inset-x-0 pointer-events-none" style={{ top: topH, bottom: bar ? 52 : 0 }}>
        {preview && (
          <motion.div aria-hidden="true" className="absolute rounded-[14px] pointer-events-none z-[8]" style={{ background: "var(--accent-soft)", boxShadow: "inset 0 0 0 2px var(--accent)" }}
            initial={false} animate={{ ...(preview === "max" ? maxRect : snapRect(preview)), opacity: 1 }} transition={{ type: "spring", stiffness: 400, damping: 36 }}>
            <span className="sr-only">Vista previa de la disposición</span>
          </motion.div>
        )}
        {wins.filter((x) => !x.min).map((win) => {
          const app = appOf(win.id);
          if (!app) return null;
          const here = win.desk === dk.desk, side = dk.desks.findIndex((d) => d.id === win.desk) < dk.desks.findIndex((d) => d.id === dk.desk) ? -70 : 70;
          return (
            <motion.div key={win.id} className="absolute inset-0 pointer-events-none" aria-hidden={!here} initial={false}
              animate={here ? { opacity: 1, x: 0, visibility: "visible" } : { opacity: 0, x: side, transitionEnd: { visibility: "hidden" } }} transition={{ duration: 0.28, ease: [0.22, 1, 0.36, 1] }}>
              <Win win={win} app={app} rect={rectOf(win)} freeRect={freeRectOf(win)} active={here && top?.id === win.id} areaRef={areaRef} api={winApi}
                onGeom={(g) => geom(win.id, g)} onFocus={() => focus(win.id)} onClose={() => close(win.id)} onMin={() => patch(win.id, () => ({ min: true }))}
                onToggleMax={() => patch(win.id, (x) => ({ max: !x.max, snap: null }))} setPreview={setPreview} dockCenter={() => dockCenter(win.id)}>
                <AppContent app={app} p={p} set={set} count={apps.length} primaryLabel="Ver aplicaciones" onPrimary={() => setPanel("search")} reset={reset} openApp={open} />
              </Win>
            </motion.div>
          );
        })}
      </div>

      {float && (
        <div className="absolute bottom-3 inset-x-0 z-40 flex justify-center pointer-events-none">
          <div className="glass pointer-events-auto rounded-[22px] px-2 flex items-end gap-2" style={{ height: base + 16, paddingBottom: 8 }}
            onPointerMove={(e) => e.pointerType === "mouse" && mouse.set(e.clientX)} onPointerLeave={() => mouse.set(-9999)}>
            {dockItems(false)}
          </div>
        </div>
      )}
      {side && (
        <div className="absolute left-3 z-40 flex items-center pointer-events-none" style={{ top: 58, bottom: 10 }}>
          <div className="glass pointer-events-auto rounded-[22px] p-2 flex flex-col gap-2">{dockItems(true)}</div>
        </div>
      )}
      {bar && (
        <div className="glass absolute bottom-0 inset-x-0 h-[52px] z-40 flex items-center gap-3 px-2.5" style={{ borderWidth: "1px 0 0", boxShadow: "none" }}>
          {menuBtn}
          <div className="flex-1 min-w-0 flex justify-center"><div className="flex gap-2">{dockItems(false)}</div></div>
          {tray}
        </div>
      )}

      {dtMenu && <div className="absolute inset-0 z-[97]" onPointerDown={() => setDtMenu(null)} onContextMenu={(e) => { e.preventDefault(); setDtMenu(null); }} />}
      {(panel || dmenu) && <div className="absolute inset-0 z-[65]" style={{ top: bar ? 0 : 46 }} onPointerDown={() => { setPanel(null); setDmenu(null); }} onContextMenu={(e) => { e.preventDefault(); setDmenu(null); }} />}
      <AnimatePresence>
        {panel === "sys" && (
          <motion.div key="sys" role="menu" aria-label="Menú de Cairn" className="pop absolute z-[70] w-[250px] p-1.5" style={pos.sys}
            initial={{ opacity: 0, y: bar ? 8 : -8, scale: 0.97 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.97 }} transition={{ duration: 0.14 }}>
            {sysItems.map((it, i) => it ? (
              <button key={it.label} type="button" role="menuitem" className="menu-item" onClick={() => { setPanel(null); it.run(); }}><it.icon size={16} className="muted" />{it.label}</button>
            ) : <hr key={i} className="my-1 border-t hairline" />)}
          </motion.div>
        )}
        {panel === "spaces" && (
          <motion.div key="spaces" className="absolute z-[70]" style={{ left: 12, top: 52, transformOrigin: "0 0" }} initial={{ opacity: 0, y: -10, scale: 0.94 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.96 }} transition={{ type: "spring", stiffness: 420, damping: 32 }}>
            <SpacesPanel desks={dk.desks} desk={dk.desk} wins={wins} appOf={appOf} apps={apps} rectOf={rectOf} area={{ w: aw, h: ah }} topId={top?.id}
              onSwitch={switchDesk} onAdd={addDesk} onRemove={removeDesk} onFocus={focusWin} onMove={(id, d) => patch(id, () => ({ desk: d }))} onMin={minWin} onClose={closeWin} onLayout={layoutWin} onOpenApp={(id) => open(id)} />
          </motion.div>
        )}
        {panel === "notif" && (
          <motion.div key="notif" className="absolute z-[70]" style={{ ...rightPos(392), transformOrigin: "50% 0" }} initial={{ opacity: 0, y: -10, scale: 0.94 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.96 }} transition={{ type: "spring", stiffness: 420, damping: 32 }}>
            <NotificationCenter items={notifs.items} now={Date.now()} appOf={appOfN} dnd={notifs.dnd} setDnd={notifs.setDnd} onOpen={openNotif} onDismiss={notifs.dismiss} onClearApp={notifs.clearApp} onClearAll={notifs.clearAll}
              onTest={() => notifs.push({ app: ["archivos", "notas", "terminal", "fotos"][Math.floor(Math.random() * 4)], title: "Aviso de prueba", body: "Así se ven los avisos de las apps en Cairn: aparecen como banner y se agrupan aquí." })} />
          </motion.div>
        )}
        {panel === "clip" && (
          <motion.div key="clip" className="absolute z-[70]" style={{ ...rightPos(372), transformOrigin: "50% 0" }} initial={{ opacity: 0, y: -10, scale: 0.94 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.96 }} transition={{ type: "spring", stiffness: 420, damping: 32 }}>
            <ClipboardPanel items={clip.items} now={Date.now()} onCopy={(i) => { clip.copy(i); flashMsg(ClipboardList, "Copiado al portapapeles"); setPanel(null); }} onRemove={clip.remove} onPin={clip.pin} onClear={clip.clear} />
          </motion.div>
        )}
        {["t-monitor", "t-sync", "t-media"].includes(panel) && (
          <motion.div key={panel} className="absolute z-[70]" style={{ ...rightPos(290), transformOrigin: "50% 0" }} initial={{ opacity: 0, y: -10, scale: 0.94 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.96 }} transition={{ type: "spring", stiffness: 420, damping: 32 }}>
            {panel === "t-monitor" && <TrayMonitor useStats={useTrayStats} onOpen={() => open("monitor")} />}
            {panel === "t-sync" && <TraySync onSynced={() => notifs.push({ app: "archivos", title: "Sincronización completada", body: "Tus archivos están al día (servicio de ejemplo)." })} onOpen={() => open("archivos")} />}
            {panel === "t-media" && <TrayMedia media={media} timer={timer} />}
          </motion.div>
        )}
        {panel === "cal" && (
          <motion.div key="cal" className="absolute z-[70]" style={{ ...pos.cal, ...(bar ? { transformOrigin: "100% 100%" } : { x: "-50%", transformOrigin: "50% 0" }) }}
            initial={{ opacity: 0, y: bar ? 10 : -10, scale: 0.94 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.96 }} transition={{ type: "spring", stiffness: 420, damping: 32 }}>
            <TodayPanel p={p} events={events} setEvents={setEvents} />
          </motion.div>
        )}
        {panel === "cc" && (
          <motion.div key="cc" className="absolute z-[70]" style={{ ...pos.cc, transformOrigin: bar ? "100% 100%" : "100% 0" }}
            initial={{ opacity: 0, y: bar ? 10 : -10, scale: 0.94 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, scale: 0.96 }} transition={{ type: "spring", stiffness: 420, damping: 32 }}>
            <QuickPanel p={p} set={set} reset={reset} qs={qs} setQs={setQs} bright={bright} setBright={setBright} vol={vol} setVol={setVol} />
          </motion.div>
        )}
        {dtMenu && (() => {
          const wd = dtMenu.widget ? widgets.find((q) => q.id === dtMenu.widget) : null, T = wd ? wType(wd.type) : null;
          const items = wd
            ? [...T.sizes.map((sz) => ({ icon: Maximize2, label: `Tamaño ${W_SIZE_LABEL[sz].toLowerCase()}${wd.size === sz ? " ✓" : ""}`, run: () => setWidgets((ws) => ws.map((q) => (q.id === wd.id ? { ...q, size: sz } : q))) })), null, { icon: Trash2, label: "Quitar widget", run: () => setWidgets((ws) => ws.filter((q) => q.id !== wd.id)) }, { icon: LayoutGrid, label: "Editar widgets", run: () => setEditing(true) }]
            : [{ icon: LayoutGrid, label: "Editar widgets", run: () => setEditing(true) }, { icon: Plus, label: "Añadir widget", run: () => setEditing(true) }, null, { icon: Palette, label: "Cambiar el fondo…", run: () => open("ajustes") }, { icon: Settings, label: "Ajustes del sistema", run: () => open("ajustes") }];
          return (
            <motion.div key="dtmenu" role="menu" className="pop absolute z-[99] w-[220px] p-1.5" style={{ left: Math.max(8, Math.min(w - 228, dtMenu.x)), top: Math.max(8, Math.min(h - 230, dtMenu.y)) }} initial={{ opacity: 0, scale: 0.96 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.12 }}>
              {items.map((it, i) => it ? <button key={it.label} type="button" role="menuitem" className="menu-item" onClick={() => { setDtMenu(null); it.run(); }}><it.icon size={16} className="muted" />{it.label}</button> : <hr key={i} className="my-1 border-t hairline" />)}
            </motion.div>
          );
        })()}
        {editing && <WidgetGallery key="gallery" ctx={wctx} onAdd={addWidget} onDone={() => setEditing(false)} onReset={() => setWidgets(defaultWidgets(w))} />}
        {dmenu && (() => {
          const wn = wins.find((x) => x.id === dmenu.id), a = appOf(dmenu.id);
          const items = wn
            ? [{ icon: Eye, label: wn.min ? "Mostrar ventana" : "Traer al frente", run: () => open(dmenu.id) }, !wn.min && { icon: Minus, label: "Minimizar", run: () => winApi.current[dmenu.id]?.minimize() }, { icon: X, label: "Cerrar ventana", run: () => (winApi.current[dmenu.id] ? winApi.current[dmenu.id].close() : close(dmenu.id)) }].filter(Boolean)
            : [{ icon: ArrowUpRight, label: `Abrir ${a?.name ?? ""}`, run: () => open(dmenu.id) }];
          return (
            <motion.div key="dmenu" role="menu" className="pop absolute z-[75] w-[210px] p-1.5" style={{ left: Math.max(8, Math.min(w - 218, dmenu.x - 105)), ...(bar || float ? { bottom: h - dmenu.y + 14 } : { top: dmenu.y }) }} initial={{ opacity: 0, scale: 0.96 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.12 }}>
              <p className="px-2.5 py-1.5 text-[12px] font-semibold muted">{a?.name}</p>
              {items.map((it) => <button key={it.label} type="button" role="menuitem" className="menu-item" onClick={() => { setDmenu(null); it.run(); }}><it.icon size={16} className="muted" />{it.label}</button>)}
            </motion.div>
          );
        })()}
        {panel === "search" && (
          <Launcher key="search" top="14%" apps={[...apps, WELCOME_APP]} commands={commands} onClose={() => setPanel(null)}
            onApp={(a) => open(a.id)} onCommand={(c) => { setPanel(null); c.run(); }} />
        )}
      </AnimatePresence>
      <NotificationBanners banners={notifs.banners} appOf={appOfN} onDismiss={notifs.dismissBanner} onOpen={openNotif} top={bar ? 12 : 52} />
    </motion.div>
  );
}

/* ── Móvil ──────────────────────────────────────────────────────── */

function MobileSheet({ app, top, onClose, children }) {
  const bare = BARE_APPS.has(app.id);
  const controls = useDragControls();
  return (
    <motion.section role="dialog" aria-label={app.name} className="glass absolute inset-x-0 bottom-0 z-50 flex flex-col overflow-hidden" style={{ top, borderRadius: "28px 28px 0 0" }}
      drag="y" dragControls={controls} dragListener={false} dragConstraints={{ top: 0, bottom: 0 }} dragElastic={{ top: 0, bottom: 0.6 }}
      onDragEnd={(_, i) => { if (i.offset.y > 110 || i.velocity.y > 700) onClose(); }}
      initial={{ y: "100%" }} animate={{ y: 0 }} exit={{ y: "100%" }} transition={{ type: "spring", stiffness: 330, damping: 36 }}>
      <header onPointerDown={(e) => controls.start(e)} className="flex-none pt-2 pb-2 px-3" style={{ touchAction: "none" }}>
        <i className="block mx-auto w-9 h-[5px] rounded-full mb-2" style={{ background: "var(--line-strong)" }} />
        <div className="flex items-center gap-2.5">
          <AppIcon app={app} className="w-7 h-7" />
          <span className="flex-1 font-display font-semibold text-[16px] truncate">{app.name}</span>
          <button type="button" className="icon-btn" aria-label={`Cerrar ${app.name}`} onPointerDown={(e) => e.stopPropagation()} onClick={onClose}><X size={18} /></button>
        </div>
      </header>
      {bare ? <div className="flex-1 min-h-0" style={{ paddingBottom: 24 }}>{children}</div> : <div className="scroll-y flex-1 min-h-0 px-5 pt-2 pb-14">{children}</div>}
    </motion.section>
  );
}

function MobileHome({ p, set, reset }) {
  const { framed } = useCtx();
  const now = useNow(10000);
  const commands = useCommands({ set, reset });
  const [openId, setOpenId] = useState("welcome");
  const [panel, setPanel] = useState(null);
  const [quick, setQuick] = useState({ sound: true });
  const wifi = p.wifiOn && Boolean(p.network);
  const [page, setPage] = useState(0);
  const scroller = useRef(null);
  const suiteApps = useMemo(() => pickedApps(p), [p.apps, p.network]);
  const homeApps = useMemo(() => [...SYSTEM_APPS.filter((a) => !MOBILE_DOCK.includes(a.id)), ...suiteApps], [suiteApps]);
  const pages = useMemo(() => [homeApps.slice(0, 8), ...chunk(homeApps.slice(8), 16)], [homeApps]);
  const everything = [WELCOME_APP, ...SYSTEM_APPS, ...suiteApps];
  const app = everything.find((a) => a.id === openId);
  const statusH = framed ? 46 : 30;
  const open = (a) => { setPanel(null); setOpenId(a.id); };
  const home = () => { if (openId) setOpenId(null); else setPanel(null); };
  const goPage = (i) => scroller.current?.scrollTo({ left: i * scroller.current.clientWidth, behavior: "smooth" });
  const ink = { color: "#fff", textShadow: "0 1px 3px rgba(0,0,0,.45)" };

  return (
    <motion.div className="absolute inset-0" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.35 }}>
      <motion.div className="absolute inset-0 flex flex-col" style={{ transformOrigin: "50% 35%" }} animate={{ scale: openId ? 0.94 : 1, opacity: openId ? 0.55 : 1 }} transition={{ duration: 0.3 }}>
        <div className="flex items-center justify-between px-6 flex-none" style={{ height: statusH, ...ink }}>
          <span className="font-semibold text-[14px] num">{fmtTime(now, p)}</span>
          <button id="btn-centro-movil" type="button" aria-label="Centro de control" onClick={() => setPanel((v) => (v === "cc" ? null : "cc"))} className="flex items-center gap-2 h-8 px-2 -mr-2 rounded-lg">
            {wifi ? <Wifi size={16} /> : <WifiOff size={16} />}<BatteryFull size={19} />
          </button>
        </div>

        <div ref={scroller} className="flex-1 min-h-0 flex overflow-x-auto snap-x snap-mandatory" style={{ scrollbarWidth: "none" }}
          onScroll={(e) => setPage(Math.round(e.currentTarget.scrollLeft / e.currentTarget.clientWidth))}>
          {pages.map((list, i) => (
            <section key={i} aria-label={`Página ${i + 1}`} className="snap-center min-w-full h-full overflow-y-auto px-[18px] pb-3" style={{ scrollbarWidth: "none" }}>
              {i === 0 && (
                <>
                  <button id="btn-buscar-movil" type="button" onClick={() => setPanel("search")} className="glass w-full h-11 rounded-full flex items-center gap-2.5 px-4 mt-2 muted">
                    <Search size={17} /><span className="text-[14px]">Buscar aplicaciones y acciones</span>
                  </button>
                  <div className="grid grid-cols-2 gap-3 mt-4">
                    <ClockWidget p={p} set={set} className="aspect-square" />
                    <StorageWidget p={p} stack className="aspect-square" />
                  </div>
                </>
              )}
              <div className="grid grid-cols-4 gap-x-3 gap-y-5 mt-6">
                {list.map((a) => (
                  <button key={a.id} id={`app-${a.id}`} type="button" onClick={() => open(a)} className="flex flex-col items-center gap-1.5 min-w-0 active:scale-95 transition-transform">
                    <AppIcon app={a} className="w-full aspect-square max-w-[62px]" />
                    <span className="text-[11px] font-medium w-full truncate text-center" style={ink}>{a.name}</span>
                  </button>
                ))}
              </div>
              {!list.length && <p className="text-center text-[13px] mt-8" style={ink}>No hay aplicaciones adicionales instaladas.</p>}
            </section>
          ))}
        </div>

        {pages.length > 1 && (
          <div className="flex justify-center gap-2 py-3 flex-none">
            {pages.map((_, i) => (
              <button key={i} type="button" aria-label={`Ir a la página ${i + 1}`} aria-current={i === page} onClick={() => goPage(i)} className="p-1">
                <i className="block rounded-full transition-all" style={{ width: i === page ? 18 : 7, height: 7, background: "#fff", opacity: i === page ? 0.95 : 0.5 }} />
              </button>
            ))}
          </div>
        )}
        <div className="px-4 flex-none">
          <div className="glass rounded-[32px] p-3 grid grid-cols-4 gap-3">
            {SYSTEM_APPS.filter((a) => MOBILE_DOCK.includes(a.id)).map((a) => (
              <button key={a.id} type="button" aria-label={`Abrir ${a.name}`} onClick={() => open(a)} className="active:scale-95 transition-transform"><AppIcon app={a} className="w-full aspect-square" /></button>
            ))}
          </div>
        </div>
        <div className="flex-none" style={{ height: 34 }} />
      </motion.div>

      <AnimatePresence>
        {openId && app && (
          <MobileSheet key="sheet" app={app} top={statusH + 6} onClose={() => setOpenId(null)}>
            <AppContent app={app} p={p} set={set} count={SYSTEM_APPS.length + suiteApps.length} primaryLabel="Ver mi inicio" onPrimary={() => setOpenId(null)} reset={reset} openApp={(id) => setOpenId(id)} />
          </MobileSheet>
        )}
      </AnimatePresence>
      {panel && <div className="absolute inset-0 z-[55]" style={{ background: "rgba(8,10,34,.28)" }} onPointerDown={() => setPanel(null)} />}
      <AnimatePresence>
        {panel === "cc" && (
          <motion.div key="cc" className="absolute z-[60] left-3 right-3" style={{ top: statusH + 4 }} initial={{ opacity: 0, y: -16, scale: 0.97 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, y: -10 }} transition={{ duration: 0.18 }}>
            <ControlCenter p={p} set={set} quick={quick} setQuick={setQuick} reset={reset} />
          </motion.div>
        )}
        {panel === "search" && (
          <Launcher key="search" top={statusH + 10} apps={[...SYSTEM_APPS, ...suiteApps, WELCOME_APP]} commands={commands} onClose={() => setPanel(null)}
            onApp={open} onCommand={(c) => { setPanel(null); c.run(); }} />
        )}
      </AnimatePresence>
      <button id="btn-inicio" type="button" aria-label="Volver al inicio" onClick={home} className="absolute left-1/2 -translate-x-1/2 bottom-1 z-[80] w-40 h-7 grid place-items-center">
        <i className="block h-[5px] w-[134px] rounded-full" style={openId ? { background: "var(--text)", opacity: 0.55 } : { background: "rgba(255,255,255,.92)", boxShadow: "0 1px 4px rgba(0,0,0,.35)" }} />
      </button>
    </motion.div>
  );
}

/* ══════════════════════════════════════════════════════════════════
   9 · APP
   ══════════════════════════════════════════════════════════════════ */

function App({ boot }) {
  const [prefs, setPrefs] = useState({ ...DEFAULTS, ...boot.prefs });
  const [step, setStep] = useState(boot.step ?? START_STEP);
  const [screen, setScreen] = useState(boot.screen ?? "setup"); // "setup" | "desktop"
  const [device, setDevice] = useState(boot.device ?? "pc"); // "pc" | "phone"
  const [brand, setBrand] = useState(false);
  const [run, setRun] = useState(0);
  const fs = useFileSystem();
  const [launch, setLaunch] = useState(null);
  const systemDark = useSystemDark();
  const vw = useViewportWidth();
  const canFrame = vw >= 768;
  const framed = canFrame && device === "phone";
  const screenRef = useRef(null);
  const size = useElementSize(screenRef);
  const compact = size.w < 768;
  const dark = prefs.mode === "dark" || (prefs.mode === "auto" && systemDark);
  const set = (key, value) => setPrefs((prev) => ({ ...prev, [key]: value }));
  const reset = () => { fs.reset(); setPrefs(DEFAULTS); setStep(0); setScreen("setup"); setBrand(false); setRun((n) => n + 1); };
  const ctx = { compact, framed, canFrame, device, setDevice, fs, launch, setLaunch, openBrand: () => setBrand(true) };

  const snap = useRef();
  snap.current = { prefs, step, screen, device };
  useEffect(() => { window.claude?.hot?.snapshot?.(() => snap.current); }, []);

  return (
    <AppCtx.Provider value={ctx}>
      <MotionConfig reducedMotion="user">
        <div className="cairn-root relative h-full w-full overflow-hidden" style={themeVars(prefs, dark)}>
          {framed && <Wallpaper id={prefs.wallpaper} className="absolute inset-0 w-full h-full" />}
          {framed && <div className="absolute inset-0" style={{ background: "rgba(8,10,40,.5)", backdropFilter: "blur(28px)", WebkitBackdropFilter: "blur(28px)" }} />}
          <div className={framed ? "absolute inset-0 grid place-items-center" : "absolute inset-0"}>
            <div className={framed ? "device" : "relative w-full h-full"}>
              <div ref={screenRef} className="@container relative w-full h-full overflow-hidden" style={{ borderRadius: framed ? 42 : 0, "--safe-top": framed ? "46px" : "0px" }}>
                <Wallpaper id={prefs.wallpaper} portrait={compact} className="absolute inset-0 w-full h-full" />
                <AnimatePresence mode="wait" initial={false}>
                  {screen === "setup" ? (
                    <motion.div key={`setup-${run}`} className="absolute inset-0 grid place-items-center p-2.5 @sm:p-6 @lg:p-8" style={compact ? { paddingTop: "calc(var(--safe-top) + 10px)" } : undefined} exit={{ opacity: 0 }} transition={{ duration: 0.2 }}>
                      <SetupWindow p={prefs} set={set} setPrefs={setPrefs} step={step} setStep={setStep} enter={() => setScreen("desktop")} reset={reset} />
                    </motion.div>
                  ) : compact ? (
                    <MobileHome key="mobile" p={prefs} set={set} reset={reset} />
                  ) : (
                    <Desktop key="desktop" p={prefs} set={set} reset={reset} w={size.w} h={size.h} />
                  )}
                </AnimatePresence>
                <AnimatePresence>{brand && <BrandSheet key="brand" onClose={() => setBrand(false)} />}</AnimatePresence>
              </div>
              {framed && <i className="island" />}
            </div>
          </div>
          {framed && (
            <div className="glass absolute top-4 right-4 z-10 rounded-2xl p-1.5">
              <Segmented id="dev" label="Vista del sistema" value={device} onChange={setDevice} options={[{ id: "pc", label: "PC", icon: Monitor }, { id: "phone", label: "Móvil", icon: Smartphone }]} />
            </div>
          )}
        </div>
      </MotionConfig>
    </AppCtx.Provider>
  );
}

const start = (data) => createRoot(document.getElementById("root")).render(<App boot={data ?? {}} />);
const hot = window.claude?.hot;
if (hot?.ready) hot.ready(start); else start(hot?.data ?? {});
