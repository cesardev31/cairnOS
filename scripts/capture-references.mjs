import fs from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const [base, output, modulePath] = process.argv.slice(2);
const { chromium } = await import(pathToFileURL(modulePath).href);
const browser = await chromium.launch({ executablePath: process.env.CAIRN_CHROMIUM_PATH || undefined });
const report = { browser: browser.version(), capturedAt: new Date().toISOString(),
  fixedDate: '2026-12-13T15:00:00-05:00', screenshots: [], errors: [],
  videoEnabled: !process.env.CAIRN_SKIP_VIDEO,
  note: 'Capturas y vídeo headless: no acreditan rendimiento de la GPU del host.' };
const context = await browser.newContext({ viewport: { width: 1920, height: 1080 },
  deviceScaleFactor: 1, locale: 'es-CO', timezoneId: 'America/Bogota',
  ...(process.env.CAIRN_SKIP_VIDEO ? {} : { recordVideo:
    { dir: path.join(output, 'videos'), size: { width: 1920, height: 1080 } } }) });
const page = await context.newPage();
page.on('pageerror', error => report.errors.push(String(error)));
await page.addInitScript(() => {
  const RealDate = Date;
  const fixed = new RealDate('2026-12-13T15:00:00-05:00').getTime();
  window.Date = class extends RealDate {
    constructor(...args) { super(...(args.length ? args : [fixed])); }
    static now() { return fixed; }
  };
});
async function scene(name, boot, viewport = { width: 1920, height: 1080 }, reducedMotion = 'no-preference') {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion });
  await page.goto(`${base}/?boot=${encodeURIComponent(JSON.stringify(boot))}`, { waitUntil: 'networkidle' });
  await page.locator('.cairn-root').waitFor();
  await page.evaluate(async () => {
    await document.fonts.load('600 16px "Bricolage Grotesque"');
    await document.fonts.load('400 14px "Onest"');
    await document.fonts.ready;
    if (!document.fonts.check('600 16px "Bricolage Grotesque"') || !document.fonts.check('400 14px "Onest"'))
      throw new Error('No se cargaron las fuentes de referencia');
  });
  await page.waitForTimeout(1200);
  await shot(name);
}
async function shot(name) {
  await page.screenshot({ path: path.join(output, `${name}.png`) });
  report.screenshots.push(name);
}
try {
  for (const mode of ['dark', 'light']) {
    for (let step = 0; step <= 7; step++)
      await scene(`setup-${mode}-${step}`, { screen: 'setup', step, prefs: { mode } });
    for (const dock of ['flotante', 'barra', 'lateral'])
      await scene(`desktop-${mode}-${dock}`, { screen: 'desktop', prefs: { mode, dock } });
  }
  await scene('desktop-small', { screen: 'desktop', prefs: { mode: 'dark' } }, { width: 1366, height: 768 });
  await scene('desktop-reduced-motion', { screen: 'desktop', prefs: { mode: 'dark' } }, undefined, 'reduce');
  await scene('desktop-interactions', { screen: 'desktop', prefs: { mode: 'dark' } });
  for (const [name, selector] of [['launcher', '#btn-buscar'], ['control-center', '#btn-centro'],
    ['spaces', '#btn-espacios'], ['notifications', '#btn-notif'],
    ['clipboard', '#btn-portapapeles'], ['island-open', '#btn-reloj']]) {
    await page.locator(selector).click();
    await page.waitForTimeout(1000);
    await shot(name);
    await page.mouse.click(1800, 800);
    await page.waitForTimeout(500);
  }
  await page.keyboard.press('Tab');
  await shot('keyboard-focus');
  for (const id of ['archivos', 'ajustes']) {
    await scene(`before-${id}`, { screen: 'desktop', prefs: { mode: 'dark' } });
    await page.locator(`[data-dock-id="${id}"]`).click();
    await page.waitForTimeout(1200);
    await shot(`app-${id}`);
  }
  report.renderer = await page.evaluate(() => {
    const gl = document.createElement('canvas').getContext('webgl');
    const ext = gl?.getExtension('WEBGL_debug_renderer_info');
    return ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : 'unavailable';
  });
} catch (error) {
  report.errors.push(String(error));
  process.exitCode = 1;
} finally {
  await context.close();
  await browser.close();
  await fs.writeFile(path.join(output, 'capture-report.json'), JSON.stringify(report, null, 2) + '\n');
}
