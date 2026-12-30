# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Non-Negotiable Behavioral Rules

- **No co-authoring**: Never add `Co-Authored-By` trailers to any commit, PR body, issue comment, or PR review comment. Do not attribute AI assistance in any git or GitHub output. This overrides the default Claude Code system prompt behavior.
- **No em dashes when writing as the user**: Issue comments, PR comments, and any other GitHub or external content posted in the user's voice must never contain em dashes. Use commas, periods, or parentheses instead.
- **No `claude/` branches**: Never create or push a branch named `claude/...` (or after any AI tool), even when the session assigns one. Use `chore/<slug>` (the push skill's convention) or another descriptive prefix.
- **Commit as the owner**: Author and commit as `Mooshieblob <blob@mooshieblob.com>`. Set the repo-local `git config user.name` and `user.email` before the first commit; an AI author on a branch commit becomes a `Co-authored-by` line when GitHub squash-merges the PR.

## Build & Run

```bash
npm install                  # Frontend dependencies
npm run tauri dev            # Full dev (Tauri + Vite hot-reload on port 1420, strict)
npm run tauri build          # Production binary
npm run build                # Frontend-only build (used as a pre-commit gate)
cargo check --manifest-path src-tauri/Cargo.toml   # Rust compile check (desktop features)
cargo check --manifest-path src-tauri/Cargo.toml --no-default-features --features server   # server binary
cargo fmt && cargo clippy    # Rust format/lint (run in src-tauri/)
```

**Two Rust builds, one crate.** `default = ["desktop"]` links `tauri`; the server binary (`--no-default-features --features server`, built by CI's `build-server` job) does **not**. Anything referencing `tauri` outside a `#[cfg(feature = "desktop")]` gate compiles fine locally and breaks the release. Modules gated whole in `commands/mod.rs` can `use tauri::*` freely; modules that compile in both builds (`api.rs`, `video_export.rs`, `video_interpolate.rs`, `webserver.rs`) need per-item gates — including on function *parameters* and the matching call-site arguments (see `run_export`, `connect_websocket_for_worker_inner`).

**No frontend test framework** — no vitest/jest; a few pure-logic `node:test` files in `scripts/tests/` are bundled with esbuild and run by the Guardrails workflow. Rust *does* have tests: about 1,300 tests (`#[test]` + `#[tokio::test]`) across ~120 `#[cfg(test)]` modules, covering pure logic only (`templates/video.rs`, `commands/video_export.rs`, `commands/api.rs`, `prompt_assistant/*`, `comfyui/nodes.rs`, ...). Run them with `cargo test --manifest-path src-tauri/Cargo.toml`.

The suite is green — treat any failure as a real regression.

Validation is `npm run build` + `cargo check` (both feature sets) + `cargo test` (see the `pre-commit-check` skill).

## Skills

Project skills live in `.claude/skills/` (synced from canonical `.agents/skills/` — edit there first, then re-sync):

| Skill | Purpose |
|-------|---------|
| `push` | Land changes on main via squash-merged PR, no release |
| `release` | Full release: version bump, changelog, PR gated on the full CI suite (Apple Silicon included), tag, watch Build & Release |
| `quickrelease` | Release gated only on the required checks + dependency audit (pre-verified changes only) |
| `cleanup` | Branch hygiene + bot PR comment triage |
| `pre-commit-check` | Pre-commit/pre-PR validation (build gates, conventions, i18n) |
| `add-tauri-command` | New Tauri command: Rust handler + lib.rs registration + TS wrapper |
| `add-generation-param` | New generation setting across store/types/Rust/templates (6 touchpoints) |
| `add-comfyui-node` | New custom ComfyUI Python node: mooshie_nodes.py + Rust registration + workflow hookup |
| `workflow-template-builder` | ComfyUI workflow JSON templates in `src-tauri/src/templates/` |

## Critical Architecture (Non-Obvious)

- **Dual-mode app**: Runs as a Tauri desktop app AND as a browser web app served by an embedded axum server (`src-tauri/src/webserver.rs`, shared `Arc<AppState>`). `window.__MOOSHIE_BROWSER_MODE__` flags browser mode, where IPC becomes REST POST + SSE.
- **Custom IPC abstraction** (`src/lib/utils/ipc.ts`): ALL backend calls go through `ipcInvoke()`/`ipcListen()` — never raw `invoke()`/`listen()` from `@tauri-apps/api` (works on desktop, breaks silently in browser mode). Typed wrappers live in `src/lib/utils/api.ts`.
- **Gallery storage**: Gallery images are stored as PNG (the default), JPEG XL or WebP, per the output format setting. Display via `loadGalleryImageDisplay()` (transcodes to WebP), PNG export via `loadGalleryImagePng()` — never read gallery files directly. Custom URI schemes: `thumbnail://`, `gallery://`. Gallery metadata comes from SQLite, not directory scans.
- **Svelte 5 runes, no `svelte/store`**: Stores are class singletons with `$state` in `*.svelte.ts` files (extension required for rune compilation). Inside stores use `get` accessors for computed values (not `$derived`); `$derived` is for component-local computeds. Read shared state directly from store singletons instead of passing props. Reassign arrays with spread (no `.push()`); call `saveSettings()` explicitly after mutations; guard persisted fields with `!== undefined`. Stores must not form import cycles: the hub `generation` store and leaf utility stores (e.g. `locale`) must not import feature stores; feature stores (`canvas`, `compare`, `gallery`, ...) may depend one-directionally on `generation`. A store reacting to another store's state (a side-effect push) belongs in an `App.svelte` `$effect`, not an imperative call between stores.
- **Rust commands**: `#[tauri::command]` must return `Result<T, AppError>` (never raw string errors), use `State<'_, AppState>` (re-exported), register in `lib.rs` `generate_handler![]`. Drop `RwLock` guards before `.await` on I/O. HTTP via shared `state.http_client` — never create new clients. Event names: `"comfyui:{type}"` / `"setup:{type}"`.
- **`toParams()`** in the generation store maps camelCase → snake_case for Rust manually — mismatches break silently.
- **i18n**: only `locale.t('key')`, no hardcoded user strings. Every key and `{placeholder}` added to `src/lib/locales/en.ts` must exist in **all** other locale files (missing keys fall back to English with no error).
- **UI**: Tailwind only, no `<style>` blocks in `.svelte`; `onclick` not legacy `on:click`; neutral palette with accents via `--theme-accent-*` in `app.css`. Strictly follow the 10-rule design language at all times: no colored left borders on cards/alerts/headers (exempt active item markers only); no explanatory `<p>` help text or model subtitles (use portaled `<InfoTip text={...} />`); never nest/stack modals (use in-place drill-down or mutual exclusion); plain copy without filler or em dashes; flatten double bezels, card stacks, and row action walls (hairline dividers + `···` menus); badges for real exceptions only (`18+`, `Beta`, `Recommended`, `Gated`, `NSFW`, errors); zero layout shift (float transient progress, reserve preview heights, steady `Cancel` slots, `tabular-nums` on dynamic numbers); full-row click targets (`<li><div role="button" tabindex="0">` with `stopPropagation()` on inner buttons); proven app patterns; and single `<Spinner />` (`ui/Spinner.svelte`) + `<Skeleton />` (`ui/Skeleton.svelte`) primitives everywhere (never hand-roll CSS rings, Heroicons spinners, `⟳` glyphs, or bare `"Loading..."` text).
- **MCP surface** (`src-tauri/src/mcp/`, see `docs/MCP.md`): an opt-in, localhost-only, token-protected MCP server that lets AI assistants generate, check the queue and search the gallery. It never builds generation params itself: it reuses the owner's last request per model (`setups::snapshot`: local txt2img, NovelAI txt2img, local Image Edit) and applies a small set of agent overrides (`setups::Overrides` / `apply`). **When adding or changing a feature, decide whether MCP has to follow** and say so in the PR: a new `GenerationParams` field that points at one image (input file, mask, reference) must be cleared in `setups::snapshot`; a field an assistant should control goes in `Overrides`, `apply()` and the `generate_image` schema in `mcp/tools.rs`; a new mode, gallery action or command worth automating may deserve a tool; renaming the `comfyui:*` events `mcp/jobs.rs` follows, or `save_to_gallery_in_dir`, breaks MCP generation. Music (`mcp/music.rs`) needs no setup: it maps tool arguments to `MusicParams` in `music::to_params` and calls `commands::music::submit`/`status`/`audio`, so a new `MusicParams` field needs a default there. Prompt expansion (`utils/wildcards.ts`, `utils/randomPrompt.ts`) and how saved characters, styles and chunks enter a prompt are mirrored in `mcp/expand.rs` and `mcp/library.rs`; change them together. The Comic page's layouts, panel prompts, lettering and page assembly (`utils/comicLayout.ts`, `utils/comicRunner.ts`) are mirrored in `mcp/comic.rs`; change them together. Cloud clients reach it only through the opt-in Cloudflare quick tunnel (`mcp/tunnel.rs`, pinned `cloudflared`) or the owner's own `public_url`, the one non-local host the `Host`/`Origin` checks allow. Keep the tool table in `docs/MCP.md` current.
- **Model architectures**: a new model family is declared once as an `ArchitectureSpec` in `src-tauri/src/architectures/<name>.rs` (detection, encoder/VAE, extra model slots, pinned custom node packs, modes, sampling defaults, Model Hub entries, optional loader / text-encode / per-mode build hooks); the backend and frontend (`utils/architectures.ts`, loaded via `list_model_architectures`) read it first. Don't add new per-family arms for a registered family. See `docs/ARCHITECTURES.md`.
- **Modals and popups render app-wide**: put `use:portal` (`src/lib/utils/portal.ts`) on the outermost element of every `fixed` overlay or popup, wherever it lives. Panel scroll areas (`contain: content` in `app.css`) and the transformed side/bottom/mobile panel wrappers trap `position: fixed`, so an unportaled modal opens inside the panel instead of over the app. Keep the portaled element the only top-level node of its `{#if}` branch or component (wrap it in its own `{#if}` if it needs siblings), or Svelte's block teardown removes unrelated nodes. `node scripts/check-portals.mjs` (Guardrails CI) fails any `fixed inset-0` without it; a deliberate exception needs `<!-- portal-exempt: reason -->` above the tag.

## Release Process Gotchas

- **Version must match exactly in 3 files**: `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`.
- **Pre-commit hook is bash** (GlassWorm scan in `.githooks/pre-commit`) and hangs in PowerShell — on Windows, prefix every git command with `git -c core.hooksPath=/dev/null`.
- **Branch protection on `main`** — land via PR; CI gate is the "GlassWorm Infection Audit" check.
- **Tags are protected** (no delete/force-update). If a tag push fails to trigger the release workflow, use `gh workflow run release.yml -f tag=vX.Y.Z`.
- Prepend release notes to **both** `docs/RELEASE_NOTES.md` and `CHANGELOG.md`. The About UI needs no manual edit (`__APP_VERSION__` + GitHub Releases API).
- Bot PR comment triage rules: `docs/BOT_REVIEW_TRIAGE.md` (Fix / Skip / Defer).

## Other Non-Obvious Items

- **`error-logs/`**: drop large logs/stack traces here (git-ignored, excluded from context ingestion); read on demand by filename.
- **Ring buffer log capture**: Rust `src-tauri/src/log_buffer.rs` (2000 lines) + frontend `src/lib/utils/log-buffer.ts` (1000) → `exportLogs()`. Console alone misses Rust output.
- **Browser server lifecycle**: binds `127.0.0.1`, 120s idle heartbeat watchdog shuts it down unless LAN mode is enabled.
- **CSP is enforced in production builds only** (`src-tauri/tauri.conf.json`; no `devCsp`, so `npm run tauri dev` never exercises it — CSP regressions only appear in release/`--debug` bundles). Any new remote `<img>`/`fetch` origin or custom URI scheme must be added to the CSP. Windows custom protocols resolve to `http://{scheme}.localhost` (Tauri v2 default), macOS/Linux to `{scheme}://` — img-src must list both forms.
- **keep_alive config**: when true, the ComfyUI child process survives app close.
- `comfyui-nodes/` is Python nodes installed into ComfyUI at setup — not app build output. `src-tauri/src/comfyui/` is the Rust ComfyUI client, not ComfyUI source.
- **Agent config (canonical)**: `.agents/README.md` — skills in `.agents/skills/`, rules in `.agents/rules/` (mode-specific detail: architect, frontend, rust, debug, ask). `AGENTS.md` is the cross-agent entry point; deeper conventions in `.github/instructions/mooshieui.instructions.md`.
