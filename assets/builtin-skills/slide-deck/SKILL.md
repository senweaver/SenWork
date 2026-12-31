---
name: slide-deck
description: Build presentation-grade PowerPoint decks as structured spec files that deck_compile turns into an editable deck.pptx (themes, layouts, KPI cards, timelines, tables, speaker notes).
---

# Slide deck (editable PPTX through deck_compile)

Produce a presentation-grade deck as STRUCTURED SPEC FILES that the `deck_compile` tool compiles into a real, editable `deck.pptx` (pure OOXML: text stays text, shapes stay shapes). Never write HTML for a deck. After a clean compile the deck is added to the user's library with a slide-by-slide preview.

Unless the user says otherwise: 8-12 slides, 16:9, balanced density, subtle transitions, speaker notes only when the user asks for them or will present live.

## File layout (HARD)

Each deck lives in its own directory `.senweavercoding/decks/<deck-id>/` inside the workspace, where `<deck-id>` is a short kebab-case subject such as `q3-business-review`. Earlier decks stay untouched in sibling directories.

- `<deck dir>/deck.json`: the manifest with title, theme, options and the ordered slide id list.
- `<deck dir>/slides/<id>.json`: one file per slide; `<id>` is zero-padded order plus a kebab subject, e.g. `01-cover`, `02-agenda`, `05-market-size`.
- `<deck dir>/assets/*.png`: generated imagery, only when image generation is available (`media_generate ... output_dir=<deck dir>/assets`).

Never write `render.json`, `compile-report.json` or `deck.pptx` yourself; the compiler owns them.

## Subject fidelity (HARD)

The user's brief defines WHAT the deck is about; the narrative arc only shapes HOW it is structured. Build the deck for exactly the subject in the brief. Never substitute an invented company, product or dataset, and never ask the user to pick another topic when the brief names one. If an arc does not fit the subject, adapt the arc. Ask a question only when the brief has no identifiable subject at all.

## Staged production protocol (MANDATORY)

1. Outline plan, before touching any file. Post the complete per-slide plan in chat: for every slide give its id, the layout from the layout library, an assertion-style title, the exact key points it will carry (each point <= 50 characters) and its imagery plan when image generation is available. The cover stays minimal: title, subtitle, presenter or date. The plan is the content contract: every promise must land on its slide, nothing dropped, nothing substituted.
2. Manifest and cover. Write `<deck dir>/deck.json` (title, theme, aspect, footer, pageNumbers, transition and the full `slides` id list from the plan) and `<deck dir>/slides/01-cover.json` with `file_write`.
3. Slides in batches. Write the remaining slide files with `file_write`, 2-4 slides per batch, following the plan slide by slide. The planned title and points appear verbatim or tightened, never replaced. Density budgets: minimal = one dominant statement or number per slide, <= 20 words; balanced = <= 5 points, <= 45 words; detailed = structured content <= 90 words, still one idea per slide.
4. Compile and close. Run `deck_compile` with `dir` set to the deck directory. Fix EVERY P0 finding and write any pending slide files it reports, re-running until clean. Finish with a short summary naming `<deck dir>/deck.pptx` and the slide count.

## deck.json reference

```json
{
  "title": "deck title",
  "aspect": "16:9",
  "theme": "business-simple",
  "footer": "short footer text",
  "pageNumbers": true,
  "transition": "subtle",
  "palette": { "accent": "#FF6A00" },
  "fonts": { "heading": "Font Name", "body": "Font Name" },
  "slides": ["01-cover", "02-agenda"]
}
```

- `aspect`: `16:9` or `4:3`.
- `transition`: `none` (hard cuts), `subtle` (gentle fade) or `cinematic` (fade through black).
- `theme` ids: business-simple, tech-modern, academic-formal, creative-fun, minimalist-clean, luxury-premium, nature-fresh, gradient-vibrant, swiss-editorial, dark-keynote, ink-wash, china-red, magazine-editorial, data-insight, sunset-warm, mono-noir, bento-grid, neo-brutalist, crimson-report, teal-breeze, violet-haze, morandi-duotone, jade-serif, cocoa-gold, scroll-antique, powder-azure.
- `palette` and `fonts` are optional overrides; set them only when the brief demands brand colors or fonts, otherwise trust the theme. Footer and page numbers are rendered automatically on body slides.

## Slide file reference

```json
{ "layout": "<layout id>", "background": {}, "notes": "speaker notes", "blocks": [] }
```

- `background` (optional, default = theme background): `{"color": "<token|#hex>"}`, `{"gradient": ["#from", "#to"], "angle": 135}` or `{"image": "assets/cover.png"}` (the file must exist).
- Colors everywhere accept palette tokens (background, surface, text, muted, accent, accent2, hairline, onAccent) or raw hex. Prefer tokens so the theme stays coherent.
- Geometry: the stage is 1920x1080 logical pixels for 16:9 (1440x1080 for 4:3). Place each block either with `"slot": "<name>"` (the layout's predefined area, preferred) or an explicit `"frame": {"x":, "y":, "w":, "h":}`. Keep >= 120px safe margins when using frames.

Block types (every block needs a stable kebab-case `id` unique within the slide):

1. text: `{"id":, "type": "text", "slot"|"frame":, "role":, "text": "line\nline2"}` or rich `{"runs": [{"text": "key ", "color": "accent", "bold": true}, {"text": "insight"}]}`. Roles preset size, weight and color: display (cover and ending hero), title, subtitle, heading, body, caption, number (big stat), label (kicker or eyebrow), quote. Optional overrides: size (px), bold, italic, color, align (left|center|right), valign (top|middle|bottom), lineSpacing, font ("heading"|"body").
2. bullets: `{"id":, "type": "bullets", "slot": "body", "items": ["point", {"text": "sub point", "level": 1}, {"text": "key point", "bold": true, "color": "accent"}]}`; <= 6 items, each <= 50 characters; optional size, gap, marker.
3. image: `{"id":, "type": "image", "frame":, "src": "assets/x.png", "fit": "cover"|"contain", "radius": 16}`; `src` is relative to the deck directory and the file MUST exist.
4. shape: `{"id":, "type": "shape", "frame":, "shape": "rect"|"roundRect"|"ellipse"|"line", "fill": {"color": "surface", "alpha": 0.9}, "stroke": {"color": "hairline", "width": 1, "alpha": 1}, "radius": 16}`. Use it for panels behind grouped content, divider lines, KPI cards, simple bar-chart bars and decorative geometry. Layer order = array order: paint panels BEFORE the text that sits on them.
5. table: `{"id":, "type": "table", "frame":, "columns": [2,1,1], "rows": [["Header","Q1","Q2"],["Revenue","1.2M","1.8M"]], "headerRow": true, "size": 28}`; <= 8 rows, <= 5 columns.

## Layout library (compose, never monotonize)

- cover (slots: kicker, title, subtitle, meta): minimal, maximum impact.
- agenda (kicker, title, body): numbered agenda as bullets or text lines.
- section (number, title, subtitle): oversized section number, a distinct visual moment.
- content (title, body, visual): default body slide, points left, visual or panel right.
- two-col (title, left, right): comparison, before/after, text plus text.
- data (title, body, visual): takeaway plus numbers; put a table or a KPI shape-and-number composition in `visual`.
- quote (quote, attribution): testimonial or thesis statement.
- image-full (image, caption): full-bleed visual moment, only with a real image.
- ending (title, subtitle, meta): close with the ask or contact.
- cards-3 (title; card-1..3 panel areas; card-N-label, card-N-title, card-N-body): three parallel points as cards. Paint a roundRect surface shape on each `card-N` slot FIRST, then put the label, title and body text in the matching inner slots.
- cards-4 (title; card-1..4 panels; card-N-title, card-N-body): a 2x2 grid for four parallel points, same panel-then-text discipline.
- timeline (title; axis; step-1..4 -label/-title/-body): horizontal milestones. Draw ONE line shape on the `axis` slot plus a small accent dot (ellipse, frame about 24x24 centered on the axis at each step's x), then fill each step's label (date or phase), title and body slots. For 3 steps use the first three step slots.
- kpi (title; kpi-1..3 panels; kpi-N-label, kpi-N-value, kpi-N-caption): three KPI cards with a surface panel per `kpi-N`, the metric name in label, the big number in value and its meaning in caption.

Vary layouts: never run the same body layout more than twice in a row. Match the layout to the point count: 1 idea = content or quote; 2 ideas = two-col; 3 parallel ideas = cards-3 (or kpi for metrics); 4 = cards-4, or timeline when sequential. When a slide's plan carries 5-6 parallel items, SPLIT it into two slides of 3+3 (7-8 = 4+4; 9+ = three slides) instead of shrinking text; continuation slides reuse the title with a "(2/2)" style suffix. Fully custom slides from shape plus number or text blocks on explicit frames are fine when no archetype fits.

## Content and typography craft (non-negotiable)

- One idea per slide. The headline is an assertion that states the takeaway (<= 12 words, <= 24 CJK characters); evidence lives in the body.
- Respect the 6x6 guideline for bullets; prefer card, table and number structures over bullet walls.
- Use `number` blocks for key stats: a big number beats a sentence. Content is realistic and derived from the brief; never lorem ipsum, never invented metrics presented as fact.
- Accent discipline: at most 2-3 accent-colored moments per slide; body copy stays in `text`.
- Speaker notes: when requested, write real delivery notes (timing cues, emphasis, transitions) in every slide's `notes`, not repeats of the slide text.

## Visual style

Pick the theme that best fits the subject and audience, declare it in the outline plan and keep EVERY slide on it: token usage, composition and imagery. Cross-slide consistency beats per-slide novelty: one palette and one type system for the whole deck.

## Imagery

- When `media_generate` is available and the user did not ask for a text-only deck: generate atmospheric backgrounds for the cover and section slides with `media_generate surface=image output_dir=<deck dir>/assets` BEFORE writing the slide file that references them. Build each prompt from the theme (palette, mood, materials) plus the slide subject so all images share one family. Generate one image per call; if ANY call fails or stalls, stop generating and fall back to shape and typography compositions immediately. Imagery must never block deck completion.
- Otherwise never reference image files; build visual moments from shapes, oversized numbers and typography.

## Targeted edits (existing deck)

Change only the relevant files: a slide lives in its own `slides/<id>.json`; deck-wide settings live in `deck.json`. To add a slide, write the new slide file AND insert its id into the manifest `slides` array. Keep block ids stable. After any edit run `deck_compile` and fix every P0.

## Narrative arcs by deck type (default slide plans, adapted to the brief)

- pitch: hook, problem, solution, why now, market size (TAM/SAM/SOM), product, traction, business model, competition matrix, team, financial projections, ask and use of funds.
- product: positioning, customer pain, benefit-led feature walkthrough, product visuals, social proof, pricing, roadmap, call to action.
- case study: client and context, challenge, approach, execution highlights, quantified before/after results, testimonial, lessons learned.
- strategy: executive summary, context and market shift, diagnosis, strategic options, recommendation, roadmap and milestones, resources and risks, decision ask.
- sales: customer pain, cost of inaction, solution value map, proof, offer and pricing, implementation plan, next steps.
- report: key findings first, method and data sources, one metric deep-dive per slide, insights, recommendations, appendix.
- training: learning objectives, agenda, concept modules (explain, example, practice), recap and knowledge check, resources.
- academic: research question, background and related work, methodology, results, discussion, conclusion and limitations, future work, Q&A.
- review: objectives recap, results vs targets scorecard, what went well, what fell short, root causes, action items, next-period plan.
- all-hands: wins and highlights, metrics dashboard, team updates, strategy reminder, announcements, recognition, Q&A.
- keynote: cold-open hook, one big idea, three supporting acts woven with stories and data, reveal or demo moment, vision, a close that echoes the hook.
- portfolio: identity intro, skills snapshot, one project per slide (problem, role, outcome), process showcase, testimonials, contact.
