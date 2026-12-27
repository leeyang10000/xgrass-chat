import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const M = require('./messages.js');

const tokens = (text) => (text.match(/\{[a-z]+\}/g) || []).sort().join(',');

test('zh and en define the same keys and every string is non-empty', () => {
  assert.deepEqual(Object.keys(M.zh).sort(), Object.keys(M.en).sort());
  for (const lang of ['zh', 'en']) {
    for (const [key, value] of Object.entries(M[lang])) {
      assert.equal(typeof value, 'string', lang + '.' + key);
      assert.ok(value.trim().length > 0, lang + '.' + key);
    }
  }
});

test('placeholders match between locales', () => {
  for (const key of Object.keys(M.zh)) {
    assert.equal(tokens(M.zh[key]), tokens(M.en[key]), key);
  }
});

test('the shared-session warning and unknown exit code copy are present', () => {
  assert.ok(M.zh.sharedNote.includes('共享：输入与输出对 worker 可见'));
  assert.ok(M.zh.exitUnknown.includes('未知'));
  assert.ok(M.en.exitUnknown.includes('unknown'));
});

test('every key used by app.js and index.html exists in both locales', () => {
  const app = readFileSync(new URL('./app.js', import.meta.url), 'utf8');
  const html = readFileSync(new URL('./index.html', import.meta.url), 'utf8');
  const used = new Set();
  for (const m of app.matchAll(/\bt\('([A-Za-z]+)'/g)) used.add(m[1]);
  for (const m of html.matchAll(/data-i18n(?:-label|-aria)?='([A-Za-z]+)'/g)) used.add(m[1]);
  assert.ok(used.size > 20, 'found ' + used.size + ' keys');
  for (const key of used) {
    assert.ok(key in M.zh, 'zh missing ' + key);
    assert.ok(key in M.en, 'en missing ' + key);
  }
});

test('index.html loads messages.js and the logic modules before app.js', () => {
  const html = readFileSync(new URL('./index.html', import.meta.url), 'utf8');
  const app = html.indexOf('src="app.js"');
  for (const file of ['messages.js', 'activity.js', 'interaction.js']) {
    const at = html.indexOf('src="' + file + '"');
    assert.ok(at !== -1 && at < app, file);
  }
});
