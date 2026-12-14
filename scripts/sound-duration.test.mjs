import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import ts from 'typescript';

const source = await readFile(new URL('../src/lib/utils/sound-duration.ts', import.meta.url), 'utf8');
const compiled = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ES2022 },
}).outputText;
const { measureSoundDuration, formatSoundDuration } = await import(`data:text/javascript;base64,${Buffer.from(compiled).toString('base64')}`);

class Media extends EventTarget {
  duration = NaN;
  src = '';
  paused = false;
  pause() { this.paused = true; }
  load() {}
  removeAttribute(name) { if (name === 'src') this.src = ''; }
}

test('long songs retain their full duration and encoded local URLs', async () => {
  const audio = new Media();
  const url = 'http://asset.localhost/C%3A/Music/Sebening%20Embun%20-%20Batumadu.mp3';
  const pending = measureSoundDuration(url, undefined, () => audio);
  assert.equal(audio.src, url);
  audio.duration = 240;
  audio.dispatchEvent(new Event('loadedmetadata'));
  assert.equal(await pending, 240);
  assert.equal(formatSoundDuration(240), '4:00');
  assert.equal(formatSoundDuration(199.36), '3:19');
  assert.equal(audio.src, '');
});

test('unknown or failed metadata does not invent a two-second duration', async () => {
  for (const duration of [undefined, 0, NaN, Infinity, -1]) {
    assert.equal(formatSoundDuration(duration), '--:--');
  }
  const audio = new Media();
  const pending = measureSoundDuration('song.mp3', undefined, () => audio);
  audio.dispatchEvent(new Event('error'));
  assert.equal(await pending, undefined);
  assert.equal(audio.src, '');
});

test('late finite metadata is accepted and leaving the view cancels probes', async () => {
  const audio = new Media();
  const controller = new AbortController();
  const pending = measureSoundDuration('song.mp3', controller.signal, () => audio);
  audio.duration = Infinity;
  audio.dispatchEvent(new Event('loadedmetadata'));
  audio.duration = 240;
  audio.dispatchEvent(new Event('durationchange'));
  assert.equal(await pending, 240);
  const cancelled = measureSoundDuration('other.mp3', controller.signal, () => audio);
  controller.abort();
  assert.equal(await cancelled, undefined);
  assert.equal(audio.src, '');
});
