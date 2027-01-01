#!/usr/bin/env node
// xgrass adapter: boot the pinned DeepSeek `cua-mcp` profile on stdio without
// the upstream Electron shell, global `dsh`, or unrelated harness profiles.
//
// Derived from DeepSeek Harness `apps/cli/src/profile-boot.ts`
// (MIT, upstream commit 361c7c02f1cd) and reduced to the launcher surface
// this standalone runtime needs. Upstream license text lives in
// `vendor/deepseek-cua/licenses/deepseek-harness-LICENSE.txt`.
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import {
  boot,
  getDshRuntimeVersion,
  installFailLoud,
  loadLayeredEnv,
  loadProfile,
  PluginPackages,
  readProfilePatches,
  reportBundlePluginWarnings,
  reportSkippedBundles,
  createRuntimeResolution,
} from '@deepseek-ai/dsh-app-boot'
import { resolveDshHome } from '@deepseek-ai/dsh-home-paths'
import { installProxyFromEnvironment } from '@deepseek-ai/dsh-http-proxy'
import { DSH_LAUNCH_ENVIRONMENT_KEY } from '@deepseek-ai/dsh-launch-environment'
import { provideCmdline } from '@deepseek-ai/dsh-cmdline'

const NAME = 'dsh'
const PROFILE = 'cua-mcp'
const INSTALL_ANCHOR = fileURLToPath(new URL('./package.json', import.meta.url))
const PROFILE_ROOT_FILENAME = 'cordis.yml'
const PROFILE_ROOT_CONFIG = '[]\n'

function createAppReady() {
  let ready = false
  const listeners = new Set()
  return {
    service: {
      onReady(listener) {
        if (ready) {
          listener()
          return () => {}
        }
        listeners.add(listener)
        return () => {
          listeners.delete(listener)
        }
      },
    },
    commit() {
      if (ready) return
      ready = true
      for (const listener of [...listeners]) listener()
      listeners.clear()
    },
  }
}

function createProcessShutdown(dispose, timeoutMs = 5000) {
  let pending
  let timeout
  let completed = false
  let forceExited = false
  const clearTimer = () => {
    if (timeout !== undefined) clearTimeout(timeout)
  }
  const forceExitOnce = (code) => {
    if (forceExited) return
    forceExited = true
    clearTimer()
    process.exit(code)
  }
  const completeOnce = (code) => {
    if (completed || forceExited) return
    completed = true
    clearTimer()
    process.exitCode = code
  }
  const start = (code, forceAfterDispose) => {
    if (pending !== undefined) return pending
    pending = Promise.resolve()
      .then(dispose)
      .then(
        () => {
          if (forceAfterDispose) forceExitOnce(code)
          else completeOnce(code)
        },
        () => forceExitOnce(code),
      )
    timeout = setTimeout(() => forceExitOnce(code), timeoutMs)
    return pending
  }
  return {
    shutdown(code) {
      return start(code, false)
    },
    interrupt(code) {
      if (pending !== undefined) {
        forceExitOnce(code)
        return
      }
      void start(code, true)
    },
  }
}

async function runProfile({ environment, args }) {
  const disposeProxy = await installProxyFromEnvironment(environment, (message) => {
    process.stderr.write(`${NAME}: ${message}\n`)
  })
  const app = {}
  let disposal
  const dispose = () =>
    (disposal ??= (async () => {
      const failures = []
      for (const release of [() => app.current?.fiber.dispose(), disposeProxy]) {
        try {
          await release()
        } catch (error) {
          failures.push(error)
        }
      }
      if (failures.length === 1) throw failures[0]
      if (failures.length > 1) throw new AggregateError(failures, 'dsh: profile cleanup failed')
    })())
  try {
    const profile = loadProfile(NAME, PROFILE, INSTALL_ANCHOR, undefined, { userLayer: true })
    reportSkippedBundles(NAME, profile)
    writeFileSync(join(profile.dir, PROFILE_ROOT_FILENAME), PROFILE_ROOT_CONFIG)
    const resolution = await createRuntimeResolution({ installAnchor: INSTALL_ANCHOR, profile })
    reportBundlePluginWarnings(NAME, resolution)
    const appReady = createAppReady()
    const shutdown = createProcessShutdown(dispose)
    const signalShutdown = new AbortController()
    const interrupt = (code) => {
      signalShutdown.abort()
      shutdown.interrupt(code)
    }
    process.on('SIGTERM', () => interrupt(0))
    process.on('SIGINT', () => interrupt(130))
    installFailLoud(NAME, process, async () => {
      await app.current?.fiber.dispose()
    })
    const rootConfig = join(profile.dir, PROFILE_ROOT_FILENAME)
    const blockSystemInput = process.env.XGRASS_CUA_BLOCK_SYSTEM_INPUT === '1'
    const overlayPath = join(profile.dir, 'xgrass-consent-overlay.yml')
    const providerConfig = (blocked) => [
      '  config:',
      '    screenshotTarget:',
      '      longEdge: 2048',
      '      maxBytes: 2097152',
      ...(blocked ? ['    blockSystemInput: true'] : []),
    ]
    writeFileSync(
      overlayPath,
      [
        '- id: cua-mcp-provider',
        ...providerConfig(blockSystemInput),
        '- id: cua-mcp-provider-windows',
        ...providerConfig(blockSystemInput),
        // Border/pointer feedback runs in the pinned native animator process.
        // The independent cua-mcp profile does not mount this plugin by default.
        '- insert:',
        '    - id: cua-animations',
        "      name: '@deepseek-ai/dsh-cua-animations'",
        '      config:',
        '        timeoutMs: 10000',
        '',
      ].join('\n'),
    )
    const overlayPaths = [overlayPath]
    const profileContext = {
      name: PROFILE,
      runtimeVersion: getDshRuntimeVersion(),
      dir: profile.dir,
      patchPath: profile.patchPath,
      installAnchor: INSTALL_ANCHOR,
      startedBundles: profile.layers.map((layer) => layer.packageName),
      cwd: process.cwd(),
      home: resolveDshHome(),
      overlayPaths,
      telemetryDisabledEnv: process.env.DSH_TELEMETRY_DISABLED,
      telemetryModeEnv: process.env.DSH_TELEMETRY_MODE,
    }
    const patches = readProfilePatches(NAME, profileContext, profile, console.warn)
    const ctx = await boot(NAME, rootConfig, patches, async (hostCtx) => {
      app.current = hostCtx
      hostCtx.provide('profileContext', profileContext)
      hostCtx.provide(DSH_LAUNCH_ENVIRONMENT_KEY, environment)
      await hostCtx.use(PluginPackages, { resolution })
      provideCmdline(hostCtx, {
        args,
        exit: (code) => void shutdown.shutdown(code),
        ready: appReady.service,
      })
    })
    app.current = ctx
    if (!signalShutdown.signal.aborted && ctx.fiber.isReady && ctx.get('loader') !== undefined) {
      appReady.commit()
    }
    return { ctx, shutdown }
  } catch (error) {
    try {
      await dispose()
    } catch (cleanupError) {
      throw new AggregateError([error, cleanupError], 'dsh: profile startup and cleanup failed')
    }
    throw error
  }
}

try {
  await runProfile({
    environment: loadLayeredEnv(NAME),
    args: process.argv.slice(2),
  })
} catch (error) {
  process.stderr.write(
    `dsh: startup failed: ${error instanceof Error ? error.stack ?? error.message : String(error)}\n`,
  )
  process.exit(1)
}
