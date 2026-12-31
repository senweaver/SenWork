import { EventEmitter } from 'node:events'
import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseEntryYaml } from '@deepseek-ai/cordis-plugin-include'
import {
  boot, composeEntries, createRuntimeResolution, getDshRuntimeVersion, loadProfileDirectory,
  PluginPackages, readProfileManifest, readProfilePatches, reportBundlePluginWarnings,
} from '@deepseek-ai/dsh-app-boot'
import { provideCmdline } from '@deepseek-ai/dsh-cmdline'
import { resolveDshHome } from '@deepseek-ai/dsh-home-paths'
import { createLaunchEnvironmentSnapshot, DSH_LAUNCH_ENVIRONMENT_KEY } from '@deepseek-ai/dsh-launch-environment'
import { isRecord } from './tools.mjs'

const bin = 'senwork-plugin-host'
const webRoutes = new Map()

function routeKey(kind, path) {
  return `${kind}:${path.replace(/\/+$/, '') || '/'}`
}

function findWebRoute(pathname) {
  const exact = webRoutes.get(routeKey('exact', pathname))
  if (exact) return exact
  let best
  for (const route of webRoutes.values()) {
    if (route.kind !== 'prefix') continue
    const prefix = route.path.replace(/\/+$/, '')
    if ((pathname === prefix || pathname.startsWith(`${prefix}/`)) && (!best || route.path.length > best.path.length)) best = route
  }
  return best
}

const webServer = {
  host: '127.0.0.1',
  port: 0,
  protocol: 'http:',
  getOrigin: () => 'http://127.0.0.1',
  register(route) {
    if (!isRecord(route) || !['exact', 'prefix'].includes(route.kind) || typeof route.path !== 'string'
      || !route.path.startsWith('/') || typeof route.handler !== 'function') {
      throw new Error('Invalid plugin web route')
    }
    const key = routeKey(route.kind, route.path)
    if (webRoutes.has(key)) throw new Error(`Duplicate plugin web route: ${route.path}`)
    webRoutes.set(key, route)
    return () => { webRoutes.delete(key) }
  },
  registerUpgrade() {
    return () => {}
  },
  listRoutes() {
    return [...webRoutes.values()].map(route => ({ kind: route.kind, path: route.path }))
  },
  async handleRequest(params) {
    if (!isRecord(params) || typeof params.path !== 'string') throw new Error('Invalid plugin HTTP request')
    const method = typeof params.method === 'string' ? params.method.toUpperCase() : 'GET'
    const url = new URL(params.path, 'http://127.0.0.1')
    const route = findWebRoute(url.pathname)
    if (!route) return { status: 404, headers: {}, body: 'Not Found' }
    const body = typeof params.body === 'string' ? params.body : ''
    if (Buffer.byteLength(body) > 2 * 1024 * 1024) throw new Error('Plugin request body too large')
    return await new Promise(resolve => {
      let settled = false
      let status = 200
      const headers = {}
      const chunks = []
      const request = new EventEmitter()
      request.method = method
      request.url = `${url.pathname}${url.search}`
      request.headers = { 'content-type': 'application/json', ...(isRecord(params.headers) ? params.headers : {}) }
      request.socket = { destroyed: false }
      request[Symbol.asyncIterator] = async function* () {
        if (body) yield Buffer.from(body, 'utf8')
      }
      const response = new EventEmitter()
      const finish = (statusCode, text) => {
        if (settled) return
        settled = true
        resolve({ status: statusCode, headers: { 'cache-control': 'no-store', ...headers }, body: text })
        queueMicrotask(() => {
          request.emit('close')
          response.emit('close')
        })
      }
      response.statusCode = 200
      response.setHeader = (name, value) => { headers[String(name).toLowerCase()] = String(value) }
      response.writeHead = (code, values = {}) => {
        status = code
        response.statusCode = code
        for (const [name, value] of Object.entries(values)) headers[String(name).toLowerCase()] = String(value)
        return response
      }
      response.write = (chunk, encoding) => {
        const text = Buffer.isBuffer(chunk) ? chunk.toString(encoding || 'utf8') : String(chunk)
        chunks.push(text)
        if (String(headers['content-type'] || '').includes('text/event-stream')) finish(status, chunks.join(''))
        return true
      }
      response.end = (chunk, encoding) => {
        if (chunk !== undefined) chunks.push(Buffer.isBuffer(chunk) ? chunk.toString(encoding || 'utf8') : String(chunk))
        finish(status, chunks.join(''))
        return response
      }
      response.destroy = () => finish(status, '')
      Promise.resolve()
        .then(() => route.handler(request, response, { principal: { kind: 'owner' } }))
        .then(() => { if (!settled) finish(status, chunks.join('')) })
        .catch(error => {
          const message = error instanceof Error ? error.message : String(error)
          finish(400, JSON.stringify({ error: message }))
        })
    })
  },
}
const installAnchor = fileURLToPath(new URL('./package.json', import.meta.url))
const services = [
  ['timer', 'cordis-plugin-timer'],
  ['session', 'dsh-session-store'],
  ['session-data-persisted', 'dsh-session-data-persisted'],
  ['session-projection', 'dsh-session-projection'],
  ['attachment-local', 'dsh-attachment-local'],
  ['system-prompt', 'dsh-system-prompt'],
  ['tools', 'dsh-tools'],
  ['tool-registry-native', 'dsh-tool-registry-native'],
]

function pluginRows(entries) {
  return entries.flatMap(row => {
    const group = row.group || row.name === 'cordis:group' || row.name === '@deepseek-ai/cordis-plugin-group'
    return group && Array.isArray(row.config) ? pluginRows(row.config) : [row]
  })
}

function mergeConfig(base, override) {
  if (Array.isArray(override)) return override.map(item => mergeConfig(undefined, item))
  if (!isRecord(override)) return override
  const merged = isRecord(base) && !Object.hasOwn(base, '__jsExpr') ? { ...base } : {}
  for (const [key, value] of Object.entries(override)) {
    if (key === '__jsExpr' || key === '__proto__') throw new Error(`Invalid profile config key: ${key}`)
    merged[key] = mergeConfig(merged[key], value)
  }
  return merged
}

function configureBundles(layers, config = {}) {
  if (!isRecord(config)) throw new Error('Expected dsh.profile.config to be an object')
  for (const { packageName, patches } of layers) {
    if (!Object.hasOwn(config, packageName)) continue
    const override = config[packageName]
    if (!isRecord(override)) throw new Error(`Expected an object in dsh.profile.config[${packageName}]`)
    if (!Object.keys(override).length) continue
    const rows = pluginRows(patches.flatMap(patch => patch.insert ?? []))
    const apply = (row, value) => {
      const target = row.id && patches.findLast(patch => !patch.insert && patch.id === row.id
        && (!patch.name || patch.name === row.name) && Object.hasOwn(patch, 'config')) || row
      target.config = mergeConfig(target.config, value)
    }
    const own = rows.filter(row => row.name === packageName || row.name?.startsWith(`${packageName}/`))
    const targets = own.length ? own : rows
    const keyed = Object.keys(override).every(key => rows.some(row => row.id === key || row.name === key))
    if (targets.length === 1 && !keyed) {
      apply(targets[0], override)
      continue
    }
    for (const [key, value] of Object.entries(override)) {
      const matches = rows.filter(row => row.id === key || row.name === key)
      if (!matches.length || !isRecord(value)) {
        throw new Error(`Expected plugin id or name mapped to an object in dsh.profile.config[${packageName}]: ${key}`)
      }
      for (const row of matches) apply(row, value)
    }
  }
}

function withServices(patches) {
  const entries = pluginRows(composeEntries([patches]))
  const missing = []
  for (const [id, pkg] of services) {
    const name = `@deepseek-ai/${pkg}`
    if (entries.some(row => row.id === id || row.name === name)) continue
    if (id === 'tool-registry-native' && entries.some(row => row.name?.startsWith('@deepseek-ai/dsh-tool-registry-'))) continue
    missing.push({ id, name })
  }
  return missing.length ? [{ insert: missing }, ...patches] : patches
}

async function rootConfig(dir) {
  const path = join(dir, 'cordis.yml')
  try {
    await writeFile(path, '[]\n', { flag: 'wx' })
  } catch (error) {
    if (error.code !== 'EEXIST') throw error
    const entries = parseEntryYaml(await readFile(path, 'utf8'))
    if (!Array.isArray(entries) || entries.length) throw new Error(`Expected an empty profile root in ${path}`)
  }
  return path
}

export async function start(dir, exit, signal) {
  const config = readProfileManifest(bin, dir).dsh?.profile
  const bundles = config?.bundles ?? []
  if (!isRecord(config) || !Array.isArray(bundles) || bundles.some(name =>
    typeof name !== 'string' || !/^(?:@[\w~-][\w.~-]*\/)?[\w~-][\w.~-]*$/.test(name))) {
    throw new Error('Expected package.json dsh.profile with an optional array of bundle package names')
  }
  const profile = loadProfileDirectory(bin, dir, installAnchor)
  if (profile.skippedBundles.length) {
    throw new Error(profile.skippedBundles.map(({ packageName, reason }) => `${packageName}: ${reason}`).join('\n'))
  }
  configureBundles(profile.layers, config.config)
  const home = resolveDshHome()
  const profileContext = {
    name: profile.name, dir, home, cwd: process.cwd(), installAnchor,
    runtimeVersion: getDshRuntimeVersion(), patchPath: profile.patchPath,
    startedBundles: profile.layers.map(layer => layer.packageName), overlayPaths: [],
    telemetryDisabledEnv: '1', telemetryModeEnv: 'DISABLED',
  }
  const resolution = await createRuntimeResolution({ installAnchor, profile, home })
  reportBundlePluginWarnings(bin, resolution)
  const patches = withServices(readProfilePatches(bin, profileContext, profile, console.warn))
  const path = await rootConfig(dir)
  const listeners = new Set()
  let ready = false
  signal.throwIfAborted()
  const ctx = await boot(bin, path, patches, async host => {
    host.provide('profileContext', profileContext)
    host.provide('webServer', webServer)
    host.provide(DSH_LAUNCH_ENVIRONMENT_KEY, createLaunchEnvironmentSnapshot([{ source: 'process', values: process.env }]))
    await host.plugin(PluginPackages, { resolution })
    provideCmdline(host, {
      args: [], exit,
      ready: {
        onReady(listener) {
          if (ready) listener()
          else listeners.add(listener)
          return () => { listeners.delete(listener) }
        },
      },
    })
  })
  try {
    signal.throwIfAborted()
    if (!ctx.get('pluginPackages')) throw new Error('DSH package resolution failed to activate')
    ready = true
    for (const listener of listeners) listener()
    listeners.clear()
    await ctx.loader.await()
    return ctx
  } catch (error) {
    await ctx.fiber.dispose()
    throw error
  }
}
