// Identidad provisional de Cairn OS: tres losas apiladas que forman una montaña, con la luz en la cima.
export const BRAND = { night: "#14163f", indigo: "#5457d6", lavender: "#b8bcff", mist: "#f4eefc", sun: "#ffb877" };

const defs = (i) => `
<linearGradient id="${i}a" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#9aa0ff"/><stop offset="1" stop-color="#4a43df"/></linearGradient>
<linearGradient id="${i}b" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#b4b9ff"/><stop offset="1" stop-color="#5f58ec"/></linearGradient>
<linearGradient id="${i}c" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#d2d4ff"/><stop offset="1" stop-color="#8a85f6"/></linearGradient>
<linearGradient id="${i}h" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".8"/><stop offset=".55" stop-color="#fff" stop-opacity="0"/></linearGradient>
<linearGradient id="${i}s" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ffe2b8"/><stop offset="1" stop-color="#ff9a55"/></linearGradient>`;

const slab = (i, g, pts, shade, warm, dx = 0) => {
  const f = `fill="url(#${i}${g})" stroke="url(#${i}${g})" stroke-width="2.4" stroke-linejoin="round"`;
  return `<g transform="translate(${dx} 0)"><polygon points="${pts}" ${f}/><polygon points="${shade}" fill="${warm ? `url(#${i}s)` : "#0b0d33"}"${warm ? "" : ' opacity=".18"'}/><polygon points="${pts}" fill="none" stroke="url(#${i}h)" stroke-width="1" stroke-linejoin="round"/></g>`;
};

// Un cairn que es también una montaña: tres losas angulosas apiladas, la cima recibe la luz.
const stones = (i) =>
  slab(i, "a", "10.8,45.5 52.5,44 59.5,57 4.5,57", "32,44.75 52.5,44 59.5,57 32,57") +
  slab(i, "b", "20.7,27 42.5,25.5 49.8,39 13.4,40.5", "32,26.2 42.5,25.5 49.8,39 32,39.75", false, -1.8) +
  slab(i, "c", "32,7 39.8,20.5 23.4,22", "32,7 39.8,20.5 32,21.25", true, 2.2);

const NS = 'xmlns="http://www.w3.org/2000/svg"';

export const markSvg = (id = "cm", size = 64) =>
  `<svg ${NS} viewBox="0 0 64 64" width="${size}" height="${size}" role="img" aria-label="Cairn"><defs>${defs(id)}</defs>${stones(id)}</svg>`;

export const iconSvg = (id = "ci", size = 96) =>
  `<svg ${NS} viewBox="0 0 96 96" width="${size}" height="${size}" role="img" aria-label="Cairn"><defs>${defs(id)}
<linearGradient id="${id}g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#3b40ad"/><stop offset=".55" stop-color="#232662"/><stop offset="1" stop-color="#14163f"/></linearGradient>
<radialGradient id="${id}r" cx=".25" cy=".12" r=".9"><stop offset="0" stop-color="#fff" stop-opacity=".32"/><stop offset=".6" stop-color="#fff" stop-opacity="0"/></radialGradient>
<linearGradient id="${id}e" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".55"/><stop offset=".5" stop-color="#fff" stop-opacity=".05"/><stop offset="1" stop-color="#fff" stop-opacity=".18"/></linearGradient>
<clipPath id="${id}k"><rect width="96" height="96" rx="21.5"/></clipPath></defs>
<rect width="96" height="96" rx="21.5" fill="url(#${id}g)"/>
<g clip-path="url(#${id}k)"><rect width="96" height="96" fill="url(#${id}r)"/></g>
<g transform="translate(18.5 18.5) scale(.92)">${stones(id)}</g>
<rect x=".75" y=".75" width="94.5" height="94.5" rx="20.8" fill="none" stroke="url(#${id}e)" stroke-width="1.5"/></svg>`;
