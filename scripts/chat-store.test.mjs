import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { runInNewContext } from 'node:vm';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { get } from 'svelte/store';
import ts from 'typescript';

const require = createRequire(import.meta.url);
const source = await readFile(new URL('../src/lib/stores/chat.ts', import.meta.url), 'utf8');
const compiled = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;

function loadStore() {
  const exports = {};
  runInNewContext(compiled, {
    exports, console, setTimeout,
    require(name) {
      if (name === 'svelte/store') return require(name);
      if (name === '../utils/tauri-ipc') return {
        raydropApi: {
          updateTrayBadge: async () => {},
          markChatMessagesRead: async () => {},
          getChatMessages: async () => [message('history')],
        },
      };
      if (name === './presence') return { playAppSound() {} };
      throw new Error(`Unexpected import: ${name}`);
    },
  }, { filename: 'chat-store.js' });
  return exports;
}

function message(id, peer = 'alice') {
  return { id, peer_device_id: peer, direction: 'incoming', content: 'hello',
    msg_type: 'text', is_read: false, created_at: 1 };
}

test('open room receives new messages through its existing subscription', async () => {
  const store = loadStore();
  await store.loadChatHistory('alice');
  let renderedIds = [];
  const unsubscribe = store.chatStore.subscribe(rooms => {
    renderedIds = (rooms.alice || []).map(msg => msg.id);
  });
  try {
    assert.equal(store.handleIncomingChatMessage(message('live-1')), true);
    assert.equal(renderedIds.join(','), 'history,live-1');
    assert.equal(store.handleIncomingChatMessage(message('live-2')), true);
    assert.equal(renderedIds.join(','), 'history,live-1,live-2');
    assert.equal(get(store.unreadCounts).alice, 2);
  } finally { unsubscribe(); }
});

test('duplicate delivery stays silent and does not reset read state', async () => {
  const store = loadStore();
  let notificationCandidates = 0;
  const receive = msg => { if (store.handleIncomingChatMessage(msg)) notificationCandidates++; };
  receive(message('one'));
  await store.markChatRead('alice');
  for (let i = 0; i < 8; i++) receive(message('one'));
  assert.equal(notificationCandidates, 1);
  assert.equal(get(store.chatStore).alice.length, 1);
  assert.equal(get(store.chatStore).alice[0].is_read, true);
  assert.equal(get(store.unreadCounts).alice, undefined);
  receive(message('two'));
  assert.equal(notificationCandidates, 2);
  assert.equal(get(store.unreadCounts).alice, 1);
});

test('messages for another room do not replace the open room', () => {
  const store = loadStore();
  store.handleIncomingChatMessage(message('alice-1'));
  store.handleIncomingChatMessage(message('bob-1', 'bob'));
  assert.equal(get(store.chatStore).alice[0].id, 'alice-1');
  assert.equal(get(store.chatStore).bob[0].id, 'bob-1');
});
