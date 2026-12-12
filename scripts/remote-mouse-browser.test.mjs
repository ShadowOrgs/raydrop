import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import ts from 'typescript';
import { createRequire } from 'node:module';
const requireBrowser = createRequire(new URL('./browser-input-tests/package.json', import.meta.url));
const { chromium } = requireBrowser('playwright');

const source = await readFile(new URL('../src/lib/utils/remote-mouse-events.ts', import.meta.url), 'utf8');
const compiled = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ES2022 },
}).outputText;
const moduleUrl = `data:text/javascript;base64,${Buffer.from(compiled).toString('base64')}`;
let browser;
before(async () => { browser = await chromium.launch({ channel: 'msedge', headless: true }); });
after(async () => { await browser?.close(); });

async function fixture() {
  const page = await browser.newPage();
  await page.setContent('<div id="surface" style="position:absolute;left:20px;top:20px;width:200px;height:200px;touch-action:none;background:#ccc"></div>');
  await page.evaluate(async url => {
    const { installRemoteMouseEvents } = await import(url);
    const surface = document.getElementById('surface');
    window.messages = [];
    surface.addEventListener('pointerdown', e => { window.pointerId = e.pointerId; });
    window.controller = installRemoteMouseEvents(surface, {
      allow: () => true,
      down: e => window.messages.push(`down:${e.button}`),
      up: e => window.messages.push(`up:${e.button}`),
      cancel: () => window.messages.push('reset'),
    });
  }, moduleUrl);
  await page.mouse.move(100, 100);
  return page;
}

test('a normal captured click delivers down/up without resetting input', async () => {
  const page = await fixture();
  try {
    await page.mouse.down();
    await page.mouse.up();
    assert.deepEqual(await page.evaluate(() => window.messages), ['down:0', 'up:0']);
  } finally { await page.close(); }
});

test('release outside the video is delivered exactly once', async () => {
  const page = await fixture();
  try {
    await page.mouse.down();
    await page.mouse.move(500, 300);
    await page.mouse.up();
    assert.deepEqual(await page.evaluate(() => window.messages), ['down:0', 'up:0']);
  } finally { await page.close(); }
});

test('chorded mouse buttons retain separate release events', async () => {
  const page = await fixture();
  try {
    await page.mouse.down({ button: 'left' });
    await page.mouse.down({ button: 'right' });
    await page.mouse.up({ button: 'left' });
    await page.mouse.up({ button: 'right' });
    assert.deepEqual(await page.evaluate(() => window.messages), ['down:0', 'down:2', 'up:0', 'up:2']);
  } finally { await page.close(); }
});

test('unexpected capture loss resets the held button once', async () => {
  const page = await fixture();
  try {
    await page.mouse.down();
    await page.mouse.move(105, 105); // commit pending capture before releasing it
    await page.evaluate(() => document.getElementById('surface').releasePointerCapture(window.pointerId));
    await page.mouse.move(120, 120);
    await page.mouse.up();
    assert.deepEqual(await page.evaluate(() => window.messages), ['down:0', 'reset']);
  } finally { await page.close(); }
});
