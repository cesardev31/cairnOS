import { useEffect, useRef, useState } from "react";
import { Activity, Check, Cloud, Music2, Pause, Play, RefreshCw, SkipBack, SkipForward, Timer } from "lucide-react";
import { mmss } from "./shared.jsx";

function Frame({ label, width = 280, icon: I, title, children }) {
  return (
    <div role="dialog" aria-label={label} className="pop p-3.5 flex flex-col gap-3" style={{ width }}>
      <div className="flex items-center gap-2"><span className="grid place-items-center w-7 h-7 rounded-lg" style={{ background: "var(--accent-soft)", color: "var(--accent-text)" }}><I size={15} /></span><b className="text-[13.5px]">{title}</b></div>
      {children}
    </div>
  );
}
const Bar = ({ label, v, color }) => (
  <div><div className="flex justify-between text-[12px] mb-1"><span className="muted">{label}</span><span className="num font-medium">{Math.round(v)} %</span></div>
    <div className="h-1.5 rounded-full overflow-hidden" style={{ background: "var(--track)" }}><div className="h-full rounded-full" style={{ width: `${v}%`, background: color, transition: "width .6s" }} /></div></div>
);

export function TrayMonitor({ useStats, onOpen }) {
  const { cpu, mem } = useStats();
  return (
    <Frame label="Monitor del sistema" icon={Activity} title="Monitor del sistema" width={270}>
      <Bar label="Procesador" v={cpu} color="var(--accent)" /><Bar label="Memoria" v={mem} color="#2bb3a3" />
      <p className="muted text-[11px]">Valores simulados.</p>
      <button className="btn btn-soft w-full" onClick={onOpen}>Abrir Monitor</button>
    </Frame>
  );
}

export function TraySync({ onSynced, onOpen }) {
  const [busy, setBusy] = useState(false), [last, setLast] = useState("hace un momento"), t = useRef(0);
  useEffect(() => () => clearTimeout(t.current), []);
  const run = () => { setBusy(true); t.current = setTimeout(() => { setBusy(false); setLast("ahora mismo"); onSynced(); }, 1500); };
  return (
    <Frame label="Sincronización" icon={Cloud} title="Sincronización" width={270}>
      <div className="flex items-center gap-2 text-[13px]">{busy ? <RefreshCw size={15} className="animate-spin" /> : <Check size={15} style={{ color: "#1fa971" }} />}<span>{busy ? "Sincronizando…" : "Todo está al día"}</span></div>
      <p className="muted text-[11.5px] -mt-1.5">Última vez: {last}. Servicio de ejemplo, no hay nube real.</p>
      <div className="flex gap-2"><button className="btn btn-soft flex-1" disabled={busy} onClick={run}>Sincronizar</button><button className="btn btn-soft flex-1" onClick={onOpen}>Abrir Archivos</button></div>
    </Frame>
  );
}

export function TrayMedia({ media, timer }) {
  const t = media.track;
  return (
    <Frame label="Reproducción y temporizador" icon={Music2} title="Ahora" width={290}>
      <div className="flex items-center gap-3">
        <span className="w-12 h-12 rounded-xl grid place-items-center flex-none" style={{ background: `linear-gradient(140deg, ${t.c[0]}, ${t.c[1]})` }}><Music2 size={20} color="#fff" /></span>
        <div className="min-w-0 flex-1"><div className="text-[13px] font-semibold truncate">{t.t}</div><div className="muted text-[11.5px] truncate">{t.a} · {mmss(media.pos)}</div></div>
      </div>
      <div className="flex items-center justify-center gap-3">
        <button className="icon-btn" aria-label="Anterior" onClick={media.prev}><SkipBack size={16} /></button>
        <button className="btn btn-primary" style={{ width: 40, height: 40, padding: 0, borderRadius: 999 }} aria-label={media.playing ? "Pausar" : "Reproducir"} onClick={media.toggle}>{media.playing ? <Pause size={16} /> : <Play size={16} />}</button>
        <button className="icon-btn" aria-label="Siguiente" onClick={media.next}><SkipForward size={16} /></button>
      </div>
      {(timer.running || timer.done || timer.left > 0) && <div className="flex items-center gap-2 text-[12.5px] pt-2 hairline border-t"><Timer size={14} className="muted" /><span className="flex-1">{timer.done ? "Temporizador terminado" : "Temporizador"}</span><span className="num font-semibold">{timer.done ? "0:00" : mmss(timer.left)}</span></div>}
    </Frame>
  );
}
