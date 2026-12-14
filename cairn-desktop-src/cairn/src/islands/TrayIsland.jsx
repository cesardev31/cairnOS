import { Activity, BatteryFull, Bell, BellOff, Cloud, ClipboardList, Music2, Search, Timer, Volume2, VolumeX, Wifi, WifiOff } from "lucide-react";

function TrayBtn({ panel, onToggle, id, icon: I, label, name, badge, warn, className = "" }) {
  return (
    <button id={id} type="button" className={`mb-btn !px-[7px] !rounded-full relative ${className}`} aria-label={label} title={label} aria-expanded={panel === name} onClick={(e) => onToggle(name, e)} style={warn ? { color: "#e5565f" } : undefined}>
      <I size={15} />{badge ? <span className="absolute -top-[1px] -right-[1px] min-w-[14px] h-[14px] px-[3px] rounded-full grid place-items-center text-[9px] font-bold text-white num" style={{ background: "var(--accent)", boxShadow: "0 0 0 1.5px var(--surface)" }}>{badge > 9 ? "9+" : badge}</span> : null}
    </button>
  );
}

/** Isla derecha: búsqueda · iconos de bandeja de las apps · notificaciones · estado del sistema. */
export default function TrayIsland({ panel, onToggle, wifi, vol, onVolume, notifCount, dnd, mediaOn, timerOn, useStats }) {
  const { cpu } = useStats();
  return (
    <div className="glass topbar-pill px-1.5 gap-0.5" role="toolbar" aria-label="Bandeja del sistema">
      <TrayBtn panel={panel} onToggle={onToggle} id="btn-buscar" icon={Search} label="Buscar (Ctrl+K)" name="search" />
      <i className="block w-px h-4 mx-0.5" style={{ background: "var(--line-strong)" }} aria-hidden="true" />
      <TrayBtn panel={panel} onToggle={onToggle} id="tray-monitor" icon={Activity} label={`Monitor del sistema · CPU ${Math.round(cpu)} %`} name="t-monitor" warn={cpu > 85} />
      <TrayBtn panel={panel} onToggle={onToggle} id="tray-sync" icon={Cloud} label="Sincronización" name="t-sync" />
      {mediaOn && <TrayBtn panel={panel} onToggle={onToggle} id="tray-media" icon={Music2} label="Reproduciendo" name="t-media" />}
      {timerOn && <TrayBtn panel={panel} onToggle={onToggle} id="tray-timer" icon={Timer} label="Temporizador" name="t-media" />}
      <TrayBtn panel={panel} onToggle={onToggle} id="btn-portapapeles" icon={ClipboardList} label="Portapapeles (Ctrl+Shift+V)" name="clip" />
      <i className="block w-px h-4 mx-0.5" style={{ background: "var(--line-strong)" }} aria-hidden="true" />
      <TrayBtn panel={panel} onToggle={onToggle} id="btn-notif" icon={dnd ? BellOff : Bell} label={dnd ? "Notificaciones (No molestar)" : "Notificaciones"} name="notif" badge={dnd ? 0 : notifCount} />
      <button id="btn-centro" type="button" className="mb-btn !px-2 !rounded-full" aria-label="Centro de control" title="Centro de control" aria-expanded={panel === "cc"} onClick={(e) => onToggle("cc", e)} onWheel={(e) => onVolume(e.deltaY < 0 ? 5 : -5)}>
        {wifi ? <Wifi size={15} /> : <WifiOff size={15} className="muted" />}{vol === 0 ? <VolumeX size={15} className="ml-1.5 muted" /> : <Volume2 size={15} className="ml-1.5" />}<BatteryFull size={17} className="ml-1.5" />
      </button>
    </div>
  );
}
