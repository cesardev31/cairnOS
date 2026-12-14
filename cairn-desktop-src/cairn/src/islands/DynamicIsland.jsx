import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Aperture, CalendarDays, FileCode, FileText, Inbox, Music2, Pause, Play, SkipBack, SkipForward, Timer } from "lucide-react";
import { Bars, DARK, ProgressRing, hhmm, mmss } from "./shared.jsx";

const PRESETS = [[60, "1 min"], [300, "5 min"], [600, "10 min"], [1500, "Pomodoro 25"]];
const TABS = [["ahora", "Ahora", Music2], ["timer", "Temporizador", Timer], ["bandeja", "Bandeja", Inbox]];
const KIND_ICON = { image: Aperture, text: FileCode };

/**
 * Isla dinámica central (estilo Atoll): reloj en reposo, actividades en vivo
 * (música, temporizador, avisos rápidos) y vista expandida con pestañas.
 */
export default function DynamicIsland({ time, date, todayKey, nowMin, events, media, timer, flash, files, onOpenFile, onAgenda, suppress }) {
  const [hover, setHover] = useState(false), [pin, setPin] = useState(false), [tab, setTab] = useState("ahora");
  const ref = useRef(null), tm = useRef(0);
  const open = (hover || pin) && !suppress;
  useEffect(() => { if (suppress) { setPin(false); setHover(false); } }, [suppress]);
  useEffect(() => {
    if (!pin) return;
    const f = (e) => { if (!ref.current?.contains(e.target)) { setPin(false); setHover(false); } };
    document.addEventListener("pointerdown", f);
    return () => document.removeEventListener("pointerdown", f);
  }, [pin]);
  useEffect(() => {
    const k = (e) => { if (e.key === "Escape") { setPin(false); setHover(false); } };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);
  useEffect(() => { if (timer.done) setTab("timer"); }, [timer.done]);

  const enter = () => { clearTimeout(tm.current); tm.current = setTimeout(() => setHover(true), 120); };
  const leave = () => { clearTimeout(tm.current); tm.current = setTimeout(() => setHover(false), 240); };
  const mode = flash ? "flash" : timer.running || timer.done ? "timer" : media.playing ? "media" : "idle";
  const W = open ? 448 : mode === "idle" ? 190 : mode === "flash" ? Math.min(360, 96 + flash.text.length * 7.4) : 276;
  const next = events.filter((e) => e.day === todayKey && e.end > nowMin).sort((a, b) => a.start - b.start)[0];
  const t = media.track, FlashIcon = flash?.icon;

  const compact = (
    <div className="h-[34px] w-full flex items-center justify-between px-3.5 gap-2.5 whitespace-nowrap">
      {mode === "idle" && <><span className="flex-1 text-right font-display font-bold text-[14.5px] num">{time}</span><i className="block w-[3px] h-[3px] rounded-full" style={{ background: "#7c82b8" }} /><span className="flex-1 text-[12.5px] font-medium num" style={{ color: "#9aa0d6" }}>{date}</span></>}
      {mode === "media" && <><span className="w-[22px] h-[22px] rounded-md grid place-items-center flex-none" style={{ background: `linear-gradient(140deg, ${t.c[0]}, ${t.c[1]})` }}><Music2 size={12} color="#fff" /></span><span className="font-display font-bold text-[13.5px] num">{time}</span><Bars on={media.playing} /></>}
      {mode === "timer" && <><ProgressRing value={timer.total ? timer.left / timer.total : 0} /><span className="font-display font-bold text-[13.5px] num">{time}</span><span className="text-[13px] font-semibold num" style={{ color: timer.done ? "#7ee0a1" : "#b8bcff" }}>{timer.done ? "¡Listo!" : mmss(timer.left)}</span></>}
      {mode === "flash" && <><FlashIcon size={15} className="flex-none" style={{ color: "#b8bcff" }} /><span className="flex-1 text-center text-[12.5px] font-semibold truncate">{flash.text}</span></>}
    </div>
  );

  const body = {
    ahora: (
      <div className="flex flex-col gap-2.5">
        <div className="flex gap-3.5 h-[108px]">
          <div className="w-[108px] h-[108px] rounded-2xl grid place-items-center flex-none" style={{ background: `linear-gradient(140deg, ${t.c[0]}, ${t.c[1]})`, boxShadow: "0 12px 26px -12px rgba(0,0,0,.6)" }}><Music2 size={34} color="#fff" /></div>
          <div className="flex-1 min-w-0 flex flex-col justify-between">
            <div><div className="text-[14px] font-semibold truncate">{t.t}</div><div className="text-[11.5px] truncate" style={{ color: "#9aa0d6" }}>{t.a} · pista de ejemplo</div></div>
            <div>
              <input type="range" min={0} max={t.d} value={media.pos} aria-label="Progreso de la pista" onChange={(e) => media.seek(+e.target.value)} className="w-full block" style={{ accentColor: "#b8bcff", height: 14 }} />
              <div className="flex justify-between text-[10.5px] num" style={{ color: "#8f94c4" }}><span>{mmss(media.pos)}</span><span>-{mmss(t.d - media.pos)}</span></div>
            </div>
            <div className="flex items-center justify-center gap-3.5">
              <button className="icon-btn" aria-label="Anterior" onClick={media.prev} style={{ color: "#e8eaff" }}><SkipBack size={16} fill="currentColor" /></button>
              <button aria-label={media.playing ? "Pausar" : "Reproducir"} onClick={media.toggle} className="w-9 h-9 rounded-full grid place-items-center active:scale-95 transition" style={{ background: "#f2f3ff", color: "#14163f" }}>{media.playing ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" style={{ marginLeft: 2 }} />}</button>
              <button className="icon-btn" aria-label="Siguiente" onClick={media.next} style={{ color: "#e8eaff" }}><SkipForward size={16} fill="currentColor" /></button>
            </div>
          </div>
        </div>
        <button onClick={onAgenda} className="flex items-center gap-2 text-[12px] h-7 px-2.5 rounded-lg text-left" style={{ background: "rgba(255,255,255,.07)" }}><CalendarDays size={13} style={{ color: "#b8bcff" }} /><span className="truncate flex-1">{next ? `${hhmm(next.start)} · ${next.title}` : "Sin más eventos hoy"}</span><span style={{ color: "#8f94c4" }}>Agenda</span></button>
      </div>
    ),
    timer: (
      <div className="flex items-center gap-5 h-[146px]">
        <div className="relative flex-none" style={{ width: 112, height: 112 }}>
          <ProgressRing value={timer.total ? timer.left / timer.total : 0} size={112} stroke={6} color={timer.done ? "#7ee0a1" : "#b8bcff"} />
          <div className="absolute inset-0 grid place-items-center font-display font-bold text-[24px] num">{timer.done ? "¡Listo!" : mmss(timer.left)}</div>
        </div>
        <div className="flex-1 flex flex-col gap-3">
          <div className="flex gap-1.5 flex-wrap">{PRESETS.map(([s, l]) => <button key={s} onClick={() => timer.start(s)} className="h-7 px-2.5 rounded-full text-[11.5px] font-semibold" style={{ background: timer.total === s ? "rgba(184,188,255,.28)" : "rgba(255,255,255,.09)" }}>{l}</button>)}</div>
          <div className="flex gap-2">
            {timer.running && <button className="btn btn-soft" style={{ height: 30, fontSize: 12 }} onClick={timer.pause}><Pause size={13} /> Pausar</button>}
            {!timer.running && timer.left > 0 && <button className="btn btn-soft" style={{ height: 30, fontSize: 12 }} onClick={timer.resume}><Play size={13} /> Reanudar</button>}
            {timer.total > 0 && <button className="btn btn-soft" style={{ height: 30, fontSize: 12 }} onClick={timer.reset}>Reiniciar</button>}
          </div>
          {!timer.total && <p className="text-[11.5px]" style={{ color: "#8f94c4" }}>Elige una duración para empezar.</p>}
        </div>
      </div>
    ),
    bandeja: (
      <div className="h-[146px]">
        <p className="text-[11.5px] mb-2" style={{ color: "#8f94c4" }}>Archivos recientes</p>
        <div className="grid grid-cols-3 gap-2">
          {files.slice(0, 6).map((f) => { const I = KIND_ICON[f.kind] ?? FileText; return (
            <button key={f.id} onClick={() => onOpenFile(f)} className="flex flex-col items-center gap-1.5 py-2.5 px-1.5 rounded-xl text-[11.5px] min-w-0" style={{ background: "rgba(255,255,255,.07)" }} aria-label={`Abrir ${f.name}`}><I size={18} style={{ color: "#b8bcff" }} /><span className="truncate w-full text-center">{f.name}</span></button>); })}
          {!files.length && <p className="col-span-3 text-[12px]" style={{ color: "#8f94c4" }}>No hay archivos todavía.</p>}
        </div>
      </div>
    ),
  };

  return (
    <motion.div ref={ref} id="btn-reloj" role="group" aria-label="Isla dinámica" aria-expanded={open} onPointerEnter={enter} onPointerLeave={leave} onClick={() => { if (!open) { setPin(true); setHover(true); } }}
      className="absolute overflow-hidden cursor-default select-none"
      style={{ ...DARK, left: "50%", top: 7, x: "-50%", zIndex: open ? 72 : 60, color: "#f2f3ff", background: "rgba(10,12,32,.88)", backdropFilter: "blur(22px) saturate(1.4)", WebkitBackdropFilter: "blur(22px) saturate(1.4)", boxShadow: "0 0 0 1px rgba(255,255,255,.14), 0 16px 40px -14px rgba(0,0,0,.6)" }}
      initial={false} animate={{ width: W, height: open ? 214 : 34, borderRadius: open ? 28 : 17 }} transition={{ type: "spring", stiffness: 380, damping: 34 }}>
      <AnimatePresence mode="popLayout" initial={false}>
        {!open ? (
          <motion.div key={`c-${mode}`} initial={{ opacity: 0, filter: "blur(4px)" }} animate={{ opacity: 1, filter: "blur(0px)" }} exit={{ opacity: 0, filter: "blur(4px)" }} transition={{ duration: 0.16 }}>{compact}</motion.div>
        ) : (
          <motion.div key="open" className="px-4 pt-2.5 pb-3" initial={{ opacity: 0, filter: "blur(6px)" }} animate={{ opacity: 1, filter: "blur(0px)" }} exit={{ opacity: 0, filter: "blur(6px)" }} transition={{ duration: 0.18, delay: 0.05 }} style={{ width: 448 }}>
            <div className="flex items-center gap-1 mb-2.5" role="tablist">
              {TABS.map(([id, l, I]) => <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)} className="flex items-center gap-1.5 h-7 px-2.5 rounded-full text-[12px] font-semibold" style={{ background: tab === id ? "rgba(255,255,255,.14)" : "transparent", color: tab === id ? "#fff" : "#9aa0d6" }}><I size={13} />{l}{id === "timer" && (timer.running || timer.done) && <i className="block w-1.5 h-1.5 rounded-full" style={{ background: timer.done ? "#7ee0a1" : "#b8bcff" }} />}</button>)}
              <span className="flex-1" /><span className="text-[12px] font-semibold num" style={{ color: "#9aa0d6" }}>{time} · {date}</span>
            </div>
            {body[tab]}
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}
