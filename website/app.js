const search = document.querySelector('#filter');
search.addEventListener('input', () => {
  let count = 0;
  const query = search.value.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
  document.querySelectorAll('.commands article').forEach(card => {
    card.hidden = !(card.querySelector('code').textContent + ' ' + card.querySelector('p').textContent).normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().includes(query);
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
    document.querySelector('#format-note').textContent = iso ? 'ISO híbrida para USB. Prelanzamiento: esta compilación aún no tiene una prueba de arranque; consulta las notas de la release.' : 'Archivo comprimido .img.xz: descomprímelo antes de grabarlo si tu herramienta lo necesita. No es una ISO para copiar a Ventoy.';
  }).catch(() => {});

// El contenido sigue visible sin JavaScript o sin IntersectionObserver.
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
if (!reducedMotion.matches) {
  document.querySelectorAll('.hero > :not(.note)').forEach(el => el.classList.add('reveal'));
  if ('IntersectionObserver' in window) {
    const observer = new IntersectionObserver(entries => {
      entries.forEach(entry => {
        if (!entry.isIntersecting) return;
        entry.target.classList.add('reveal');
        observer.unobserve(entry.target);
      });
    }, { threshold: 0.12 });
    document.querySelectorAll('.showcase, .features article, .download > *, #comandos > h2').forEach(el => observer.observe(el));
  }
}
const copyStatus = document.createElement('p');
copyStatus.className = 'copy-status';
copyStatus.setAttribute('role', 'status');
search.after(copyStatus);
document.querySelectorAll('.commands article').forEach(card => {
  const code = card.querySelector('code');
  const heading = document.createElement('div');
  heading.className = 'command-heading';
  code.before(heading);
  heading.append(code);
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'copy-command';
  button.textContent = 'Copiar';
  button.setAttribute('aria-label', `Copiar ${code.textContent}`);
  heading.append(button);
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      copyStatus.textContent = `Copiado: ${code.textContent}`;
    } catch {
      copyStatus.textContent = 'No se pudo copiar. Selecciona el comando para copiarlo manualmente.';
    }
  });
});

const photoDialog = document.querySelector('.photo-dialog');
if (photoDialog && typeof photoDialog.showModal === 'function') {
  let photoTrigger;
  document.querySelectorAll('.photo').forEach(button => {
    button.addEventListener('click', () => {
      photoTrigger = button;
      const original = button.querySelector('img');
      const enlarged = photoDialog.querySelector('img');
      enlarged.src = original.src;
      enlarged.alt = original.alt;
      photoDialog.querySelector('p').textContent = original.alt;
      photoDialog.showModal();
    });
  });
  photoDialog.addEventListener('close', () => photoTrigger?.focus());
}
