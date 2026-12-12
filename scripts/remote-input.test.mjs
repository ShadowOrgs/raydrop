import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import ts from 'typescript';

const source = await readFile(new URL('../src/lib/utils/remote-pointer-queue.ts', import.meta.url), 'utf8');
const compiled = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ES2022 },
}).outputText;
const { createRemotePointerQueue } = await import(`data:text/javascript;base64,${Buffer.from(compiled).toString('base64')}`);

test('focus-loss reset follows pending down; moves do not erase mouse transitions', async () => {
  const events = [];
  let finishMove;
  const enqueue = createRemotePointerQueue(() => true, assert.fail);
  const drain = enqueue(true, () => new Promise(resolve => { finishMove = resolve; }));
  void enqueue(true, async () => { events.push('obsolete move'); });
  void enqueue(true, async () => { events.push('click position'); });
  void enqueue(false, async () => { events.push('down'); });
  void enqueue(false, async () => { events.push('release all'); });
  void enqueue(true, async () => { events.push('next move'); });
  finishMove();
  await drain;
  assert.deepEqual(events, ['click position', 'down', 'release all', 'next move']);
});

test('failed injection reports an error and still runs button release', async () => {
  const errors = [];
  const events = [];
  const enqueue = createRemotePointerQueue(() => true, error => errors.push(error));
  const drain = enqueue(false, async () => { throw new Error('injection rejected'); });
  void enqueue(false, async () => { events.push('up'); });
  await drain;
  assert.equal(errors.length, 1);
  assert.deepEqual(events, ['up']);
});

test('disconnect discards queued clicks from the old session', async () => {
  let active = true;
  let finish;
  let clicks = 0;
  const enqueue = createRemotePointerQueue(() => active, assert.fail);
  const drain = enqueue(true, () => new Promise(resolve => { finish = resolve; }));
  void enqueue(false, async () => { clicks++; });
  active = false;
  finish();
  await drain;
  active = true;
  await enqueue(true, async () => {});
  assert.equal(clicks, 0);
});

test('recovery is acknowledged only after a native operation succeeds', async () => {
  const events = [];
  const enqueue = createRemotePointerQueue(() => true,
    () => events.push('failed'), () => events.push('applied'));
  await enqueue(true, async () => { throw new Error('Windows rejected movement'); });
  assert.deepEqual(events, ['failed']);
  await enqueue(true, async () => {});
  assert.deepEqual(events, ['failed', 'applied']);
});

test('a successful reset or button release cannot hide a pointer failure', async () => {
  const events = [];
  const enqueue = createRemotePointerQueue(() => true,
    () => events.push('failed'), () => events.push('recovered'));
  await enqueue(true, async () => { throw new Error('invalid pointer geometry'); });
  await enqueue(false, async () => {}, false); // modifier/button reset
  await enqueue(false, async () => {}, false); // button up
  assert.deepEqual(events, ['failed']);
  await enqueue(true, async () => {});
  assert.deepEqual(events, ['failed', 'recovered']);
});
