import { useState } from "react";
import { Bell, Moon, X } from "lucide-react";
import { AppGlyph, relTime } from "./shared.jsx";

function Card({ n, now, onOpen, onDismiss, style, tabIndex }) {
  return (
    <div className="group relative card rounded-2xl pl-3 pr-9 py-2.5 text-left w-full cursor-default" style={style}>
      <button className="block w-full text-left" tabIndex={tabIndex} onClick={() => onOpen(n)} aria-label={`${n.title}. ${n.body}`}>
        <div className="flex justify-between gap-2"><span className="text-[13px] font-semibold truncate">{n.title}</span><span className="muted text-[11px] flex-none num">{relTime(n.at, now)}</span></div>
        <p className="text-[12.5px] muted leading-snug" style={{ display: "-webkit-box", WebkitLineClamp: 2, WebkitBoxOrient: "vertical", overflow: "hidden" }}>{n.body}</p>
      </button>
      <button tabIndex={tabIndex} aria-label={`Descartar ${n.title}`} onClick={() => onDismiss(n.id)} className="absolute top-2 right-2 w-5 h-5 rounded-full grid place-items-center opacity-0 group-hover:opacity-100 focus:opacity-100" style={{ background: "var(--card-hover)" }}><X size={11} /></button>
    </div>
  );
}

/** Centro de notificaciones agrupado por app (estilo Apple) con modo No molestar. */
export default function NotificationCenter({ items, now, appOf, dnd, setDnd, onOpen, onDismiss, onClearApp, onClearAll, onTest }) {
  const [open, setOpen] = useState({});
  const groups = [];
  for (const n of items) { let g = groups.find((x) => x.app === n.app); if (!g) groups.push((g = { app: n.app, list: [] })); g.list.push(n); }
  return (
    <div role="dialog" aria-label="Notificaciones" className="pop p-3.5 flex flex-col gap-3" style={{ width: 392, maxHeight: "calc(100vh - 80px)", overflowY: "auto" }}>
      <div className="flex items-center gap-2">
        <b className="flex-1 text-[15px] font-display">Notificaciones</b>
        <button className="btn btn-soft" style={{ height: 28, padding: "0 10px", fontSize: 12 }} aria-pressed={dnd} onClick={() => setDnd(!dnd)} aria-label="No molestar"><Moon size={13} fill={dnd ? "currentColor" : "none"} /> {dnd ? "Activado" : "No molestar"}</button>
        {items.length > 0 && <button className="btn btn-soft" style={{ height: 28, padding: "0 10px", fontSize: 12 }} onClick={onClearAll}>Borrar todo</button>}
      </div>
      {dnd && <p className="muted text-[11.5px] -mt-1">Los avisos llegan aquí en silencio, sin banners.</p>}
      {groups.map((g) => {
        const app = appOf(g.app), ex = open[g.app] || g.list.length === 1, shown = ex ? g.list : [g.list[0]];
        return (
          <section key={g.app} aria-label={app.name} className="flex flex-col gap-1.5">
            <div className="group/h flex items-center gap-2 px-0.5"><AppGlyph app={app} className="w-5 h-5" /><span className="flex-1 text-[11.5px] font-semibold uppercase tracking-wider muted">{app.name}</span>
              {g.list.length > 1 && <button className="text-[11.5px] muted hover:underline" onClick={() => setOpen((o) => ({ ...o, [g.app]: !ex }))}>{ex ? "Mostrar menos" : `${g.list.length} avisos`}</button>}
              <button className="icon-btn" style={{ width: 22, height: 22 }} aria-label={`Borrar avisos de ${app.name}`} onClick={() => onClearApp(g.app)}><X size={12} /></button></div>
            <div className="relative" style={{ paddingBottom: !ex && g.list.length > 1 ? 10 : 0 }}>
              {!ex && g.list.length > 2 && <i className="absolute inset-x-5 bottom-0 h-3 rounded-b-2xl" style={{ background: "var(--card)", boxShadow: "0 0 0 1px var(--line)", opacity: 0.6 }} />}
              {!ex && g.list.length > 1 && <i className="absolute inset-x-2.5 bottom-[5px] h-3 rounded-b-2xl" style={{ background: "var(--card)", boxShadow: "0 0 0 1px var(--line)", opacity: 0.85 }} />}
              <div className="relative flex flex-col gap-1.5">{shown.map((n) => <Card key={n.id} n={n} now={now} onOpen={onOpen} onDismiss={onDismiss} />)}</div>
            </div>
          </section>
        );
      })}
      {!items.length && <div className="flex flex-col items-center gap-2 py-7 muted"><Bell size={26} /><p className="text-[13px]">Estás al día</p></div>}
      <button className="text-[11.5px] muted hover:underline self-center" onClick={onTest}>Probar una notificación</button>
    </div>
  );
}
