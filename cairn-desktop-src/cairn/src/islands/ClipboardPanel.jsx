import { useState } from "react";
import { ClipboardList, Pin, Search, Trash2, X } from "lucide-react";
import { norm, relTime } from "./shared.jsx";

/** Historial del portapapeles: copia lo que seleccionas en cualquier app; fija, busca y vuelve a copiar. */
export default function ClipboardPanel({ items, now, onCopy, onRemove, onPin, onClear }) {
  const [q, setQ] = useState("");
  const list = items.filter((i) => norm(i.text).includes(norm(q))).sort((a, b) => (b.pin - a.pin) || b.at - a.at);
  return (
    <div role="dialog" aria-label="Portapapeles" className="pop p-3.5 flex flex-col gap-2.5" style={{ width: 372, maxHeight: "calc(100vh - 80px)" }}>
      <div className="flex items-center gap-2"><b className="flex-1 text-[15px] font-display">Portapapeles</b>
        <button className="btn btn-soft" style={{ height: 28, padding: "0 10px", fontSize: 12 }} onClick={onClear} disabled={!items.some((i) => !i.pin)}><Trash2 size={13} /> Vaciar</button></div>
      <div className="field flex items-center gap-2" style={{ height: 32, borderRadius: 999, paddingLeft: 12 }}><Search size={13} className="muted" /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Buscar en el historial" aria-label="Buscar en el portapapeles" className="flex-1 min-w-0 bg-transparent outline-none border-0 text-[12.5px]" style={{ boxShadow: "none" }} /></div>
      <div className="scroll-y flex flex-col gap-1.5" style={{ maxHeight: 330 }}>
        {list.map((i) => (
          <div key={i.id} className="group card rounded-xl pl-3 pr-1.5 py-2 flex items-start gap-1">
            <button className="flex-1 min-w-0 text-left" aria-label={`Copiar de nuevo: ${i.text.slice(0, 40)}`} onClick={() => onCopy(i)}>
              <pre className="m-0 text-[12.5px] whitespace-pre-wrap break-words" style={{ fontFamily: "ui-monospace, Menlo, monospace", display: "-webkit-box", WebkitLineClamp: 3, WebkitBoxOrient: "vertical", overflow: "hidden" }}>{i.text}</pre>
              <span className="muted text-[10.5px]">{relTime(i.at, now)} · {i.text.length} caracteres</span>
            </button>
            <button className="icon-btn" style={{ width: 24, height: 24, color: i.pin ? "var(--accent-text)" : undefined }} aria-label={i.pin ? "Quitar fijado" : "Fijar"} aria-pressed={i.pin} onClick={() => onPin(i.id)}><Pin size={13} fill={i.pin ? "currentColor" : "none"} /></button>
            <button className="icon-btn opacity-0 group-hover:opacity-100 focus:opacity-100" style={{ width: 24, height: 24 }} aria-label="Eliminar del historial" onClick={() => onRemove(i.id)}><X size={13} /></button>
          </div>
        ))}
        {!list.length && <div className="flex flex-col items-center gap-2 py-8 muted"><ClipboardList size={26} /><p className="text-[12.5px] text-center">{q ? "Sin resultados." : "Copia texto (Ctrl+C) y aparecerá aquí."}</p></div>}
      </div>
    </div>
  );
}
