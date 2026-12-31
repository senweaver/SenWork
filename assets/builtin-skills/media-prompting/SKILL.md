---
name: media-prompting
description: Write strong prompts for image, video and speech generation with media_generate, pick the right model and aspect ratio, and iterate on results (edits, image-to-video, consistent characters and products).
---

# Media prompting with media_generate

Use this guide whenever the user wants images, posters, product photos, illustrations, short videos, voice-overs or music.

## 1. Pin down the brief

Before generating, make sure you know (ask in one batched question only if it matters and is missing):

- Purpose and placement: social post, poster, e-commerce main image, slide background, ad, storyboard frame.
- Subject and must-have elements, including any text that must appear in the image.
- Style: photographic, 3D render, flat illustration, ink wash, anime, cinematic, minimal.
- Format: aspect ratio (`1:1` social and avatars, `16:9` slides and video, `9:16` stories and short video, `4:3`/`3:4` posters and print), video length, voice and language for speech.

## 2. Pick the surface and model

- `surface=image` for stills, `surface=video` for clips, `surface=audio` for speech (`audio_kind=speech`), sound effects (`sfx`) or music (`music`).
- Use the model the user names. Otherwise leave `model` empty to use the configured default for that surface.
- Text rendering inside images works best with models that are strong at typography (for example Qwen-Image, Seedream 4.0, gpt-image-1); keep in-image text short.
- Chinese-language aesthetics, calligraphy and Chinese text: prefer Chinese providers (Bailian Wanx or Qwen-Image, Volcengine Seedream, Kling, Zhipu CogView) and write the prompt in Chinese.
- Video: text-to-video for scenes from scratch; image-to-video (`source_image`) when you already have the key frame or product shot and need motion with consistent identity.

## 3. Write the prompt

Structure an image prompt as: subject + action/pose + setting + composition and camera + lighting + style and medium + color palette + mood + quality cues + exact text to render (in quotes).

Example: `A ceramic pour-over coffee kettle on a walnut counter, three-quarter view, shallow depth of field, soft morning window light from the left, warm neutral palette with sage green accents, minimal Scandinavian product photography, crisp detail, headline text "Slow Mornings" in a thin serif at the top`.

For video add: shot type (close-up, wide, aerial), camera movement (slow dolly-in, pan left, handheld, static), subject motion, pacing, and how the clip starts and ends. Keep one continuous action per 5-10 second clip.

For speech: pass the exact script as the prompt; add punctuation for natural pauses, spell out numbers and abbreviations the way they should be read, and pick a `voice` that matches the brand and language.

Avoid: contradictory styles, lists of unrelated objects, negative phrasing the model cannot act on, real people's likenesses without consent, trademarked characters, and brand logos the user does not own.

## 4. Generate and iterate

- Images: start with `count=2` to `4` variants for open-ended briefs, then refine the chosen one.
- Edits: pass the chosen file as `source_image` with an instruction prompt ("replace the background with a sunlit beach, keep the product unchanged"); add a `mask` (white = repaint) for local edits; `fidelity=high` keeps untouched areas faithful.
- Consistency across a series: reuse the same subject description, palette and style words verbatim, and use the previous output as `source_image` when the model supports editing.
- Put files where they belong with `output_dir` (for example a deck's `assets` folder) and give them meaningful `filename` stems.
- Always show the user the final prompt you used and every saved path; results also appear in the library gallery.

## 5. Quality check before delivering

- Does the result match the brief (subject, format, text spelled correctly)?
- Any artifacts: extra fingers, warped text, broken geometry, watermark-like noise? Regenerate or edit them away.
- For commercial use, remind the user to check the provider's licensing terms.
