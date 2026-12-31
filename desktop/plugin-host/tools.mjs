import { randomUUID } from 'node:crypto'

export function isRecord(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

function descriptor(tool) {
  const { name, description, parameters, inputSchema = parameters } = tool
  if (typeof name !== 'string' || !name.trim() || !isRecord(inputSchema)
      || (inputSchema.type !== undefined && inputSchema.type !== 'object')) {
    throw new Error(`Invalid DSH tool schema: ${name}`)
  }
  return { name, description: description ?? '', inputSchema: { ...inputSchema, type: 'object' } }
}

async function contentBlock(ctx, block) {
  if (block?.type === 'text' && typeof block.text === 'string') {
    return { type: 'text', text: block.text }
  }
  if (block?.type === 'image' && block.attachment && !block.offloaded) {
    const attachments = ctx.get('attachments')
    if (attachments) {
      const { data, ref } = await attachments.readImage(block.attachment)
      return { type: 'image', data: Buffer.from(data).toString('base64'), mimeType: ref.mediaType }
    }
  }
  if (['image', 'audio'].includes(block?.type) && typeof block.data === 'string'
      && typeof (block.mimeType ?? block.mediaType) === 'string') {
    return { type: block.type, data: block.data, mimeType: block.mimeType ?? block.mediaType }
  }
  if (block?.type === 'resource' && block.resource?.uri) return block
  if (block?.type === 'resource_link' && block.uri && block.name) return block
  return { type: 'text', text: typeof block === 'string' ? block : JSON.stringify(block) }
}

async function mcpResult(ctx, result) {
  if (!isRecord(result)) throw new Error('Missing DSH execution result')
  const content = []
  for (const block of Array.isArray(result.content) ? result.content : [result.content]) {
    if (block !== undefined) content.push(await contentBlock(ctx, block))
  }
  if (!content.length) {
    const fallback = result.error?.message ?? result.value ?? result.structuredContent ?? result.error
    if (fallback !== undefined) content.push({ type: 'text', text: typeof fallback === 'string' ? fallback : JSON.stringify(fallback) })
  }
  const structuredContent = result.structuredContent ?? result.value
  return {
    content,
    isError: Boolean(result.isError),
    ...(!result.isError && isRecord(structuredContent) ? { structuredContent } : {}),
  }
}

export async function dispatch(ctx, method, params, signal) {
  if (method === 'http/routes' || method === 'http/request') {
    const webServer = ctx.get('webServer')
    if (!webServer) throw new Error('The profile does not provide ctx.webServer')
    if (method === 'http/routes') return { routes: webServer.listRoutes() }
    return await webServer.handleRequest(params)
  }
  const tools = ctx.get('tools')
  if (!tools) throw new Error('The profile does not provide ctx.tools')
  const legacy = typeof tools.schemas === 'function' && typeof tools.setRoot !== 'function'
  if (method === 'tools/list') {
    if (legacy) return { tools: tools.schemas().map(descriptor) }
    const { projectToolSchema } = await import('@deepseek-ai/dsh-tools')
    return { tools: tools.getAll().map(tool => descriptor(projectToolSchema(tool, true))) }
  }
  if (method !== 'tools/call') throw new Error(`Unknown method: ${method}`)
  if (!isRecord(params) || typeof params.name !== 'string' || !params.name.trim()) {
    throw new Error('tools/call requires a tool name')
  }
  const { name, arguments: args = {} } = params
  if (!isRecord(args)) throw new Error('Tool arguments must be an object')
  const id = randomUUID()
  if (legacy) {
    if (!tools.schemas().some(schema => schema.name === name)) throw new Error(`Unknown tool: ${name}`)
    return mcpResult(ctx, await tools.execute({ name, arguments: args, callId: id, signal }))
  }
  if (!tools.get(name)) throw new Error(`Unknown tool: ${name}`)
  const call = { type: 'tool-call', id, name, arguments: JSON.stringify(args) }
  const batch = await tools.execute({ calls: [call], signal })
  return mcpResult(ctx, batch.results.find(entry => entry.callId === id)?.result)
}
