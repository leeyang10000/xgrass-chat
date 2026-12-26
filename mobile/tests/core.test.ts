import {
  beginAttempt,
  createAttemptGate,
  decideAccountDevice,
  dedupeClaimedKeys,
  invalidateAttempts,
  isAttemptCurrent,
  parseLastDeviceMap,
  withLastDevice,
} from '../src/core/accountDeviceSelector';
import { ClaimedKey } from '../src/core/models';
import { deriveTurnFooters, formatTurnDuration, turnFootnoteLabel } from '../src/core/turnActions';
import {
  archiveFormat,
  humanFileSize,
  isUnsupportedArchive,
  previewKind,
  mimeForExtension,
  MAX_PDF_PAGES,
  MAX_LOCAL_ZIP_ENTRIES,
  MAX_EXTERNAL_IMAGE_BYTES,
} from '../src/core/previewKind';
import {
  fenceKey,
  fencePreviewName,
  isFenceLongEnoughToCollapse,
  isHtmlPreviewLang,
  markdownImageDestination,
  parseInlineMarkdown,
  parseMarkdown,
  peekFenceLiteral,
  resolveMarkdownImage,
  stripFrontmatter,
} from '../src/core/markdown';
import {
  PREVIEW_SANDBOX_BASE_URL,
  buildSandboxDocument,
  isAllowedPreviewUrl,
  isBlockedPreviewUrl,
  withStorageShim,
} from '../src/core/previewSandbox';
import { certificateFingerprint, describeCertificate, pemToDer } from '../src/core/x509';
import { buildColors, buildTypography, PALETTE_LABELS } from '../src/design/tokens';
import { zhStrings, enStrings, translate } from '../src/design/i18n';

function key(partial: Partial<ClaimedKey> & { id: string; harnessId: string }): ClaimedKey {
  return {
    name: partial.name ?? partial.id,
    token: 'xg_placeholder',
    lastSeen: null,
    local: false,
    harnessName: null,
    addedAt: null,
    relayStatus: null,
    relayEndpoint: null,
    relayPolicyEpoch: 0,
    ...partial,
  };
}

describe('account device selector', () => {
  test('dedupes by harness_id keeping highest ranked key', () => {
    const keys = [
      key({ id: 'k1', harnessId: 'h1', relayStatus: 'disabled' }),
      key({ id: 'k2', harnessId: 'h1', relayStatus: 'ready' }),
      key({ id: 'k3', harnessId: 'h2', relayStatus: 'ready', relayEndpoint: 'https://chat-nodes.example.com/n/label' }),
      key({ id: 'k4', harnessId: 'h2', relayStatus: 'connecting' }),
      key({ id: 'k5', harnessId: '' }),
    ];
    const deduped = dedupeClaimedKeys(keys);
    expect(deduped.map(item => item.id)).toEqual(['k2', 'k3']);
  });

  test('history is exact and never silently switches to another device', () => {
    const keys = [key({ id: 'other', harnessId: 'h2' })];
    expect(decideAccountDevice(keys, 'h1')).toEqual({ kind: 'history-missing', harnessId: 'h1' });
    expect(decideAccountDevice(keys, 'h2').kind).toBe('connect');
    expect(decideAccountDevice([], null)).toEqual({ kind: 'zero-devices' });
    expect(decideAccountDevice([key({ id: 'a', harnessId: 'h1' })], null).kind).toBe('connect');
    expect(decideAccountDevice(
      [key({ id: 'a', harnessId: 'h1' }), key({ id: 'b', harnessId: 'h2' })],
      null,
    ).kind).toBe('multiple-devices');
  });

  test('attempt gate drops stale attempts and last-device map round-trips', () => {
    const gate = createAttemptGate();
    const first = beginAttempt(gate);
    const second = beginAttempt(gate);
    expect(isAttemptCurrent(gate, first)).toBe(false);
    expect(isAttemptCurrent(gate, second)).toBe(true);
    invalidateAttempts(gate);
    expect(isAttemptCurrent(gate, second)).toBe(false);
    const raw = withLastDevice(null, 'https://server.test', 'user1', 'h1');
    const map = parseLastDeviceMap(raw);
    expect(Object.values(map)).toEqual(['h1']);
    const cleared = withLastDevice(raw, 'https://server.test', 'user1', '');
    expect(parseLastDeviceMap(cleared)).toEqual({});
  });
});

describe('turn actions and footnotes', () => {
  const entries = [
    { kind: 'user', id: 'u1' },
    { kind: 'assistant', id: 'a1', text: 'first part', tools: [{ name: 'read' }, { name: 'job' }], thinking: 'hmm', durationMs: 2000 },
    { kind: 'assistant', id: 'a2', text: 'final answer', tools: [{ name: 'edit' }], durationMs: 3000 },
    { kind: 'user', id: 'u2' },
    { kind: 'assistant', id: 'a3', text: 'live', live: true },
    { kind: 'user', id: 'u3' },
    { kind: 'assistant', id: 'a4', text: '', tools: [{ name: 'read' }] },
  ];
  test('one footer per completed turn, under the last assistant text', () => {
    const footers = deriveTurnFooters(entries);
    expect(Object.keys(footers)).toEqual(['a2']);
    expect(footers.a2.text).toBe('final answer');
    expect(footers.a2.toolSteps).toBe(1);
    expect(footers.a2.hasProcess).toBe(true);
  });
  test('task reports, reminder and compact break turns safely', () => {
    const footers = deriveTurnFooters([
      { kind: 'assistant', id: 'r1', text: 'report text', taskReports: [{}] },
      { kind: 'assistant', id: 'r2', text: '  ' },
      { kind: 'assistant', id: 'ok', text: 'answer', durationMs: 100 },
    ]);
    expect(Object.keys(footers)).toEqual(['ok']);
    expect(formatTurnDuration(0)).toBe('');
    expect(formatTurnDuration(999, 'en')).toBe('999ms');
    expect(formatTurnDuration(1500, 'zh')).toContain('1.5');
    expect(formatTurnDuration(65_000, 'en')).toBe('1m 5s');
    expect(turnFootnoteLabel(8000, 3, 'en')).toBe('8s · 3 steps');
  });
});

describe('preview kind classification', () => {
  test('maps extensions, MIME, archives and helper names', () => {
    expect(previewKind('photo.PNG')).toBe('image');
    expect(previewKind('logo.svg')).toBe('svg');
    expect(previewKind('clip.mp4')).toBe('video');
    expect(previewKind('voice.m4a')).toBe('audio');
    expect(previewKind('doc.pdf')).toBe('pdf');
    expect(previewKind('a.docx')).toBe('docx');
    expect(previewKind('a.xlsx')).toBe('xlsx');
    expect(previewKind('a.pptx')).toBe('pptx');
    expect(previewKind('README.md')).toBe('markdown');
    expect(previewKind('page.html')).toBe('html');
    expect(previewKind('notes.txt')).toBe('text');
    expect(previewKind('bundle.zip')).toBe('archive');
    expect(previewKind('bundle.tar.gz')).toBe('archive');
    expect(previewKind('bundle.7z')).toBe('file');
    expect(archiveFormat('bundle.tar.gz')).toBe('tgz');
    expect(isUnsupportedArchive('disk.7z')).toBe(true);
    expect(isUnsupportedArchive('disk.zip.001')).toBe(true);
    expect(isUnsupportedArchive('disk.zip')).toBe(false);
    expect(mimeForExtension('a.webp')).toBe('image/webp');
    expect(humanFileSize(1258291)).toBe('1.2 MB');
    expect(MAX_PDF_PAGES).toBe(300);
    expect(MAX_LOCAL_ZIP_ENTRIES).toBe(2048);
    expect(MAX_EXTERNAL_IMAGE_BYTES).toBe(25 * 1024 * 1024);
  });
});

describe('markdown parser', () => {
  test('parses headings, lists, tasks, quotes, tables, fences and hr', () => {
    const blocks = parseMarkdown(
      `# Title\n\nPara with **bold** and \`code\`\n\n- [x] done\n- [ ] todo\n\n1. one\n2. two\n\n> quote\n\n| A | B |\n| --- | ---: |\n| 1 | 2 |\n\n\`\`\`ts\nconst x = 1;\n\`\`\`\n\n---`,
    );
    expect(blocks.map(b => b.kind)).toEqual([
      'heading', 'paragraph', 'list', 'list', 'quote', 'table', 'code', 'hr',
    ]);
    const taskList = blocks[2];
    expect(taskList.kind === 'list' && taskList.items[0]).toMatchObject({ checked: true, text: 'done' });
    const table = blocks[5];
    expect(table.kind === 'table' && table.headers).toEqual(['A', 'B']);
    expect(table.kind === 'table' && table.rows[0]).toEqual(['1', '2']);
    const code = blocks[6];
    expect(code.kind === 'code' && code.closed && code.code).toBe('const x = 1;');
  });

  test('unclosed streaming fence stays a code block and code collapse rules match', () => {
    const blocks = parseMarkdown('Intro\n\n```python\nprint(1)\nprint(2)');
    expect(blocks[1]).toMatchObject({ kind: 'code', info: 'python', closed: false, code: 'print(1)\nprint(2)' });
    const longCode = '1\n2\n3\n4\n5';
    expect(isFenceLongEnoughToCollapse(longCode)).toBe(true);
    expect(isFenceLongEnoughToCollapse('a\nb')).toBe(false);
    expect(isFenceLongEnoughToCollapse('x'.repeat(161))).toBe(true);
    expect(peekFenceLiteral(longCode)).toBe('1\n2\n3\n4');
    expect(peekFenceLiteral('x'.repeat(300)).length).toBe(160);
    expect(fenceKey('ts', 'x')).not.toBe(fenceKey('ts', 'y'));
    expect(isHtmlPreviewLang('HTML')).toBe(true);
    expect(fencePreviewName('javascript')).toBe('preview.js');
    expect(fencePreviewName('weird-lang')).toBe('preview.txt');
  });

  test('inline tokens and image/security resolution', () => {
    const tokens = parseInlineMarkdown('a **b** *c* ~~d~~ [e](https://x.test) ![alt](https://i.test/a.png) `code`');
    expect(tokens.map(t => t.kind)).toEqual(['text', 'strong', 'text', 'em', 'text', 'strike', 'text', 'link', 'text', 'image', 'text', 'code']);
    expect(resolveMarkdownImage('javascript:alert(1)')).toBeNull();
    expect(resolveMarkdownImage('data:image/png;base64,AAA')).toBeNull();
    expect(resolveMarkdownImage('/workspace/a.png')).toEqual({ kind: 'local', path: '/workspace/a.png' });
    expect(markdownImageDestination('/workspace/a.png')).toContain('xgrass-att://node?path=');
    expect(resolveMarkdownImage('https://example.test/a.jpg')).toEqual({ kind: 'remote', url: 'https://example.test/a.jpg' });
  });

  test('frontmatter stripping and YAML preservation', () => {
    const text = '---\ntitle: x\n---\n# Body';
    expect(stripFrontmatter(text)).toBe('# Body');
    expect(stripFrontmatter('no frontmatter')).toBe('no frontmatter');
  });
});

describe('preview sandbox and x509', () => {
  test('sandbox allows only opaque origin/data/about and strips active content', () => {
    expect(isAllowedPreviewUrl('about:blank')).toBe(true);
    expect(isAllowedPreviewUrl('data:text/html,hi')).toBe(true);
    expect(isAllowedPreviewUrl(PREVIEW_SANDBOX_BASE_URL)).toBe(true);
    expect(isAllowedPreviewUrl('https://example.test/')).toBe(false);
    expect(isBlockedPreviewUrl('file:///etc/passwd')).toBe(true);
    expect(withStorageShim('<html><head></head><body>x</body></html>')).toContain('localStorage');
    const htmlDoc = buildSandboxDocument(
      '<html><head><script>alert(1)</script></head><body onclick="x()"><a href="https://evil.test/a">x</a></body></html>',
      'html',
    );
    expect(htmlDoc.allowScripts).toBe(false);
    expect(htmlDoc.html).not.toContain('<script>alert(1)</script>');
    expect(htmlDoc.html).not.toContain('onclick=');
    expect(htmlDoc.html).toContain("default-src 'none'");
    const svgDoc = buildSandboxDocument('<svg onload="alert(1)"><script>x</script></svg>', 'svg');
    expect(svgDoc.allowScripts).toBe(false);
    expect(svgDoc.html).toContain("default-src 'none'");
  });

  test('certificate PEM decoding/fingerprint and malformed fallback', () => {
    expect(pemToDer('not a cert')).toBeNull();
    const fp = certificateFingerprint('-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----');
    expect(fp).toMatch(/^[0-9A-F]{2}(:[0-9A-F]{2}){31}$/);
    const info = describeCertificate('-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----');
    expect(info.fingerprint).toBe(fp);
    expect(info.subject).toBe('');
  });
});

describe('design tokens and i18n', () => {
  function luminance(hex: string): number {
    const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex);
    if (!m) return 1;
    const vals = [m[1], m[2], m[3]].map(part => {
      const c = parseInt(part, 16) / 255;
      return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * vals[0] + 0.7152 * vals[1] + 0.0722 * vals[2];
  }
  function contrast(a: string, b: string): number {
    const l1 = luminance(a);
    const l2 = luminance(b);
    return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
  }
  test('six palettes light+dark satisfy semantic contrast and spec tokens', () => {
    const ids = ['neutral', 'warm', 'forest', 'ocean', 'dusk', 'graphite'] as const;
    const neutralLight = buildColors(false, 'neutral');
    expect(neutralLight.canvas).toBe('#F6F8F7');
    expect(neutralLight.surface).toBe('#FFFFFF');
    expect(neutralLight.text).toBe('#17241E');
    expect(neutralLight.secondary).toBe('#52635A');
    const neutralDark = buildColors(true, 'neutral');
    expect(neutralDark.canvas).toBe('#101412');
    expect(neutralDark.surface).toBe('#1A211E');
    expect(neutralDark.text).toBe('#EDF4F0');
    expect(neutralDark.primary).toBe('#74DCA7');
    expect(neutralLight.brand).toBe('#07C160');
    for (const id of ids) {
      expect(PALETTE_LABELS[id]).toBeTruthy();
      for (const dark of [false, true]) {
        const c = buildColors(dark, id);
        expect(contrast(c.text, c.canvas)).toBeGreaterThanOrEqual(4.5);
        expect(contrast(c.text, c.surface)).toBeGreaterThanOrEqual(4.5);
        expect(contrast(c.secondary, c.canvas)).toBeGreaterThanOrEqual(4.5);
        expect(contrast(c.secondary, c.surface)).toBeGreaterThanOrEqual(4.5);
        expect(contrast(c.onPrimary, c.primary)).toBeGreaterThanOrEqual(4.5);
        expect(contrast(c.danger, c.canvas)).toBeGreaterThanOrEqual(3);
      }
    }
    const type = buildTypography(20);
    expect(type.chatBody.fontSize).toBe(20);
    expect(buildTypography(99).chatBody.fontSize).toBe(20);
    expect(buildTypography(1).chatBody.fontSize).toBe(12);
  });
  test('zh/en string maps have identical key sets and interpolation works', () => {
    expect(Object.keys(zhStrings).sort()).toEqual(Object.keys(enStrings).sort());
    expect(translate('zh', 'chat.queued', { count: 2 })).toBe('排队 2 条');
    expect(translate('en', 'chat.queued', { count: 2 })).toBe('2 queued');
  });
});
