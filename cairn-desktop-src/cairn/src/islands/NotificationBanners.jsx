import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { X } from "lucide-react";
import { AppGlyph, relTime } from "./shared.jsx";

function Banner({ n, app, onClose, onOpen }) {
  const [hov, setHov] = useState(false);
  const left = useRef(5500), last = useRef(Date.now());
  useEffect(() => {
    if (hov) return;
    last.current = Date.now();
    const t = setTimeout(onClose, left.current);
    return () => { left.current -= Date.now() - last.current; clearTimeout(t); };
  }, [hov]);
  return (
    <motion.div layout role="alert" className="group glass pointer-events-auto relative rounded-[22px] pl-3.5 pr-3 py-3 flex gap-3 cursor-default" style={{ boxShadow: "0 18px 40px -16px rgba(0,0,0,.5), inset 0 0 0 1px var(--edge)" }}
      initial={{ x: 420, opacity: 0, scale: 0.96 }} animate={{ x: 0, opacity: 1, scale: 1 }} exit={{ x: 440, opacity: 0, transition: { duration: 0.22 } }} transition={{ type: "spring", stiffness: 380, damping: 34 }}
      drag="x" dragConstraints={{ left: 0, right: 0 }} dragElastic={{ left: 0.05, right: 0.9 }} onDragEnd={(_, i) => { if (i.offset.x > 80 || i.velocity.x > 500) onClose(); }}
      onPointerEnter={() => setHov(true)} onPointerLeave={() => setHov(false)}>
      <button aria-label="Cerrar aviso" onClick={onClose} className="absolute -top-1.5 -left-1.5 w-[22px] h-[22px] rounded-full grid place-items-center opacity-0 group-hover:opacity-100 focus:opacity-100 transition-opacity" style={{ background: "var(--pop)", boxShadow: "0 0 0 1px var(--line-strong), 0 4px 10px rgba(0,0,0,.25)" }}><X size={12} /></button>
      <button className="flex gap-3 flex-1 min-w-0 text-left" onClick={onOpen} aria-label={`${n.title}. ${n.body}`}>
        <AppGlyph app={app} className="w-10 h-10 flex-none" />
        <span className="min-w-0 flex-1"><span className="flex justify-between gap-2"><span className="text-[13.5px] font-semibold truncate">{n.title}</span><span className="muted text-[11px] flex-none num">{relTime(n.at)}</span></span>
          <span className="block text-[12.5px] leading-snug" style={{ display: "-webkit-box", WebkitLineClamp: 2, WebkitBoxOrient: "vertical", overflow: "hidden", color: "var(--muted)" }}>{n.body}</span></span>
      </button>
    </motion.div>
  );
}

/** Banners que entran desde la derecha; se descartan arrastrando, con el aspa o solos a los ~5 s. */
export default function NotificationBanners({ banners, appOf, onDismiss, onOpen, top = 52 }) {
  return (
    <div className="absolute z-[96] pointer-events-none flex flex-col gap-2" style={{ right: 12, top, width: 364 }} aria-live="polite">
      <AnimatePresence initial={false}>
        {banners.map((n) => <Banner key={n.id} n={n} app={appOf(n.app)} onClose={() => onDismiss(n.id)} onOpen={() => { onDismiss(n.id); onOpen(n); }} />)}
      </AnimatePresence>
    </div>
  );
}
