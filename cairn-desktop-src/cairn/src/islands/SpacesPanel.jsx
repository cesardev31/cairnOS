import { useState } from "react";
import { Maximize2, Minus, PanelLeft, PanelRight, Plus, Search, X } from "lucide-react";
import { AppGlyph, norm } from "./shared.jsx";

function Ib({ icon: I, label, name, run, off }) {
  return <button className="icon-btn" style={{ width: 26, height: 26, opacity: off ? 0.35 : 1 }} aria-label={`${label} ${name}`} title={label} disabled={off} onClick={run}><I size={14} /></button>;
}

/**
 * Isla izquierda: gestor de escritorios y ventanas + caja de apps.
 * Es un panel “sin estado propio”: Desktop le pasa las ventanas y las acciones.
 */
export default function SpacesPanel({ desks, desk, wins, appOf, apps, rectOf, area, topId, onSwitch, onAdd, onRemove, onFocus, onMove, onMin, onClose, onLayout, onOpenApp }) {
  const [q, setQ] = useState("");
  const list = apps.filter((a) => norm(a.name).includes(norm(q)));
  const ordered = [...wins].sort((a, b) => b.z - a.z);
  const CW = 132, CH = Math.round((CW * area.h) / area.w);
  const dn = (id) => desks.findIndex((d) => d.id === id) + 1;
  return (
    <div role="dialog" aria-label="Espacios y ventanas" className="pop p-3.5 flex flex-col gap-3.5" style={{ width: 620, maxHeight: "calc(100vh - 80px)", overflowY: "auto" }}>
      <section aria-label="Escritorios">
        <div className="flex items-center mb-2"><b className="flex-1 text-[13.5px]">Escritorios</b><span className="muted text-[11.5px] mr-2.5">Ctrl+Alt+← →</span>
          <button className="btn btn-soft" style={{ height: 28, padding: "0 10px", fontSize: 12 }} onClick={onAdd} aria-label="Nuevo escritorio"><Plus size={13} /> Nuevo</button></div>
        <div className="flex gap-2.5 overflow-x-auto pb-1">
          {desks.map((d, i) => (
            <div key={d.id} className="group relative flex-none" style={{ width: CW }}>
              <button onClick={() => onSwitch(d.id)} aria-label={`Escritorio ${i + 1}`} aria-pressed={d.id === desk} className="block rounded-xl overflow-hidden relative" style={{ width: CW, height: CH, background: "linear-gradient(160deg, var(--accent-soft), var(--card))", boxShadow: d.id === desk ? "0 0 0 2px var(--accent)" : "0 0 0 1px var(--line)" }}>
                {wins.filter((x) => x.desk === d.id && !x.min).sort((a, b) => a.z - b.z).map((win) => { const r = rectOf(win), k = CW / area.w, a = appOf(win.id); return <i key={win.id} className="absolute rounded-[3px]" style={{ left: r.x * k, top: r.y * k, width: r.w * k, height: r.h * k, background: `color-mix(in srgb, ${a?.hue ?? "#888"} 55%, var(--surface))`, boxShadow: "0 0 0 1px rgba(255,255,255,.4)" }} />; })}
              </button>
              <div className="text-[11.5px] mt-1 flex justify-between px-0.5"><span className={d.id === desk ? "font-semibold" : "muted"}>Escritorio {i + 1}</span><span className="muted">{wins.filter((x) => x.desk === d.id).length}</span></div>
              {desks.length > 1 && <button aria-label={`Quitar escritorio ${i + 1}`} className="absolute top-1 right-1 w-5 h-5 rounded-full grid place-items-center opacity-0 group-hover:opacity-100 focus:opacity-100" style={{ background: "rgba(0,0,0,.55)", color: "#fff" }} onClick={() => onRemove(d.id)}><X size={11} /></button>}
            </div>
          ))}
        </div>
      </section>

      <section aria-label="Ventanas">
        <b className="text-[13.5px] block mb-2">Ventanas</b>
        <div className="flex flex-col gap-1.5">
          {ordered.map((win) => {
            const a = appOf(win.id); if (!a) return null;
            const here = win.desk === desk && !win.min;
            return (
              <div key={win.id} className="card flex items-center gap-2 pl-2 pr-1.5 h-12 rounded-xl">
                <button className="flex items-center gap-2.5 flex-1 min-w-0 text-left" aria-label={`Ir a ${a.name}`} onClick={() => onFocus(win.id)}>
                  <AppGlyph app={a} className="w-8 h-8 flex-none" />
                  <span className="min-w-0"><span className="block text-[13px] font-medium truncate">{a.name}{win.id === topId && <span className="ml-1.5 text-[10px] font-semibold px-1.5 py-[1px] rounded-full" style={{ background: "var(--accent-soft)", color: "var(--accent-text)" }}>activa</span>}</span>
                    <span className="block muted text-[11px]">{win.min ? "Minimizada" : `Escritorio ${dn(win.desk)}`}{win.max ? " · maximizada" : win.snap ? " · acoplada" : ""}</span></span>
                </button>
                <div className="flex gap-0.5 mr-1" role="group" aria-label={`Mover ${a.name} a otro escritorio`}>
                  {desks.map((d, i) => <button key={d.id} aria-label={`Mover ${a.name} al escritorio ${i + 1}`} onClick={() => onMove(win.id, d.id)} className="w-6 h-6 rounded-md text-[11px] font-semibold num" style={{ background: win.desk === d.id ? "var(--accent)" : "var(--card-hover)", color: win.desk === d.id ? "#fff" : undefined }}>{i + 1}</button>)}
                </div>
                <Ib name={a.name} icon={PanelLeft} label="Mitad izquierda" off={!here} run={() => onLayout(win.id, "l")} />
                <Ib name={a.name} icon={PanelRight} label="Mitad derecha" off={!here} run={() => onLayout(win.id, "r")} />
                <Ib name={a.name} icon={Maximize2} label="Maximizar" off={!here} run={() => onLayout(win.id, "max")} />
                <Ib name={a.name} icon={Minus} label="Minimizar" off={win.min} run={() => onMin(win.id)} />
                <Ib name={a.name} icon={X} label="Cerrar" run={() => onClose(win.id)} />
              </div>
            );
          })}
          {!ordered.length && <p className="muted text-[12.5px] py-2">No hay ventanas abiertas.</p>}
        </div>
      </section>

      <section aria-label="Caja de apps">
        <div className="flex items-center gap-2 mb-2"><b className="flex-1 text-[13.5px]">Caja de apps</b>
          <div className="field flex items-center gap-2" style={{ height: 30, width: 190, borderRadius: 999, paddingLeft: 10 }}><Search size={13} className="muted" /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar app" aria-label="Buscar app" className="flex-1 min-w-0 bg-transparent outline-none border-0 text-[12.5px]" style={{ boxShadow: "none" }} /></div></div>
        <div className="grid grid-cols-6 gap-1.5 scroll-y" style={{ maxHeight: 190 }}>
          {list.map((a) => { const on = wins.some((x) => x.id === a.id); return (
            <button key={a.id} aria-label={`Lanzar ${a.name}`} onClick={() => onOpenApp(a.id)} className="relative flex flex-col items-center gap-1 py-2 rounded-xl hover:bg-[var(--card-hover)] active:scale-95 transition">
              <AppGlyph app={a} className="w-11 h-11" /><span className="text-[11px] truncate w-full text-center px-1">{a.name}</span>
              {on && <i className="absolute bottom-[3px] w-1 h-1 rounded-full" style={{ background: "var(--accent)" }} />}
            </button>); })}
          {!list.length && <p className="muted text-[12.5px] col-span-6 py-3 text-center">Ninguna app coincide.</p>}
        </div>
      </section>
    </div>
  );
}
