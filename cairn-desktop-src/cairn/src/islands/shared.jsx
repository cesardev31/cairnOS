import { motion } from "framer-motion";
import { Bell } from "lucide-react";

export const DARK = {
  "--text": "#f2f3ff", "--muted": "#9aa0d6", "--card": "rgba(255,255,255,.07)", "--card-hover": "rgba(255,255,255,.12)",
  "--line": "rgba(255,255,255,.12)", "--line-strong": "rgba(255,255,255,.22)", "--track": "rgba(255,255,255,.16)", "--pill": "rgba(255,255,255,.12)",
};
export const SYS_APP = { id: "sistema", name: "Sistema", icon: Bell, hue: "#8a7df0" };
export const norm = (s) => s.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
export const mmss = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
export const hhmm = (m) => `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
export function relTime(at, now = Date.now()) {
  const s = Math.max(0, (now - at) / 1000);
  if (s < 45) return "ahora";
  if (s < 3600) return `hace ${Math.max(1, Math.round(s / 60))} min`;
  if (s < 86400) return `hace ${Math.round(s / 3600)} h`;
  return "ayer";
}
export function AppGlyph({ app, className = "w-7 h-7", style }) {
  const Ico = (app ?? SYS_APP).icon;
  return <span className={`app-icon ${className}`} style={{ "--hue": (app ?? SYS_APP).hue, ...style }}><Ico strokeWidth={2} className="app-glyph" /></span>;
}
export function ProgressRing({ value, size = 22, stroke = 3, color = "#b8bcff" }) {
  const r = (size - stroke) / 2, c = 2 * Math.PI * r;
  return (
    <svg width={size} height={size} className="flex-none -rotate-90" aria-hidden="true">
      <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="rgba(255,255,255,.18)" strokeWidth={stroke} />
      <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke={color} strokeWidth={stroke} strokeLinecap="round" strokeDasharray={c} strokeDashoffset={c * (1 - Math.max(0, Math.min(1, value)))} style={{ transition: "stroke-dashoffset .9s linear" }} />
    </svg>
  );
}
export function Bars({ on }) {
  return (
    <span className="flex items-end gap-[2px] h-[14px]" aria-hidden="true">
      {[0, 1, 2, 3].map((i) => <motion.i key={i} className="block w-[3px] rounded-full" style={{ background: "#b8bcff", height: 4 }} animate={on ? { height: [4, 13, 6, 11, 4] } : { height: 4 }} transition={{ duration: 0.9 + i * 0.13, repeat: on ? Infinity : 0, ease: "easeInOut" }} />)}
    </span>
  );
}
