import { useCallback, useEffect, useRef, useState } from "react";

/* ── Música (simulada) ── */
export const TRACKS = [
  { t: "Amanecer en el lago", a: "Estudio Cairn", d: 204, c: ["#8f7cf5", "#f0a37a"] },
  { t: "Piedra sobre piedra", a: "Estudio Cairn", d: 187, c: ["#2bb3a3", "#5b8df5"] },
  { t: "Marea baja", a: "Orilla", d: 231, c: ["#e5565f", "#e7b043"] },
];
export function useMedia() {
  const [st, setSt] = useState({ i: 0, playing: false, pos: 0 });
  useEffect(() => {
    if (!st.playing) return;
    const t = setInterval(() => setSt((s) => (s.pos + 1 >= TRACKS[s.i].d ? { ...s, i: (s.i + 1) % TRACKS.length, pos: 0 } : { ...s, pos: s.pos + 1 })), 1000);
    return () => clearInterval(t);
  }, [st.playing]);
  return {
    ...st, track: TRACKS[st.i],
    toggle: () => setSt((s) => ({ ...s, playing: !s.playing })),
    next: () => setSt((s) => ({ ...s, i: (s.i + 1) % TRACKS.length, pos: 0 })),
    prev: () => setSt((s) => (s.pos > 4 ? { ...s, pos: 0 } : { ...s, i: (s.i + TRACKS.length - 1) % TRACKS.length, pos: 0 })),
    seek: (pos) => setSt((s) => ({ ...s, pos })),
  };
}

/* ── Temporizador ── */
export function useTimer(onDone) {
  const [st, setSt] = useState({ total: 0, left: 0, running: false, done: false });
  const cb = useRef(onDone); cb.current = onDone;
  useEffect(() => {
    if (!st.running) return;
    const t = setInterval(() => setSt((s) => (s.left <= 1 ? { ...s, left: 0, running: false, done: true } : { ...s, left: s.left - 1 })), 1000);
    return () => clearInterval(t);
  }, [st.running]);
  useEffect(() => { if (st.done) cb.current?.(st.total); }, [st.done]);
  return {
    ...st,
    start: (sec) => setSt({ total: sec, left: sec, running: true, done: false }),
    pause: () => setSt((s) => ({ ...s, running: false })),
    resume: () => setSt((s) => ({ ...s, running: s.left > 0, done: false })),
    reset: () => setSt({ total: 0, left: 0, running: false, done: false }),
  };
}

/* ── Escritorios virtuales ── */
export function useDesks() {
  const [desks, setDesks] = useState([{ id: "d1" }]);
  const [desk, setDesk] = useState("d1");
  const seq = useRef(1);
  const no = (id) => desks.findIndex((d) => d.id === id) + 1;
  const add = () => { const id = `d${++seq.current}`; setDesks((d) => [...d, { id }]); setDesk(id); return id; };
  const remove = (id) => {
    if (desks.length < 2) return null;
    const i = desks.findIndex((d) => d.id === id), fallback = desks[i > 0 ? i - 1 : 1].id;
    setDesks((d) => d.filter((x) => x.id !== id));
    if (desk === id) setDesk(fallback);
    return fallback;
  };
  const step = (dir) => { const i = desks.findIndex((d) => d.id === desk), n = desks[(i + dir + desks.length) % desks.length]; setDesk(n.id); return n.id; };
  return { desks, desk, setDesk, add, remove, step, no };
}

/* ── Notificaciones ── */
const seedNotifs = () => {
  const t = Date.now();
  return [
    { id: "n1", app: "archivos", title: "Copia completada", body: "Se copiaron 3 archivos a Documentos.", at: t - 12 * 60e3 },
    { id: "n2", app: "terminal", title: "Compilación terminada", body: "tarn build finalizó sin errores (mensaje de ejemplo).", at: t - 47 * 60e3 },
    { id: "n3", app: "notas", title: "Recordatorio", body: "Revisar las ideas para Cairn.", at: t - 3 * 3600e3 },
  ];
};
export function useNotifications() {
  const [items, setItems] = useState(seedNotifs);
  const [banners, setBanners] = useState([]);
  const [dnd, setDnd] = useState(false);
  const dndRef = useRef(dnd); dndRef.current = dnd;
  const push = useCallback((n) => {
    const id = `n${Date.now()}${Math.random().toString(36).slice(2, 5)}`;
    const item = { id, at: Date.now(), app: "sistema", ...n };
    setItems((l) => [item, ...l]);
    if (!dndRef.current) setBanners((b) => [item, ...b].slice(0, 3));
    return id;
  }, []);
  const dismissBanner = useCallback((id) => setBanners((b) => b.filter((x) => x.id !== id)), []);
  const dismiss = useCallback((id) => { setItems((l) => l.filter((x) => x.id !== id)); setBanners((b) => b.filter((x) => x.id !== id)); }, []);
  const clearApp = useCallback((app) => setItems((l) => l.filter((x) => x.app !== app)), []);
  const clearAll = useCallback(() => { setItems([]); setBanners([]); }, []);
  return { items, banners, dnd, setDnd, push, dismiss, dismissBanner, clearApp, clearAll };
}

/* ── Portapapeles ── */
const selectedText = () => {
  const el = document.activeElement;
  if (el && (el.tagName === "TEXTAREA" || (el.tagName === "INPUT" && /^(text|search|url|tel|email|)$/.test(el.type)))) {
    try { return el.value.slice(el.selectionStart, el.selectionEnd); } catch { return ""; }
  }
  return window.getSelection?.().toString() ?? "";
};
export function useClipboard(onCopy) {
  const [items, setItems] = useState(() => [
    { id: "c1", text: "cairn.example", at: Date.now() - 8 * 60e3, pin: false },
    { id: "c2", text: "fn main() {\n  send(ipc, \"hola\")\n}", at: Date.now() - 25 * 60e3, pin: true },
  ]);
  const cb = useRef(onCopy); cb.current = onCopy;
  const add = useCallback((text, silent) => {
    const t = text.slice(0, 2000);
    if (!t.trim()) return;
    setItems((l) => { const prev = l.find((x) => x.text === t); return [{ id: prev?.id ?? `c${Date.now()}`, text: t, at: Date.now(), pin: prev?.pin ?? false }, ...l.filter((x) => x.text !== t)].slice(0, 40); });
    if (!silent) cb.current?.(t);
  }, []);
  useEffect(() => {
    const h = () => setTimeout(() => { const t = selectedText(); if (t) add(t); }, 0);
    document.addEventListener("copy", h); document.addEventListener("cut", h);
    return () => { document.removeEventListener("copy", h); document.removeEventListener("cut", h); };
  }, [add]);
  const copy = useCallback((item) => { try { navigator.clipboard?.writeText(item.text).catch(() => {}); } catch { /* sin permiso */ } add(item.text, true); }, [add]);
  return {
    items, add, copy,
    remove: (id) => setItems((l) => l.filter((x) => x.id !== id)),
    pin: (id) => setItems((l) => l.map((x) => (x.id === id ? { ...x, pin: !x.pin } : x))),
    clear: () => setItems((l) => l.filter((x) => x.pin)),
  };
}

/** Ejecuta fn cuando cambian las dependencias, ignorando el primer render. */
export function useOnChange(fn, deps) {
  const first = useRef(true);
  useEffect(() => { if (first.current) { first.current = false; return; } fn(); }, deps); // eslint-disable-line react-hooks/exhaustive-deps
}
