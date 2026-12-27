import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const I = require('./interaction.js');
const key = (k, extra) =>
  Object.assign({ key: k, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false }, extra || {});

test('matchShortcut intercepts only the listed combinations (Ctrl on non-mac)', () => {
  assert.equal(I.matchShortcut(key('k', { ctrlKey: true }), false), 'palette');
  assert.equal(I.matchShortcut(key('K', { ctrlKey: true }), false), 'palette');
  assert.equal(I.matchShortcut(key('f', { ctrlKey: true }), false), 'find');
  assert.equal(I.matchShortcut(key('T', { ctrlKey: true, shiftKey: true }), false), 'newSession');
  assert.equal(I.matchShortcut(key('+', { ctrlKey: true, shiftKey: true }), false), 'fontUp');
  assert.equal(I.matchShortcut(key('=', { ctrlKey: true }), false), 'fontUp');
  assert.equal(I.matchShortcut(key('-', { ctrlKey: true }), false), 'fontDown');
  assert.equal(I.matchShortcut(key('0', { ctrlKey: true }), false), 'fontReset');
  assert.equal(I.matchShortcut(key('Tab', { ctrlKey: true }), false), 'nextSession');
  assert.equal(I.matchShortcut(key('Tab', { ctrlKey: true, shiftKey: true }), false), 'prevSession');
});

test('shell control keys and unlisted combinations are never intercepted', () => {
  for (const k of ['c', 'd', 'r', 'w', 'l', 'u', 'a', 'e', 'z', 't', 'n', 'b', 'p']) {
    assert.equal(I.matchShortcut(key(k, { ctrlKey: true }), false), null, 'ctrl+' + k);
  }
  assert.equal(I.matchShortcut(key('k'), false), null);
  assert.equal(I.matchShortcut(key('Enter'), false), null);
  assert.equal(I.matchShortcut(key('Escape'), false), null);
  assert.equal(I.matchShortcut(key('k', { ctrlKey: true, altKey: true }), false), null);
  assert.equal(I.matchShortcut(key('k', { ctrlKey: true, metaKey: true }), false), null);
  assert.equal(I.matchShortcut(key('K', { ctrlKey: true, shiftKey: true }), false), null);
  assert.equal(I.matchShortcut(key('F', { ctrlKey: true, shiftKey: true }), false), null);
  assert.equal(I.matchShortcut(null, false), null);
  assert.equal(I.matchShortcut({}, false), null);
});

test('on macOS the modifier is Cmd so Ctrl+K and Ctrl+F stay readline keys', () => {
  assert.equal(I.matchShortcut(key('k', { metaKey: true }), true), 'palette');
  assert.equal(I.matchShortcut(key('f', { metaKey: true }), true), 'find');
  assert.equal(I.matchShortcut(key('t', { metaKey: true, shiftKey: true }), true), 'newSession');
  assert.equal(I.matchShortcut(key('-', { metaKey: true }), true), 'fontDown');
  assert.equal(I.matchShortcut(key('k', { ctrlKey: true }), true), null);
  assert.equal(I.matchShortcut(key('f', { ctrlKey: true }), true), null);
  assert.equal(I.matchShortcut(key('c', { metaKey: true }), true), null);
  assert.equal(I.matchShortcut(key('w', { metaKey: true }), true), null);
  assert.equal(I.matchShortcut(key('Tab', { ctrlKey: true }), true), 'nextSession');
});

test('isHelpKey only fires outside typing targets and without modifiers', () => {
  assert.equal(I.isHelpKey(key('?'), false), true);
  assert.equal(I.isHelpKey(key('?'), true), false);
  assert.equal(I.isHelpKey(key('?', { ctrlKey: true }), false), false);
  assert.equal(I.isHelpKey(key('/'), false), false);
  assert.equal(I.isHelpKey(null, false), false);
  assert.equal(I.isMacPlatform('MacIntel'), true);
  assert.equal(I.isMacPlatform('Win32'), false);
});

test('every advertised shortcut action has a label for both platforms', () => {
  const actions = I.SHORTCUTS.map((item) => item.action);
  for (const a of ['palette', 'find', 'newSession', 'nextSession', 'fontUp', 'fontDown', 'help']) {
    assert.ok(actions.includes(a), a);
  }
  for (const item of I.SHORTCUTS) {
    assert.ok(item.mac && item.other, item.action);
  }
});

test('fuzzyScore is a subsequence match and ranks tighter matches higher', () => {
  assert.ok(I.fuzzyScore('tm', 'terminal') >= 0);
  assert.equal(I.fuzzyScore('xz', 'terminal'), -1);
  assert.equal(I.fuzzyScore('', 'anything'), 0);
  assert.ok(I.fuzzyScore('term', 'terminal') > I.fuzzyScore('term', 'tools engine rim m'));
});

test('fuzzyFilter drops non-matches and keeps stable order for ties', () => {
  const items = ['Close session', 'New session', 'Reconnect'];
  assert.deepEqual(I.fuzzyFilter(items, 'new'), ['New session']);
  assert.deepEqual(I.fuzzyFilter(items, ''), items);
  assert.deepEqual(I.fuzzyFilter(items, 'zzz'), []);
  const objs = [{ t: 'alpha' }, { t: 'beta' }];
  assert.deepEqual(I.fuzzyFilter(objs, 'be', (o) => o.t), [{ t: 'beta' }]);
});

test('clampFontSize stays inside the supported range', () => {
  assert.equal(I.clampFontSize(13, 1), 14);
  assert.equal(I.clampFontSize(9, -1), I.FONT_MIN);
  assert.equal(I.clampFontSize(28, 5), I.FONT_MAX);
  assert.equal(I.clampFontSize(NaN, 0), 13);
  assert.equal(I.clampFontSize(13.4, 0), 13);
});

test('findInLines is case-insensitive by default and never spans rows', () => {
  const lines = ['Foo foo', 'bar', 'FOO'];
  const hits = I.findInLines(lines, 'foo');
  assert.deepEqual(hits, [
    { line: 0, col: 0, length: 3 },
    { line: 0, col: 4, length: 3 },
    { line: 2, col: 0, length: 3 },
  ]);
  assert.deepEqual(I.findInLines(lines, 'foo', { caseSensitive: true }), [{ line: 0, col: 4, length: 3 }]);
  assert.equal(I.findInLines(lines, 'o\nb').length, 0);
  assert.equal(I.findInLines(lines, '').length, 0);
  assert.equal(I.findInLines(null, 'x').length, 0);
  assert.equal(I.findInLines(lines, 'o', { max: 2 }).length, 2);
});

test('nextMatchIndex wraps in both directions and reports no matches', () => {
  assert.equal(I.nextMatchIndex(-1, 3, 1), 0);
  assert.equal(I.nextMatchIndex(-1, 3, -1), 2);
  assert.equal(I.nextMatchIndex(2, 3, 1), 0);
  assert.equal(I.nextMatchIndex(0, 3, -1), 2);
  assert.equal(I.nextMatchIndex(1, 3, 1), 2);
  assert.equal(I.nextMatchIndex(0, 0, 1), -1);
});

test('cwdTail returns only the last segment and never invents a value', () => {
  assert.equal(I.cwdTail('/Users/a/proj'), 'proj');
  assert.equal(I.cwdTail('/Users/a/proj/'), 'proj');
  assert.equal(I.cwdTail('C:\\work\\app'), 'app');
  assert.equal(I.cwdTail('/'), '/');
  assert.equal(I.cwdTail(''), '');
  assert.equal(I.cwdTail(undefined), '');
  assert.equal(I.cwdTail(42), '');
});

test('normalizeAlias trims, collapses whitespace and caps length; empty means reset', () => {
  assert.equal(I.normalizeAlias('  build   logs '), 'build logs');
  assert.equal(I.normalizeAlias('   '), null);
  assert.equal(I.normalizeAlias(null), null);
  assert.equal(Array.from(I.normalizeAlias('x'.repeat(80))).length, 40);
  assert.equal(Array.from(I.normalizeAlias('终'.repeat(60))).length, 40);
});

test('parseColor reads hex and rgb forms and rejects everything else', () => {
  assert.deepEqual(I.parseColor('#fff'), { r: 255, g: 255, b: 255 });
  assert.deepEqual(I.parseColor('#0f1115'), { r: 15, g: 17, b: 21 });
  assert.deepEqual(I.parseColor('rgb(10, 20, 30)'), { r: 10, g: 20, b: 30 });
  assert.deepEqual(I.parseColor('rgba(10 20 30 / 0.5)'), { r: 10, g: 20, b: 30 });
  assert.equal(I.parseColor('var(--bg)'), null);
  assert.equal(I.parseColor(''), null);
  assert.equal(I.parseColor(null), null);
});

test('contrastRatio and ensureContrast follow WCAG maths', () => {
  assert.ok(Math.abs(I.contrastRatio('#000000', '#ffffff') - 21) < 0.01);
  assert.equal(I.contrastRatio('nope', '#fff'), null);
  assert.equal(I.ensureContrast('#000000', '#ffffff', 4.5), '#000000');
  const fixed = I.ensureContrast('#777777', '#ffffff', 4.5);
  assert.ok(I.contrastRatio(fixed, '#ffffff') >= 4.5);
  assert.equal(I.ensureContrast('var(--x)', '#ffffff'), 'var(--x)');
});

test('ANSI palette reaches 4.5:1 on every host surface in theme.css (light, dark, all palettes)', () => {
  const css = readFileSync(new URL('./theme.css', import.meta.url), 'utf8');
  const surfaces = [];
  const re = /--surface: (#[0-9a-fA-F]{6});/g;
  let m = re.exec(css);
  while (m) {
    surfaces.push(m[1]);
    m = re.exec(css);
  }
  assert.ok(surfaces.length >= 12, 'found ' + surfaces.length + ' surfaces');
  for (const bg of surfaces) {
    const dark = I.contrastRatio(bg, '#ffffff') > I.contrastRatio(bg, '#000000');
    const palette = I.buildAnsiPalette(dark, bg, 4.5);
    for (const name of I.ANSI_KEYS) {
      assert.ok(palette[name], name);
      assert.ok(I.contrastRatio(palette[name], bg) >= 4.5, name + ' on ' + bg + ' = ' + I.contrastRatio(palette[name], bg));
    }
  }
});
