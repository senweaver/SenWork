// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

import type { WorkTopicId } from '../stores/workTopicStore'

const VIDEO_HINT = /\b(视频|短片|动画|video|clip|animation)\b|视频|短片|动画/i
const AUDIO_HINT = /\b(配音|语音|朗读|音乐|audio|voice|speech|music)\b|配音|语音|朗读|音乐/i
const IMAGE_HINT = /(生成|画|绘制|出图|图片|海报|插画|照片|头像)|(\b(generate|draw|paint|image|poster|illustration|photo|avatar)\b)/i

export function inferMediaSurface(request: string): 'image' | 'video' | 'audio' {
  if (AUDIO_HINT.test(request) && !VIDEO_HINT.test(request)) return 'audio'
  if (VIDEO_HINT.test(request)) return 'video'
  return 'image'
}

export function buildMediaDirective(
  topic: WorkTopicId,
  request: string,
  surfaceHint?: string | null,
): string | null {
  if (topic === 'perm_media') {
    const hinted = surfaceHint === 'video' || surfaceHint === 'audio' || surfaceHint === 'image'
      ? surfaceHint
      : null
    const surface = hinted ?? inferMediaSurface(request)
    return [
      '[Media generation mode] The user is in the image & video topic of SenWork and wants a real media file produced directly from this request.',
      `- Call the \`media_generate\` tool with surface "${surface}" (use "audio" only when the request is clearly about voice, speech or music) and a rich prompt derived from the request.`,
      '- Choose the aspect ratio and duration from the request; when unspecified use 16:9 for video and 1:1 for image.',
      '- If no model is named, use the default configured image-generation or video-generation model; if no such model is configured, tell the user which provider/model type to configure in Settings → Providers instead of fabricating an image.',
      '- Report the saved file paths and show the result; do not answer with only text when the user asked for an image or video.',
    ].join('\n')
  }
  if (topic === 'design_services') {
    return [
      '[UI/UX design mode] The user is in the UI/UX topic of SenWork and wants a visual design delivered directly from this request.',
      '- For a visual design (screen mockup, interface, poster, layout), call the `media_generate` tool with surface "image" and a rich prompt derived from the request so a real UI/UX image is generated; when the user needs an interactive prototype, also deliver a self-contained HTML page.',
      '- If no image-generation model is configured, say which provider/model type to configure in Settings → Providers instead of fabricating an image.',
      '- Report the saved file paths and present the generated design.',
    ].join('\n')
  }
  if (!IMAGE_HINT.test(request)) return null
  const surface = inferMediaSurface(request)
  const wanted = surface === 'image' ? 'image-generation' : surface === 'video' ? 'video-generation' : 'audio-generation'
  return [
    '[Direct media request] The user asked for media inside the Work scene.',
    `- Call the \`media_generate\` tool with surface "${surface}" to produce a real file; do not reply with a text-only description when a generated image or video was requested.`,
    `- If no ${wanted} model is configured, tell the user which provider/model type to configure in Settings → Providers.`,
    '- Report the saved file paths and show the result.',
  ].join('\n')
}
