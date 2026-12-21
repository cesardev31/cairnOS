const search = document.querySelector('#filter');
search.addEventListener('input', () => {
  let count = 0;
  const query = search.value.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
  document.querySelectorAll('.commands article').forEach(card => {
    card.hidden = !card.textContent.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().includes(query);
    if (!card.hidden) count++;
  });
  document.querySelector('#empty').hidden = count > 0;
});
// Si la API no responde, los enlaces HTML conservan la descarga publicada.
fetch('https://api.github.com/repos/cesardev31/cairnOS/releases/tags/usb-live')
  .then(r => { if (!r.ok) throw new Error('release'); return r.json(); })
  .then(release => {
    const asset = release.assets.find(a => a.name === 'cairnos.iso') || release.assets.find(a => a.name === 'cairnos-usb.img.xz');
    if (!asset) return;
    const iso = asset.name.endsWith('.iso');
    document.querySelector('#format').textContent = iso ? 'ISO live de CairnOS' : 'Imagen USB';
    document.querySelector('#download').textContent = iso ? 'Descargar ISO ↓' : 'Descargar imagen USB ↓';
    document.querySelector('#download').href = asset.browser_download_url;
    document.querySelector('#release-info').textContent = `${asset.name} · ${(asset.size / 1024 ** 2).toFixed(0)} MiB`;
    const sum = release.assets.find(a => a.name === asset.name + '.sha256');
    document.querySelector('#checksum').hidden = !sum;
    if (sum) document.querySelector('#checksum').href = sum.browser_download_url;
    document.querySelector('#format-note').textContent = iso ? 'ISO híbrida para Ventoy, Rufus y herramientas de grabación USB.' : 'Archivo comprimido .img.xz: descomprímelo antes de grabarlo si tu herramienta lo necesita. No es una ISO para copiar a Ventoy.';
  }).catch(() => {});
