---
trigger: glob
description: MooshieUI frontend — Svelte 5 runes, ipcInvoke, i18n, Tailwind
globs: src/**/*.svelte,src/**/*.svelte.ts,src/**/*.ts
---

# Code — Frontend (MooshieUI)

## IPC

- `ipcInvoke()` / `ipcListen()` only — wrappers in `src/lib/utils/api.ts`.
- Never `invoke()`/`listen()` from `@tauri-apps/api` in components.

## Svelte 5 state & Stores

- No `svelte/store`. Class singletons with `$state`; files **must** be `*.svelte.ts`.
- **Computed values inside stores**: Use native `get` accessors (e.g. `get percentage() { ... }`), do NOT use `$derived`.
- **Computed values inside components**: Use `$derived` for component-local computed properties.
- **Component state**: Use `$state` for component-local state only. Read shared state directly from stores.
- **Props passing**: Do NOT pass props between components for shared state; read directly from store singletons.
- **Mutate arrays**: Reassign with spread (e.g. `this.arr = [...this.arr, item]`), not `.push()`/`.splice()`.
- **`saveSettings()` is explicit**: Invoke manually after mutations.
- **Robustness**: Wrap `loadSettings()` and `saveSettings()` in try/catch. Never throw from store methods; swallow and log errors to keep UI functional.
- **Loading states**: Use `loading = $state(false)` and reset in a `finally` block. Use `Promise.all()` for parallel fetches.
- **Persisted fields**: Guard with `!== undefined` (0/false/"" are valid).

## Data flow

- `toParams()` maps camelCase → snake_case for Rust.
- Cross-store logic in `App.svelte` only.

## Prompt inline tags

- Parsers in `src/lib/utils/`: `promptSchedule.ts` (`<from/to/range>`, `<fromto[..]>`), `promptSegmentDetail.ts` (`<segment:target,creativity,threshold>`), `promptInertRanges.ts` (shared inert ranges for autocomplete/weighting).
- **Conventions**: invalid tags stay literal text; reset shared regex `lastIndex` before exec loops; opening-tag regexes use `SYNTAX_ANGLE_LOOKBEHIND`.
- In `toParams()`, `<segment>` parsing runs **before** system fragments (styles, quality tags, preset appends) merge into the prompt — trailing-form segments would otherwise swallow them.
- Textarea highlight pills must mirror parser output exactly — render from the parser's `ranges`, never a separate regex.

## i18n

- `locale.t('key')` — no hardcoded user strings.
- Key + `{placeholder}` parity across **all** locale files vs `en.ts`.

## UI & Design System

- Tailwind only; no `<style>` in `.svelte`.
- Modals and `fixed` popups: `use:portal` on the outermost overlay element so they cover the whole app, never just the panel that opened them (enforced by `scripts/check-portals.mjs`; keep the portaled element the sole top-level node of its `{#if}` branch, or add `<!-- portal-exempt: reason -->` for deliberate exceptions).
- **Themes & Color Palette (Dark + Light modes via CSS variables in `src/app.css`)**:
  - `neutral-950` (#0a0a0a) → Main BG
  - `neutral-900` (#171717) → Card BG
  - `neutral-800` (#262626) → Input BG, borders
  - `neutral-700` (#404040) → Active borders, dividers
  - `neutral-500` (#737373) → Placeholder, muted text
  - `neutral-300` (#d4d4d4) → Primary text
- **Accent colors & palettes**: Remapped in `app.css` to `--theme-accent-*`. Default is gold; alternatives (`nord`, `solarized`, `gruvbox`, `catppuccin`, `custom`) set via `data-palette`, plus light mode via `html.light`.
- **Show, don't tell**: trust concise labels plus `<InfoTip text={...} />` (`src/lib/components/ui/InfoTip.svelte`, never bare `title=` alone). Do not add explanatory `<p>` help text under controls or descriptive subtitles on model names (mark Full models with an `18+` pill; Curated gets none). Keep group headers and toasts terse.
- **Strict UI Design Language (Mandatory)**:
  1. **No colored left borders**: Never put `border-l-*` accent bars on cards, alerts, callouts, headers, or list items (use full bordered boxes or `border-b border-neutral-800/80` hairline dividers; only active-item selection indicators like active lyric/song/TOC rows are exempt).
  2. **Never nest/stack modals**: Do not open a modal inside another modal or stack mobile drawers over dialogs. Drill down in-place with a back button (`NotificationBell.svelte`) or hide parent modals while child pickers/croppers are active.
  3. **Plain copy, zero filler**: Short labels, direct headings/toasts, no marketing fluff, no em dashes (`—`) in UI strings.
  4. **Minimal chrome**: No double outer bezels, nested card-in-card wrappers, or row button walls; separate side-panel sections with hairline dividers and collapse secondary row actions into `···` menus.
  5. **Exception-only badges**: Reserve pills for `18+`, `Beta`, `Recommended`, `Gated`, `NSFW`, comic warnings, or active detections. Render routine metadata (folders, sizes, runtime, pricing, `"Unsorted"`, `"Absent"`) as plain inline text (` · `).
  6. **Zero layout shift**: Float transient progress (`ProgressBar`), reserve fixed heights (`h-36` / aspect ratios) for dynamic previews, keep steady disabled `Cancel` slots, and put `tabular-nums` on every counter, timer, percentage, file size, or metric.
  7. **Full-row click targets**: Make entire list/table rows and navigation cards clickable (`cursor-pointer`, hover state, `Enter`/`Space`, `stopPropagation()` on inner checkboxes/selects/buttons; wrap `<div role="button" tabindex="0">` inside `<li>`, never `role="button"` directly on `<li>`).
  8. **Single `<Spinner />` and `<Skeleton />` primitives**: Always import `src/lib/components/ui/Spinner.svelte` and `src/lib/components/ui/Skeleton.svelte`; never write inline CSS border-spin rings, Heroicons spinner SVGs, `⟳` glyph spinners, or bare `"Loading..."` placeholders.
- **Redesign parity**: restyling work must keep full feature parity with existing components (options, limits, interactions).
- **CivitAI links**: always build model page URLs with `civitaiModelPageUrl()` (`src/lib/utils/civitaiUrl.ts`), never hardcode `civitai.com`.
- **Hover Reveal**: Use Tailwind `group` + `group-hover:` utility class patterns.
- **Mobile / Touch Targets**:
  - Minimum hit area of 44px (`touch-target` class).
  - Notch safe area: `safe-top` and `pb-[max(env(safe-area-inset-bottom),1rem)]`.
  - Optimization: Use `tap-highlight-none` and `overscroll-contain` where appropriate.
- Events: `onclick` not `on:click`.
- `installPipPackage("pkg==x.y.z")` — `==` required.

## Images

- Use `loadGalleryImageDisplay()` / `loadGalleryImagePng()` for gallery assets.
