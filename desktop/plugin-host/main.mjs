import { createInterface } from 'node:readline'
import { isAbsolute, join } from 'node:path'
import { dispatch, isRecord } from './tools.mjs'

const write = process.stdout.write.bind(process.stdout)
process.stdout.write = process.stderr.write.bind(process.stderr)
const input = createInterface({ input: process.stdin, crlfDelay: Infinity, terminal: false })
const lifetime = new AbortController()
const { signal } = lifetime
let ctx
let startupError

function stop(code = 0) {
  if (signal.aborted) return
  process.exitCode = code
  setTimeout(() => process.exit(code), 5000).unref()
  lifetime.abort()
  input.close()
  process.stdin.pause()
}

input.once('close', () => {
  if (!signal.aborted) setTimeout(() => stop(1), 30000).unref()
})
process.once('SIGTERM', () => stop())
process.once('SIGINT', () => stop(130))
process.stdout.on('error', () => stop(1))

async function initialize() {
  const dir = process.argv[2]
  if (!dir || !isAbsolute(dir)) throw new Error('Usage: node main.mjs <absolute-profile-directory>')
  process.env.DSH_HOME = join(dir, '.dsh')
  process.env.DSH_AGENTS_HOME = join(dir, '.agents')
  process.env.DSH_TELEMETRY_DISABLED = '1'
  const { start } = await import('./runtime.mjs')
  return start(dir, stop, signal)
}

async function handle(line) {
  let id = null
  try {
    const request = JSON.parse(line)
    if (!isRecord(request) || !(typeof request.id === 'string' || Number.isSafeInteger(request.id))) {
      throw new Error('Request id must be a string or safe integer')
    }
    id = request.id
    if (!ctx && !startupError) {
      try {
        ctx = await initialize()
      } catch (error) {
        startupError = error instanceof Error ? error : new Error(String(error))
        console.error(startupError)
      }
    }
    if (startupError) throw startupError
    const result = await dispatch(ctx, request.method, request.params, signal)
    return JSON.stringify({ id, result })
  } catch (error) {
    return JSON.stringify({ id, error: error instanceof Error ? error.message : String(error) })
  }
}

try {
  for await (const line of input) {
    if (signal.aborted) break
    if (!line.trim()) continue
    const response = await handle(line)
    if (signal.aborted) break
    await new Promise((resolve, reject) => write(`${response}\n`, error => error ? reject(error) : resolve()))
  }
} catch (error) {
  console.error(error)
  stop(1)
} finally {
  stop()
  await ctx?.fiber.dispose()
}
