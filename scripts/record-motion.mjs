import fs from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';

const [base, output, modulePath, executablePath] = process.argv.slice(2);
const report = { recordedAt: new Date().toISOString(), events: [], errors: [],
  note: 'Referencia de movimiento headless; no mide FPS ni latencia del escritorio real.' };
let browser, context, page;
try {
  const require = createRequire(modulePath);
  // Usar FFmpeg local en este proceso; no alterar node_modules ni instalar binarios.
  const registryPath = path.resolve(path.dirname(modulePath), '../playwright-core/lib/server/registry/index.js');
  const { registry } = require(registryPath);
  registry.findExecutable('ffmpeg').executablePathOrDie = () => process.env.CAIRN_FFMPEG_PATH;
  const { chromium } = await import(pathToFileURL(modulePath).href);
  browser = await chromium.launch({ executablePath });
  report.browser = browser.version();
  context = await browser.newContext({ viewport: { width: 1920, height: 1080 },
    deviceScaleFactor: 1, locale: 'es-CO', timezoneId: 'America/Bogota',
    reducedMotion: 'no-preference', recordVideo: { dir: output, size: { width: 1920, height: 1080 } } });
  page = await context.newPage();
  page.on('pageerror', error => report.errors.push(String(error)));
  const started = Date.now();
  const mark = name => { console.log('Grabando:', name); report.events.push({ name, elapsedMs: Date.now() - started }); };
  async function scene(boot) {
    await page.goto(`${base}?boot=${encodeURIComponent(JSON.stringify(boot))}`, { waitUntil: 'load' });
    await page.locator('.cairn-root').waitFor();
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(1200);
  }
  mark('apariencia: selector de tema y dock');
  await scene({ screen: 'setup', step: 2, prefs: { mode: 'dark' } });
  for (const label of ['Claro', 'Oscuro']) {
    await page.getByRole('radio', { name: label, exact: true }).click();
    await page.waitForTimeout(900);
  }
  for (const label of ['Barra completa', 'Dock lateral', 'Dock flotante']) {
    await page.getByRole('radio', { name: label, exact: true }).click();
    await page.waitForTimeout(900);
  }
  mark('privacidad: interruptor');
  await scene({ screen: 'setup', step: 6, prefs: { mode: 'dark' } });
  const toggle = page.getByRole('switch').first();
  await toggle.click();
  await page.waitForTimeout(800);
  await toggle.click();
  await page.waitForTimeout(800);
  mark('escritorio: magnificación del dock');
  await scene({ screen: 'desktop', prefs: { mode: 'dark' } });
  const dock = page.locator('[data-dock-id]');
  for (let i = 0; i < await dock.count(); i++) {
    await dock.nth(i).hover();
    await page.waitForTimeout(180);
  }
  await page.mouse.move(1800, 800);
  mark('paneles: apertura y cierre');
  for (const selector of ['#btn-centro', '#btn-espacios', '#btn-notif', '#btn-portapapeles']) {
    await page.locator(selector).click();
    await page.waitForTimeout(1000);
    await page.mouse.click(1800, 800);
    await page.waitForTimeout(600);
  }
  mark('isla: expansión y contracción');
  await page.locator('#btn-reloj').hover();
  await page.waitForTimeout(1800);
  await page.mouse.move(1800, 800);
  await page.waitForTimeout(1600);
  mark('ventana: apertura, maximizar, restaurar y cerrar');
  await page.locator('[data-dock-id="archivos"]').click();
  await page.waitForTimeout(1100);
  await page.getByRole('button', { name: 'Maximizar Archivos', exact: true }).click();
  await page.waitForTimeout(1000);
  await page.getByRole('button', { name: 'Restaurar Archivos', exact: true }).click();
  await page.waitForTimeout(1000);
  await page.getByRole('button', { name: 'Cerrar Archivos', exact: true }).click();
  await page.waitForTimeout(1000);
  mark('ventana de bienvenida: arrastre y snap al borde izquierdo');
  const header = page.getByRole('dialog', { name: 'Bienvenida', exact: true }).locator('header');
  const bounds = await header.boundingBox();
  if (!bounds) throw new Error('No se encontró la barra de título de Bienvenida');
  await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
  await page.mouse.down();
  await page.mouse.move(2, 300, { steps: 24 });
  await page.waitForTimeout(500);
  await page.mouse.up();
  await page.waitForTimeout(1200);
  await page.getByRole('button', { name: 'Cerrar Bienvenida', exact: true }).click();
  await page.waitForTimeout(1200);
  report.renderer = await page.evaluate(() => {
    const gl = document.createElement('canvas').getContext('webgl');
    const ext = gl?.getExtension('WEBGL_debug_renderer_info');
    return ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : 'unavailable';
  });
  await context.close();
  context = undefined;
  await page.video().saveAs(path.join(output, 'cairn-motion.webm'));
  // El vídeo temporal ya fue copiado al nombre estable.
  await page.video().delete();
  report.completed = report.errors.length === 0;
  if (!report.completed) process.exitCode = 1;
} catch (error) {
  report.completed = false;
  report.errors.push(String(error));
  console.error(String(error));
  process.exitCode = 1;
} finally {
  if (context) await context.close().catch(() => {});
  if (browser) await browser.close();
  await fs.writeFile(path.join(output, 'motion-report.json'), JSON.stringify(report, null, 2) + '\n');
}
