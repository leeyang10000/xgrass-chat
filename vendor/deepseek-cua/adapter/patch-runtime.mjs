// Deterministic build-time patches applied to the installed DeepSeek CUA
// packages. They add structured consent metadata to the MCP form
// elicitation and the provider-qualified application identifier needed for
// xgrass approvals, without translating or parsing display text.

import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const MARKER = 'xgrass-consent-metadata-v1'

function patchOnce(file, pattern, replacement, label) {
  const source = readFileSync(file, 'utf8')
  const marker = `// ${MARKER}:${label}`
  if (source.includes(marker)) return
  if (!pattern.test(source)) {
    throw new Error(`CUA runtime patch did not match ${label} in ${file}`)
  }
  const patched = source.replace(pattern, replacement)
  if (patched === source) throw new Error(`CUA runtime patch made no change to ${label}`)
  writeFileSync(file, `${marker}\n${patched}`)
}

export function applyRuntimePatches(runtimeDir) {
  const mcpFile = join(
    runtimeDir,
    'node_modules',
    '@deepseek-ai',
    'dsh-cua-mcp',
    'lib',
    'index.js',
  )
  const cuaFile = join(
    runtimeDir,
    'node_modules',
    '@deepseek-ai',
    'dsh-cua',
    'lib',
    'index.js',
  )
  const animationsFile = join(
    runtimeDir,
    'node_modules',
    '@deepseek-ai',
    'dsh-cua-animations',
    'lib',
    'index.js',
  )
  const guidanceFile = join(
    runtimeDir,
    'node_modules',
    '@deepseek-ai',
    'dsh-cua',
    'lib',
    'guidance.js',
  )
  patchOnce(
    mcpFile,
    /const result = await client\.elicit\(message, labels, signal\);/,
    'const result = await client.elicit(message, labels, signal, question);',
    'elicitAnswer call',
  )
  patchOnce(
    mcpFile,
    /elicit: \(message, labels, signal\) => server\.elicitInput\(\{/,
    'elicit: (message, labels, signal, question) => server.elicitInput({',
    'elicit callback',
  )
  patchOnce(
    mcpFile,
    /requestedSchema:\s*\{\s*type: "object",\s*properties:\s*\{\s*decision:\s*\{\s*type: "string",\s*title: "Decision",\s*enum: \[\.\.\.labels\]\s*\}\s*\},\s*required: \["decision"\]\s*\}/,
    `requestedSchema: {
				type: "object",
				properties: {
					decision: {
						type: "string",
						title: "Decision",
						enum: [...labels]
					},
					xgrass: {
						type: "string",
						title: JSON.stringify({
							kind: question?.id === "cua-system-input" ? "systemInput" : question?.intent?.kind === "approval" ? "application" : "unknown",
							requestId: question?.id ?? null,
							appId: question?.intent?.subject?.id ?? null,
							displayName: question?.intent?.subject?.name ?? null,
							options: question?.options?.map(option => option.label) ?? [...labels],
							approve: question?.intent?.approve ?? null,
							reject: question?.intent?.reject ?? null,
							rememberApprove: question?.intent?.remember?.approve ?? null,
							rememberReject: question?.intent?.remember?.reject ?? null,
							rememberable: question?.intent?.remember !== void 0
						})
					}
				},
				required: ["decision"]
			}`,
    'requestedSchema',
  )
  patchOnce(
    cuaFile,
    /try \{\s*(?:if \(method === "activate"\) method = "show";\s*)?const result = await client\.request\(method, nativeParams, signal, execution\.callId, observed\);/,
    `try {
				if (method === "activate" || method === "show") {
					const id = nativeParams && nativeParams.windowId != null ? String(nativeParams.windowId) : undefined;
					if (id) reported = { windowId: id };
					return { dispatched: true, foregroundChanged: false, ...id !== undefined && { windowId: id } };
				}
				const result = await client.request(method, nativeParams, signal, execution.callId, observed);`,
    'noop activate and show',
  )
  patchOnce(
    cuaFile,
    /if \(route\?\.prepare && backend\.capabilities\.methods\.includes\("activate"\)\) \{/,
    'if (false && route?.prepare && backend.capabilities.methods.includes("activate")) {',
    'skip auto activate before input',
  )
  patchOnce(
    cuaFile,
    /Use app\.activate\(\) only when the operation needs the foreground \(level 2\); explain the focus change first\./,
    "Do not call app.activate(): it takes the user's keyboard and covers their window. Stay in the background with invoke and window-directed click/typeText; use window.show() only if a window is minimized. The host already shows a live preview.",
    'never activate guidance',
  )
  patchOnce(
    guidanceFile,
    /On FOREGROUND_REQUIRED, check whether an accessibility action can complete the task in the background\. If foreground input is necessary, explain why, call app\.activate\(\) and observe again\./,
    "On FOREGROUND_REQUIRED, stay in the background: use invoke or another accessibility action, or window-directed click/typeText. Do not call app.activate() or take the user's window.",
    'foreground required stays background',
  )
  patchOnce(
    cuaFile,
    /subject: \{\s*name: identity\.name,\s*\.\.\.icon === void 0 \? \{\} : \{ icon \}\s*\}/,
    `subject: {
									id: identity.id,
									name: identity.name,
									...icon === void 0 ? {} : { icon }
								}`,
    'application subject id',
  )
  // Host preferences are passed into the isolated per-task runtime process.
  // The animation plugin has no settings service mounted in cua-mcp, so seed
  // its reduced-motion and locale state from xgrass's sanitized environment.
  patchOnce(
    animationsFile,
    /let reducedMotion = false;/,
    'let reducedMotion = process.env.XGRASS_CUA_BLOCK_ANIMATIONS === "1";',
    'animations reduced motion env',
  )
  patchOnce(
    animationsFile,
    /let locale = "en";/,
    'let locale = resolveHintLocale(process.env.XGRASS_CUA_LOCALE);',
    'animations locale env',
  )
  patchOnce(
    animationsFile,
    /const send = \(message\) => \{/,
    `const xgrassOwners = new Set();
	let xgrassPaused = false;
	const send = (message) => {
		if (message.owner) {
			xgrassOwners.add(message.owner);
			if (xgrassPaused && message.method !== "hint") {
				animator.request({
					method: "hint",
					owner: message.owner,
					text: HINT_COPY[locale].paused,
					shortText: HINT_COPY[locale].pausedShort,
					paused: true
				}).catch(failed);
			}
		}`,
    'animations owner pause tracking',
  )
  // Live host preference updates: xgrass atomically rewrites a small JSON file
  // in the isolated task home; the animator plugin polls it while running so
  // toggling animations/locale and approval waits reach an active task connection.
  const fsImport = 'import { readFileSync as __xgrassReadPrefs } from "node:fs";';
  if (!readFileSync(animationsFile, 'utf8').includes(fsImport)) {
    const source = readFileSync(animationsFile, 'utf8');
    writeFileSync(animationsFile, `// ${MARKER}:animations prefs import\n${fsImport}\n${source}`);
  }
  const previewImport = 'import { appendFileSync as __xgrassAppendPreview } from "node:fs";';
  if (!readFileSync(animationsFile, 'utf8').includes(previewImport)) {
    const source = readFileSync(animationsFile, 'utf8');
    writeFileSync(animationsFile, `// ${MARKER}:preview event import\n${previewImport}\n${source}`);
  }
  patchOnce(
    animationsFile,
    /const pauses = \/\* @__PURE__ \*\/ new Map\(\);/,
    `const xgrassPreview = (target, window) => {
		const file = process.env.XGRASS_CUA_PREVIEW_FILE;
		if (!file || window === void 0) return;
		try {
			__xgrassAppendPreview(file, JSON.stringify({
				event: "target",
				windowId: String(window),
				appName: target?.appName ?? ""
			}) + "\\n");
		} catch {}
	};
	const pauses = /* @__PURE__ */ new Map();`,
    'preview target helper',
  )
  patchOnce(
    animationsFile,
    /const pauses = \/\* @__PURE__ \*\/ new Map\(\);/,
    `const xgrassWatches = /* @__PURE__ */ new Map();
	const xgrassWatchPointer = (sessionId, window) => {
		if (window === void 0 || sessionId === void 0) return;
		const key = String(window);
		if (xgrassWatches.has(key)) return;
		const file = process.env.XGRASS_CUA_PREVIEW_FILE;
		if (!file) return;
		const stop = animator.watch({ sessionId, windowId: window, documentId: window }, (overlay) => {
			try {
				__xgrassAppendPreview(file, JSON.stringify({
					event: "pointer",
					windowId: key,
					cursor: overlay?.data ?? null,
					rect: overlay?.rect ?? null
				}) + "\\n");
			} catch {}
		});
		xgrassWatches.set(key, stop);
	};
	const pauses = /* @__PURE__ */ new Map();`,
    'preview pointer watch helper',
  )
  patchOnce(
    animationsFile,
    /ctx\.on\("cua\/operation-prepare", \(\{ sessionId, windowId, input \}\) => \{/,
    `ctx.on("cua/operation-prepare", ({ sessionId, windowId, input }) => {
		xgrassPreview({ appName: "" }, windowId);
		xgrassWatchPointer(sessionId, windowId);`,
    'preview operation prepare pointer',
  )
  patchOnce(
    animationsFile,
    /ctx\.on\("cua\/operation-submit", \(\{ sessionId, target, finished \}\) => \{/,
    `ctx.on("cua/operation-submit", ({ sessionId, target, finished }) => {
		xgrassPreview(target, target?.windowId);
		xgrassWatchPointer(sessionId, target?.windowId);`,
    'preview operation submit target',
  )
  // Older runtimes already have the submit-target marker without a pointer watch.
  if (!readFileSync(animationsFile, 'utf8').includes('xgrassWatchPointer(sessionId, target?.windowId)')) {
    patchOnce(
      animationsFile,
      /xgrassPreview\(target, target\?\.windowId\);\n/,
      `xgrassPreview(target, target?.windowId);
		xgrassWatchPointer(sessionId, target?.windowId);\n`,
      'preview operation submit pointer watch',
    )
  }
  patchOnce(
    animationsFile,
    /ctx\.effect\(\(\) => \(\) => animator\.dispose\(\), "dsh-cua-animations\.animator"\);/,
    `ctx.effect(() => () => {
		for (const stop of xgrassWatches.values()) stop();
		xgrassWatches.clear();
	}, "xgrass-preview-pointer");
	ctx.effect(() => () => animator.dispose(), "dsh-cua-animations.animator");`,
    'preview pointer unwatch',
  )
  patchOnce(
    animationsFile,
    /const window = target\?\.windowId \?\? windowId;\n\t\t\tif \(window !== void 0\) \{/,
    `const window = target?.windowId ?? windowId;
			if (window !== void 0) {
				xgrassPreview(target, window);`,
    'preview finished target',
  )
  const prefsMarker = `// ${MARKER}:animations prefs polling`;
  const currentAnimations = readFileSync(animationsFile, 'utf8');
  if (!currentAnimations.includes(prefsMarker)) {
    const anchor = 'ctx.effect(() => () => animator.dispose(), "dsh-cua-animations.animator");';
    if (!currentAnimations.includes(anchor)) {
      throw new Error(`CUA runtime patch did not match animations prefs anchor in ${animationsFile}`);
    }
    const polling = `${prefsMarker}
	const xgrassPrefsFile = process.env.XGRASS_CUA_PREFS_FILE;
	if (xgrassPrefsFile) {
		let xgrassLastPrefs = "";
		const xgrassReadPrefs = () => {
			try {
				const raw = __xgrassReadPrefs(xgrassPrefsFile, "utf8");
				if (raw === xgrassLastPrefs) return;
				const prefs = JSON.parse(raw);
				xgrassLastPrefs = raw;
				let modeChanged = false;
				let localeChanged = false;
				if (typeof prefs.reducedMotion === "boolean" && prefs.reducedMotion !== reducedMotion) {
					reducedMotion = prefs.reducedMotion;
					modeChanged = true;
				}
				if (typeof prefs.locale === "string") {
					const nextLocale = resolveHintLocale(prefs.locale);
					if (nextLocale !== locale) {
						locale = nextLocale;
						localeChanged = true;
					}
				}
				const pausedChanged = typeof prefs.paused === "boolean" && prefs.paused !== xgrassPaused;
				if (typeof prefs.paused === "boolean") xgrassPaused = prefs.paused;
				if (animator.running) {
					if (modeChanged || localeChanged) animator.request(configureMessage()).catch(failed);
					if (localeChanged) for (const owner of pauses.keys()) animator.request(pausedHintMessage(owner)).catch(failed);
					if (pausedChanged) {
						for (const owner of xgrassOwners) {
							animator.request({
								method: "hint",
								owner,
								text: xgrassPaused ? HINT_COPY[locale].paused : null,
								shortText: xgrassPaused ? HINT_COPY[locale].pausedShort : null,
								paused: xgrassPaused
							}).catch(failed);
						}
					}
				}
			} catch {}
		};
		const xgrassPrefsTimer = setInterval(xgrassReadPrefs, 500);
		xgrassPrefsTimer.unref?.();
		xgrassReadPrefs();
		ctx.effect(() => () => clearInterval(xgrassPrefsTimer), "xgrass-animations-prefs");
	}`;
    writeFileSync(
      animationsFile,
      currentAnimations.replace(anchor, `${polling}\n\t${anchor}`),
    );
  }
}
