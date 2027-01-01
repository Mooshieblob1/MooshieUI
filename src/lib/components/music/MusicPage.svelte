<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { music } from "../../stores/music.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { comfyuiUpdate } from "../../stores/comfyuiUpdate.svelte.js";
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import {
    COMFY_PARTNER_MUSIC_MODELS,
    estimateComfyMusicUsd,
    findComfyPartnerMusicModel,
    isComfyPartnerMusicModel,
  } from "../../utils/comfyImageModels.js";
  import {
    ACE_EDIT_MODES,
    ACE_KEYSCALES,
    ACE_LANGUAGES,
    ACE_MUSIC_FLASH_DOWNLOAD_FILE,
    ACE_STEP_15_4B_ENCODER_FILE,
    ACE_STEP_15_AIO_FILE,
    ACE_STEP_15_SPLIT_TURBO_FILES,
    ACE_TIME_SIGNATURES,
    MINIMAX_MUSIC_3_FP16_DIT_FILE,
    MINIMAX_MUSIC_3_INT8_FILES,
    MUSIC_ENGINES,
    defaultDitCfgForEngine,
    engineMaxDuration,
    engineMissingNodes,
    hasFlashYue2Bridge,
    isAceStepAioCheckpoint,
    musicEngineLabel,
    normalizeAceEditMode,
  } from "../../utils/musicModels.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import Spinner from "../ui/Spinner.svelte";
  import { formatUsd } from "../../utils/openrouterUi.js";
  import { getConfig } from "../../utils/api.js";
  import { getAuthUser, isBrowserMode } from "../../utils/ipc.js";
  import { insertLyricSection } from "../../utils/musicLyrics.js";
  import { mapLlmError } from "../../utils/llmError.js";
  import type { MusicWritingTask } from "../../utils/yue2Skill.js";
  import MusicPlayer from "./MusicPlayer.svelte";
  import MusicProgress from "./MusicProgress.svelte";
  import MusicLibrary from "./MusicLibrary.svelte";
  import MusicSongDialog from "./MusicSongDialog.svelte";
  import MusicCover from "./MusicCover.svelte";
  import MusicStyleReference from "./MusicStyleReference.svelte";
  import ComfyCreditsUsage from "../generation/ComfyCreditsUsage.svelte";
  import MusicAudioStyle from "./MusicAudioStyle.svelte";
  import MusicStyleProfiles from "./MusicStyleProfiles.svelte";
  import MusicArrangement from "./MusicArrangement.svelte";
  import MusicScoreTools from "./MusicScoreTools.svelte";
  import MusicSampling from "./MusicSampling.svelte";
  import MusicEdit from "./MusicEdit.svelte";
  import MusicReview from "./MusicReview.svelte";
  import MusicVersions from "./MusicVersions.svelte";
  import { musicCover } from "../../stores/musicCover.svelte.js";

  let { userRole = "admin" }: { userRole?: string } = $props();
  const canDownload = $derived(userRole === "admin" || userRole === "moderator");
  let managedRuntime = $state(false);
  let lyricsEl: HTMLTextAreaElement | undefined = $state();
  let settingsEl: HTMLDetailsElement | undefined = $state();
  let audioStyle: MusicAudioStyle | undefined = $state();
  let preparingStyle = $state(false);
  let writing = $state<MusicWritingTask | null>(null);
  let writingError = $state("");
  let lyricsDialog: HTMLDialogElement | undefined = $state();
  let lyricsBriefEl: HTMLTextAreaElement | undefined = $state();
  let lyricsBrief = $state("");
  let useExistingLyrics = $state(false);
  let writingSequence = 0;
  let writingUndo = $state<Partial<Record<MusicWritingTask, { before: string; after: string }>>>({});
  let active = true;
  const comfyMusicSpec = $derived(findComfyPartnerMusicModel(music.params.checkpoint));
  const comfyCostUsd = $derived(
    music.isComfyPartner
      ? estimateComfyMusicUsd(music.params.checkpoint, music.params.max_duration)
      : null,
  );
  const activeEngine = $derived(music.activeEngine);
  const isYue2Local = $derived(!music.isComfyPartner && activeEngine === "yue2");
  const isFlashLocal = $derived(!music.isComfyPartner && activeEngine === "ace_music_flash");
  const isAceStep = $derived(!music.isComfyPartner && activeEngine === "ace_step_15");
  const isMinimaxLocal = $derived(!music.isComfyPartner && activeEngine === "minimax_music_3");
  const isAceAio = $derived(isAceStep && isAceStepAioCheckpoint(music.capabilities, music.params.checkpoint));
  const aceEditMode = $derived(normalizeAceEditMode(music.params.edit_mode));
  const aceEditMissingNodes = $derived(music.capabilities?.ace_step_15_edit_missing_nodes ?? []);
  const flashBridgeReady = $derived(hasFlashYue2Bridge(music.capabilities));
  const flashBridgeMissingNodes = $derived(music.capabilities?.ace_flash_yue2_bridge_missing_nodes ?? []);
  const missingEngineNodes = $derived(music.isComfyPartner ? [] : engineMissingNodes(activeEngine, music.capabilities));
  const maxDurationBound = $derived(comfyMusicSpec?.maxDuration ?? engineMaxDuration(activeEngine));
  const minDurationBound = $derived(comfyMusicSpec?.minDuration ?? 1);
  const missingAceSplitFiles = $derived(ACE_STEP_15_SPLIT_TURBO_FILES.filter((file) => {
    if (!music.capabilities) return true;
    if (file.category === "diffusion_models") return !(music.capabilities.ace_step_15_diffusion_models ?? []).includes(file.filename);
    if (file.category === "text_encoders") return !(music.capabilities.ace_step_15_text_encoders ?? []).includes(file.filename);
    if (file.category === "vae") return !(music.capabilities.ace_step_15_vaes ?? []).includes(file.filename);
    return true;
  }));
  const missingMinimaxFiles = $derived(MINIMAX_MUSIC_3_INT8_FILES.filter((file) => {
    if (!music.capabilities) return true;
    if (file.category === "diffusion_models") return !(music.capabilities.minimax_music_3_diffusion_models ?? []).includes(file.filename);
    if (file.category === "text_encoders") return !(music.capabilities.minimax_music_3_text_encoders ?? []).includes(file.filename);
    if (file.category === "vae") return !(music.capabilities.minimax_music_3_vaes ?? []).includes(file.filename);
    return true;
  }));
  const isSelectedYue2 = $derived(
    music.selectedResult
      ? (music.selectedResult.metadata?.engine ?? music.selectedResult.params?.engine ?? "yue2") === "yue2"
        && !isComfyPartnerMusicModel(music.selectedResult.params?.checkpoint)
      : false,
  );
  onDestroy(() => { active = false; });

  function openLyricsDialog() {
    writingError = "";
    useExistingLyrics = false;
    lyricsDialog?.showModal();
    lyricsBriefEl?.focus();
  }

  function closeLyricsDialog() {
    if (writing === "lyrics") writingSequence++;
    lyricsDialog?.close();
  }

  async function writeMusic(task: MusicWritingTask, brief = "") {
    if (writing || promptAssistant.isGenerating || music.busy) return;
    const sequence = ++writingSequence;
    writing = task;
    writingError = "";
    const snapshot = {
      style: music.params.style, lyrics: music.params.lyrics,
      maxDuration: music.params.max_duration, abc: music.params.abc,
      planning: music.params.planning, cover: music.params.cover === true,
      useExistingLyrics: task === "lyrics" && useExistingLyrics && !!music.params.lyrics.trim(),
    };
    try {
      if (!Number.isFinite(snapshot.maxDuration) || snapshot.maxDuration < 1 || snapshot.maxDuration > maxDurationBound) {
        writingError = locale.t("music.assistant_invalid_duration");
        return;
      }
      await promptAssistant.refreshStatus();
      if (!active || sequence !== writingSequence) return;
      if (!promptAssistant.isAvailable) {
        writingError = locale.t("music.assistant_setup");
        return;
      }
      const result = await promptAssistant.writeForMusic(task, { ...snapshot, language: locale.intlTag, brief });
      if (!active || sequence !== writingSequence) return;
      // A late response must not replace edits or settings loaded while waiting.
      if (snapshot.style !== music.params.style || snapshot.lyrics !== music.params.lyrics || snapshot.maxDuration !== music.params.max_duration || snapshot.abc !== music.params.abc || snapshot.planning !== music.params.planning || snapshot.cover !== (music.params.cover === true)) {
        writingError = locale.t("music.assistant_changed");
        return;
      }
      writingUndo = { ...writingUndo, [task]: { before: music.params[task], after: result } };
      music.params[task] = result;
      music.saveSettings();
      if (task === "lyrics") lyricsDialog?.close();
    } catch (error) {
      if (active && sequence === writingSequence) writingError = String(error).includes("invalid_music_writing")
        ? locale.t("music.assistant_invalid_result") : mapLlmError(String(error));
    } finally { writing = null; }
  }

  function undoWriting(task: MusicWritingTask) {
    const previous = writingUndo[task];
    if (!previous || music.params[task] !== previous.after) return;
    music.params[task] = previous.before;
    writingUndo = { ...writingUndo, [task]: undefined };
    music.saveSettings();
  }
  async function generate() {
    if (preparingStyle || writing || musicCover.busy || music.busy || (!connection.connected && !music.isComfyPartner) || !music.ready || !music.coverReady) return;
    if (!music.isComfyPartner && audioStyle?.isEnabled() && !music.params.style.trim()) {
      const before = JSON.stringify(music.params), owner = getAuthUser(), song = music.selectedResult?.prompt_id;
      const current = () => active && music.view === "generate" && owner === getAuthUser()
        && song === music.selectedResult?.prompt_id && before === JSON.stringify(music.params);
      preparingStyle = true;
      try { if (!await audioStyle.prepareForGeneration(current)) return; }
      finally { preparingStyle = false; }
    }
    if (active && music.view === "generate" && (connection.connected || music.isComfyPartner) && !writing && !musicCover.busy) await music.generate();
  }
  async function addSection(section: "verse" | "chorus") {
    const result = insertLyricSection(music.params.lyrics, section, lyricsEl?.selectionStart ?? music.params.lyrics.length);
    if (result.text.length > 64000) {
      music.error = locale.t("music.lyrics_full");
      return;
    }
    music.params.lyrics = result.text;
    music.saveSettings();
    await tick();
    lyricsEl?.focus();
    lyricsEl?.setSelectionRange(result.cursor, result.cursor);
  }
  onMount(() => {
    if (isBrowserMode || userRole !== "admin") return;
    void getConfig().then(async (config) => {
      managedRuntime = config.server_mode === "autolaunch" && !!config.comfyui_path;
      if (managedRuntime) await comfyuiUpdate.refresh();
    }).catch((error) => { music.error = String(error); });
  });
  async function updateRuntime() {
    // App.svelte refreshes music capabilities when the restarted server is ready.
    await comfyuiUpdate.update();
  }
  const inputClass = "w-full min-w-0 rounded-md border border-transparent bg-neutral-900 px-3 py-2.5 text-sm leading-relaxed text-neutral-200 placeholder:text-neutral-500 transition-colors hover:border-indigo-400/20 focus:border-indigo-400/50 focus:outline-none disabled:opacity-50";
  onMount(() => {
    void comfyCredits.ensureLoaded();
    if (!music.busy) music.loadSettings();
    void music.loadLibrary();
    void musicCover.refresh();
  });
  $effect(() => { if (connection.connected) untrack(() => { void music.refresh(); }); });
</script>

{#snippet writingActions(task: MusicWritingTask)}
  <div class="flex flex-wrap items-center gap-1">
    {#if writingUndo[task] && music.params[task] === writingUndo[task]?.after}
      <button type="button" class="touch-target rounded-md px-2 text-xs text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200 disabled:opacity-40" disabled={!!writing} onclick={() => undoWriting(task)} aria-label={locale.t(`music.assistant_undo_${task}`)}>{locale.t("prompt_assistant.undo")}</button>
    {/if}
    <button type="button" class="touch-target inline-flex items-center gap-1.5 rounded-md px-2 text-xs text-indigo-300 transition-colors hover:bg-neutral-900 hover:text-indigo-200 focus-visible:outline-2 focus-visible:outline-indigo-400 disabled:opacity-40" disabled={!!writing || promptAssistant.isGenerating || music.busy} onclick={() => task === "lyrics" ? openLyricsDialog() : writeMusic(task)} title={locale.t("music.assistant_backend")} aria-busy={writing === task}>
      <svg class={`h-3.5 w-3.5 ${writing === task ? 'motion-safe:animate-pulse' : ''}`} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m12 3 2.4 6.6L21 12l-6.6 2.4L12 21l-2.4-6.6L3 12l6.6-2.4L12 3ZM20 2v4m-2-2h4"/></svg>
      {locale.t(writing === task ? `music.assistant_writing_${task}` : `music.assistant_${task}`)}
    </button>
  </div>
{/snippet}

<dialog bind:this={lyricsDialog} class="m-auto max-h-[85vh] w-[calc(100%-2rem)] max-w-lg overflow-y-auto rounded-xl border border-neutral-700 bg-neutral-900 p-5 text-neutral-200 shadow-2xl backdrop:bg-black/70" aria-labelledby="music-brief-title" oncancel={(event) => { event.preventDefault(); closeLyricsDialog(); }} onclose={() => { if (writing === "lyrics") writingSequence++; }}>
  <form class="space-y-4" onsubmit={(event) => { event.preventDefault(); if (lyricsBrief.trim()) void writeMusic("lyrics", lyricsBrief.trim()); }}>
    <div class="flex items-center justify-between gap-3">
      <h2 id="music-brief-title" class="text-lg font-semibold">{locale.t("music.assistant_lyrics")}</h2>
      <button type="button" class="touch-target rounded-md px-3 text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200" aria-label={locale.t("common.close")} onclick={closeLyricsDialog}>✕</button>
    </div>
    <div class="space-y-2">
      <label for="music-brief" class="block text-sm font-medium">{locale.t("music.lyrics_topic")}</label>
      <textarea id="music-brief" class={inputClass} rows="5" maxlength="2000" bind:this={lyricsBriefEl} bind:value={lyricsBrief} placeholder={locale.t("music.lyrics_topic_placeholder")} aria-describedby="music-brief-help" disabled={writing === "lyrics"} required></textarea>
      <p id="music-brief-help" class="text-xs leading-relaxed text-neutral-400">{locale.t("music.lyrics_topic_help", { seconds: music.params.max_duration })}</p>
    </div>
    <div>
      <label class="touch-target flex items-center gap-2 text-sm has-disabled:opacity-40">
        <input type="checkbox" class="h-4 w-4 accent-indigo-500" bind:checked={useExistingLyrics} disabled={writing === "lyrics" || !music.params.lyrics.trim()} aria-describedby="music-existing-lyrics-help" />
        {locale.t("music.lyrics_use_existing")}
      </label>
      <p id="music-existing-lyrics-help" class="text-xs leading-relaxed text-neutral-400">{locale.t("music.lyrics_use_existing_help")}</p>
    </div>
    {#if writingError}<p class="whitespace-pre-wrap break-words text-sm text-red-300" role="alert">{writingError}</p>{/if}
    <div class="flex justify-end gap-2">
      <button type="button" class="touch-target rounded-md px-4 text-sm text-neutral-300 hover:bg-neutral-800" onclick={closeLyricsDialog}>{locale.t("common.cancel")}</button>
      <button type="submit" class="touch-target rounded-md bg-indigo-500 px-4 text-sm font-medium text-[var(--theme-accent-foreground)] hover:bg-indigo-400 disabled:opacity-40" disabled={!!writing || promptAssistant.isGenerating || music.busy || !lyricsBrief.trim()} aria-busy={writing === "lyrics"}>{locale.t(writing === "lyrics" ? "music.assistant_writing_lyrics" : "music.assistant_lyrics")}</button>
    </div>
  </form>
</dialog>

<MusicSongDialog />
<MusicEdit />
<MusicReview />
<MusicVersions />
<div class="flex h-full min-h-0 flex-col">
  <nav class="flex shrink-0 items-center gap-2 border-b border-neutral-800 px-4 py-2" aria-label={locale.t("music.studio_title")}>
    {#each (["generate", "library"] as const) as view}
      <button type="button" class={`touch-target rounded-full px-5 text-sm font-medium transition-colors ${music.view === view ? 'bg-neutral-200 text-neutral-950' : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}`} aria-current={music.view === view ? "page" : undefined} onclick={() => { music.view = view; }}>{locale.t(view === "generate" ? "music.compose" : "music.library")}</button>
    {/each}
    {#if music.results.length}<button type="button" class="touch-target ml-auto max-w-48 rounded-md px-3 text-xs text-indigo-300 hover:bg-neutral-900" onclick={() => music.comparing = true}>{locale.t("music.versions")}</button>{/if}
    {#if music.busy && music.view === "library"}<span class="ml-auto text-xs text-indigo-300" role="status">{locale.t("music.generating")}</span>{/if}
  </nav>
{#if music.view === "library"}
  <MusicLibrary />
{:else}
<div class="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 py-5 pb-[max(env(safe-area-inset-bottom),1rem)] md:px-6">
  <div class="mx-auto max-w-6xl">
    <header class="mb-6 flex items-center justify-between gap-4">
      <div class="flex items-baseline gap-3">
        <h1 class="text-xl font-semibold tracking-tight text-neutral-100 sm:text-2xl">{locale.t("music.studio_title")}</h1>
        <span class="text-xs text-neutral-500">{comfyMusicSpec ? comfyMusicSpec.label : musicEngineLabel(activeEngine)}</span>
      </div>
      <button class="touch-target inline-flex shrink-0 items-center justify-center gap-2 rounded-sm px-2 text-xs text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200 focus-visible:outline-2 focus-visible:outline-indigo-400 disabled:opacity-40" aria-label={locale.t("music.refresh")} title={locale.t("music.refresh")} disabled={!connection.connected || music.refreshing} onclick={() => music.refresh()}>
        <svg class={`h-3.5 w-3.5 ${music.refreshing ? 'motion-safe:animate-spin' : ''}`} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 7v5h-5M4 17v-5h5M6 6a8 8 0 0 1 13 2l1 4M4 12l1 4a8 8 0 0 0 13 2"/></svg>
        <span>{locale.t("music.refresh")}</span>
      </button>
    </header>

    {#if !connection.connected && !comfyCredits.eligible && !music.isComfyPartner}
      <p class="mb-5 text-sm text-neutral-400">{locale.t("music.connect")}</p>
    {:else if connection.connected && !music.isComfyPartner && music.capabilities && missingEngineNodes.length > 0}
      <div class="mb-5 space-y-2 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2.5 text-sm text-amber-200">
        {#if isYue2Local}
          <p>{locale.t("music.needs_comfyui")}</p>
          <a class="inline-block underline" href="https://github.com/Comfy-Org/ComfyUI/pull/16250" target="_blank" rel="noreferrer">{locale.t("music.support_details")}</a>
        {:else}
          <p>{locale.t("music.needs_comfyui_engine", { engine: musicEngineLabel(activeEngine), nodes: missingEngineNodes.join(", ") })}</p>
        {/if}
      </div>
    {/if}

    {#if managedRuntime && isYue2Local && (comfyuiUpdate.updateAvailable || (music.capabilities?.missing_nodes.length ?? 0) > 0)}
      <div class="mb-5 space-y-2 rounded-lg border border-neutral-700 bg-neutral-900 px-3 py-2.5 text-sm text-neutral-300">
        <p>{locale.t("music.managed_update_help")}</p>
        <button class="touch-target rounded-sm bg-indigo-500 px-4 text-[var(--theme-accent-foreground)] disabled:opacity-40" disabled={comfyuiUpdate.updating || music.busy || music.downloading} onclick={updateRuntime}>{locale.t("music.update_runtime")}</button>
        {#if comfyuiUpdate.progress}<p role="status">{comfyuiUpdate.progress}</p>{/if}
        {#if comfyuiUpdate.error}<p class="text-red-300" role="alert">{comfyuiUpdate.error}</p>{/if}
      </div>
    {/if}

    <div class="grid items-start gap-7 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)] lg:gap-8">
      <form class="min-w-0 space-y-4" onsubmit={(event) => { event.preventDefault(); void generate(); }} onchange={() => music.saveSettings()}>
        <div class="flex flex-wrap gap-2" role="group" aria-label={locale.t("music.engine")}>
          {#each MUSIC_ENGINES as engine}
            <button
              type="button"
              class={`touch-target rounded-full px-4 text-sm transition-colors ${!music.isComfyPartner && activeEngine === engine ? 'bg-neutral-200 font-medium text-neutral-950' : 'text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200'}`}
              aria-pressed={!music.isComfyPartner && activeEngine === engine}
              disabled={music.busy || musicCover.busy || !!writing}
              onclick={() => music.setEngine(engine)}
            >{musicEngineLabel(engine)}</button>
          {/each}
          {#if comfyCredits.eligible || music.isComfyPartner}
            <button
              type="button"
              class={`touch-target rounded-full px-4 text-sm transition-colors ${music.isComfyPartner ? 'bg-neutral-200 font-medium text-neutral-950' : 'text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200'}`}
              aria-pressed={music.isComfyPartner}
              disabled={music.busy || musicCover.busy || !!writing}
              onclick={() => music.setCloudModel(music.isComfyPartner ? music.params.checkpoint : "comfy-partner:minimax-music-3")}
            >{locale.t("music.engine_cloud")}</button>
          {/if}
        </div>
        {#if isYue2Local || isFlashLocal}
          <div class="flex gap-2" role="group" aria-label={locale.t("music.cover_mode")}>
            {#each [false, true] as cover}
              <button type="button" class={`touch-target rounded-full px-4 text-sm ${!!music.params.cover === cover ? 'bg-neutral-200 text-neutral-950' : 'text-neutral-400 hover:bg-neutral-900'}`} aria-pressed={!!music.params.cover === cover} disabled={music.busy || (musicCover.busy && !cover) || !!writing} onclick={() => music.setCover(cover)}>{locale.t(cover ? "music.cover" : "music.original")}</button>
            {/each}
          </div>
          {#if music.params.cover}
            {#if isFlashLocal}
              <div class="space-y-3 border-t border-neutral-800 pt-3">
                <div class="flex flex-wrap items-center gap-2 text-xs">
                  <span class="inline-flex items-center font-medium text-neutral-300">{locale.t("music.flash_cover_audio")}<InfoTip text={locale.t("music.flash_cover_audio_tip")} /></span>
                  <label class="touch-target inline-flex cursor-pointer items-center rounded-md bg-neutral-900 px-3 text-neutral-200 hover:bg-neutral-800">
                    {locale.t("music.upload_audio")}
                    <input class="sr-only" type="file" accept=".wav,.mp3,.flac,.ogg,.m4a,.aif,.aiff,audio/*" disabled={music.busy || music.uploadingSource} onchange={(event) => { void music.uploadAudioFile("source", event.currentTarget.files?.[0]); event.currentTarget.value = ""; }} />
                  </label>
                  {#if music.selectedResult}
                    <button type="button" class="touch-target rounded-md px-3 text-indigo-300 hover:bg-neutral-900 disabled:opacity-40" disabled={music.busy || music.uploadingSource} onclick={() => music.uploadResultAsAudio("source")}>{locale.t("music.use_selected_song")}</button>
                  {/if}
                  {#if music.uploadingSource}<Spinner size="h-3.5 w-3.5" class="text-indigo-300" />{/if}
                  {#if music.params.source_audio}
                    <span class="max-w-48 truncate font-mono text-neutral-400">{music.sourceAudioName || music.params.source_audio}</span>
                    <button type="button" class="touch-target rounded-md px-2 text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200 disabled:opacity-40" disabled={music.busy} onclick={() => music.clearSourceAudio()}>{locale.t("music.link_clear")}</button>
                  {/if}
                </div>
                {#if music.params.source_audio && (music.capabilities?.audio_encoders?.length ?? 0) > 0}
                  <label class="block space-y-1 text-xs text-neutral-400">
                    <span>{locale.t("music.transcription_model")}</span>
                    <select class={inputClass} bind:value={music.params.audio_encoder} disabled={music.busy}>
                      {#each music.capabilities?.audio_encoders ?? [] as enc}<option value={enc}>{enc}</option>{/each}
                    </select>
                  </label>
                {/if}
                {#if music.audioUploadError}<p class="text-xs text-red-300" role="alert">{music.audioUploadError}</p>{/if}
              </div>
              {#if !music.params.source_audio}
                <MusicCover {canDownload} />
              {/if}
            {:else}
              <MusicCover {canDownload} />
            {/if}
          {/if}
        {/if}
        {#if isAceStep}
          <div class="flex flex-wrap gap-2" role="group" aria-label={locale.t("music.edit_mode")}>
            {#each ACE_EDIT_MODES as mode}
              <button
                type="button"
                class={`touch-target rounded-full px-4 text-sm transition-colors ${aceEditMode === mode ? 'bg-neutral-200 font-medium text-neutral-950' : 'text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200'}`}
                aria-pressed={aceEditMode === mode}
                disabled={music.busy || !!writing}
                onclick={() => music.setEditMode(mode)}
              >{locale.t(`music.ace_mode_${mode}`)}</button>
            {/each}
          </div>
          {#if aceEditMissingNodes.length > 0 && (aceEditMode !== "generate" || !!music.params.reference_timbre_audio || (music.params.loras?.length ?? 0) > 0)}
            <p class="rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-200" role="alert">{locale.t("music.ace_edit_missing_nodes", { nodes: aceEditMissingNodes.join(", ") })}</p>
          {/if}
          {#if aceEditMode !== "generate"}
            <div class="space-y-3 border-t border-neutral-800 pt-3">
              <div class="flex flex-wrap items-center gap-2 text-xs">
                <span class="inline-flex items-center font-medium text-neutral-300">{locale.t("music.source_audio")}<InfoTip text={locale.t("music.source_audio_tip")} /></span>
                <label class="touch-target inline-flex cursor-pointer items-center rounded-md bg-neutral-900 px-3 text-neutral-200 hover:bg-neutral-800">
                  {locale.t("music.upload_audio")}
                  <input class="sr-only" type="file" accept=".wav,.mp3,.flac,.ogg,.m4a,.aif,.aiff,audio/*" disabled={music.busy || music.uploadingSource} onchange={(event) => { void music.uploadAudioFile("source", event.currentTarget.files?.[0]); event.currentTarget.value = ""; }} />
                </label>
                {#if music.selectedResult}
                  <button type="button" class="touch-target rounded-md px-3 text-indigo-300 hover:bg-neutral-900 disabled:opacity-40" disabled={music.busy || music.uploadingSource} onclick={() => music.uploadResultAsAudio("source")}>{locale.t("music.use_selected_song")}</button>
                {/if}
                {#if music.uploadingSource}<Spinner size="h-3.5 w-3.5" class="text-indigo-300" />{/if}
                {#if music.params.source_audio}
                    <span class="max-w-48 truncate font-mono text-neutral-400">{music.sourceAudioName || music.params.source_audio}</span>
                    <button type="button" class="touch-target rounded-md px-2 text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200 disabled:opacity-40" disabled={music.busy} onclick={() => music.clearSourceAudio()}>{locale.t("music.link_clear")}</button>
                  {/if}
                </div>
              {#if aceEditMode === "cover"}
                <label class="block max-w-44 space-y-1 text-xs text-neutral-400">
                  <span class="inline-flex items-center">{locale.t("music.denoise")}<InfoTip text={locale.t("music.denoise_tip")} /></span>
                  <input class={`${inputClass} font-mono tabular-nums`} type="number" min="0" max="1" step="0.05" value={music.params.denoise ?? 0.35} oninput={(event) => { music.params.denoise = Number(event.currentTarget.value); }} disabled={music.busy} required />
                </label>
              {:else if aceEditMode === "repaint"}
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
                  <label class="space-y-1 text-xs text-neutral-400">
                    <span class="inline-flex items-center">{locale.t("music.repaint_start")}<InfoTip text={locale.t("music.repaint_range_tip")} /></span>
                    <input class={`${inputClass} font-mono tabular-nums`} type="number" min="0" max="1000" step="0.5" value={music.params.repaint_start_sec ?? 0} oninput={(event) => { music.params.repaint_start_sec = Number(event.currentTarget.value); }} disabled={music.busy} required />
                  </label>
                  <label class="space-y-1 text-xs text-neutral-400">
                    <span>{locale.t("music.repaint_end")}</span>
                    <input class={`${inputClass} font-mono tabular-nums`} type="number" min="0.5" max="1000" step="0.5" value={music.params.repaint_end_sec ?? 10} oninput={(event) => { music.params.repaint_end_sec = Number(event.currentTarget.value); }} disabled={music.busy} required />
                  </label>
                  <label class="space-y-1 text-xs text-neutral-400">
                    <span class="inline-flex items-center">{locale.t("music.denoise")}<InfoTip text={locale.t("music.denoise_tip")} /></span>
                    <input class={`${inputClass} font-mono tabular-nums`} type="number" min="0" max="1" step="0.05" value={music.params.denoise ?? 1.0} oninput={(event) => { music.params.denoise = Number(event.currentTarget.value); }} disabled={music.busy} required />
                  </label>
                </div>
              {:else if aceEditMode === "extend"}
                <label class="block max-w-44 space-y-1 text-xs text-neutral-400">
                  <span class="inline-flex items-center">{locale.t("music.extend_seconds")}<InfoTip text={locale.t("music.extend_seconds_tip")} /></span>
                  <input class={`${inputClass} font-mono tabular-nums`} type="number" min="1" max="1000" step="1" value={music.params.extend_seconds ?? 30} oninput={(event) => { music.params.extend_seconds = Number(event.currentTarget.value); }} disabled={music.busy} required />
                </label>
              {/if}
              {#if music.audioUploadError}<p class="text-xs text-red-300" role="alert">{music.audioUploadError}</p>{/if}
            </div>
          {/if}
        {/if}
        <label class="block space-y-2 text-sm font-medium text-neutral-200"><span>{locale.t("music.song_title")}</span><input class={inputClass} type="text" maxlength="200" bind:value={music.params.title} placeholder={locale.t("music.title_optional")} /></label>
        <div>
          <div class="flex flex-wrap items-center justify-between gap-x-3">
            <label for="music-style" class="text-sm font-medium text-neutral-200">{locale.t("music.style")}</label>
            {@render writingActions("style")}
          </div>
          <textarea id="music-style" class={inputClass} rows="4" maxlength="16000" bind:value={music.params.style} placeholder={locale.t("music.style_placeholder")} required={!music.isComfyPartner && !audioStyle?.isEnabled()}></textarea>
          {#if !music.isComfyPartner}
            <MusicStyleReference />
            <MusicAudioStyle bind:this={audioStyle} />
          {/if}
          <MusicStyleProfiles />
        </div>
        <div>
          <div class="flex flex-wrap items-center justify-between gap-x-3">
            <label for="music-lyrics" class="inline-flex items-center text-sm font-medium text-neutral-200">{locale.t("music.lyrics")}<InfoTip text={locale.t("music.lyrics_dialog_help")} /></label>
            <div class="flex flex-wrap items-center gap-1">
              {@render writingActions("lyrics")}
              {#each (["verse", "chorus"] as const) as section}
                <button type="button" class="touch-target inline-flex items-center gap-1 rounded-md px-2 text-xs text-neutral-400 transition-colors hover:bg-neutral-900 hover:text-indigo-300 focus-visible:outline-2 focus-visible:outline-indigo-400" onclick={() => addSection(section)} aria-label={locale.t(`music.add_${section}`)}>
                  <svg class="h-3 w-3" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M8 3v10M3 8h10"/></svg>
                  {locale.t(`music.section_${section}`)}
                </button>
              {/each}
            </div>
          </div>
          <textarea id="music-lyrics" class={`${inputClass} min-h-48 leading-7`} rows="8" maxlength="64000" bind:this={lyricsEl} bind:value={music.params.lyrics} placeholder={locale.t("music.lyrics_placeholder")} aria-describedby="music-instrumental-help"></textarea>
          <p id="music-instrumental-help" class="mt-2 text-xs leading-relaxed text-neutral-400">{locale.t("music.instrumental_help")}</p>
          {#if (isYue2Local || isFlashLocal) && music.params.abc.trim()}<p class="mt-2 text-xs leading-relaxed text-amber-300">{locale.t("music.assistant_score_help")}</p>{/if}
        </div>
        {#if writingError}<p class="whitespace-pre-wrap break-words rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs leading-relaxed text-red-300" role="alert">{writingError}</p>{/if}
        {#if isYue2Local || isFlashLocal}
          <MusicScoreTools />
        {/if}
        {#if !music.isComfyPartner}
          <MusicArrangement />
        {/if}
        {#if isAceStep}
          <div class="space-y-3 border-t border-neutral-800 pt-3">
            <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
              <label class="space-y-1 text-xs text-neutral-400">
                <span class="inline-flex items-center">{locale.t("music.bpm")}<InfoTip text={locale.t("music.bpm_tip")} /></span>
                <input class={`${inputClass} font-mono tabular-nums`} type="number" min="10" max="300" step="1" bind:value={music.params.bpm} disabled={music.busy} required />
              </label>
              <label class="space-y-1 text-xs text-neutral-400">
                <span class="inline-flex items-center">{locale.t("music.keyscale")}<InfoTip text={locale.t("music.keyscale_tip")} /></span>
                <select class={inputClass} bind:value={music.params.keyscale} disabled={music.busy}>
                  {#each ACE_KEYSCALES as ks}<option value={ks}>{ks}</option>{/each}
                </select>
              </label>
              <label class="space-y-1 text-xs text-neutral-400">
                <span class="inline-flex items-center">{locale.t("music.timesignature")}<InfoTip text={locale.t("music.timesignature_tip")} /></span>
                <select class={inputClass} bind:value={music.params.timesignature} disabled={music.busy}>
                  {#each ACE_TIME_SIGNATURES as ts}<option value={ts}>{ts}/4</option>{/each}
                </select>
              </label>
              <label class="space-y-1 text-xs text-neutral-400">
                <span class="inline-flex items-center">{locale.t("music.language")}<InfoTip text={locale.t("music.language_tip")} /></span>
                <select class={inputClass} bind:value={music.params.language} disabled={music.busy}>
                  {#each ACE_LANGUAGES as lang}<option value={lang}>{lang}</option>{/each}
                </select>
              </label>
            </div>
            <label class="touch-target flex items-center gap-2 text-xs text-neutral-300">
              <input type="checkbox" class="h-4 w-4 accent-indigo-500" bind:checked={music.params.generate_audio_codes} disabled={music.busy} />
              <span class="inline-flex items-center">{locale.t("music.generate_audio_codes")}<InfoTip text={locale.t("music.generate_audio_codes_tip")} /></span>
            </label>
            <div class="flex flex-wrap items-center gap-2 border-t border-neutral-800/80 pt-3 text-xs">
              <span class="inline-flex items-center font-medium text-neutral-300">{locale.t("music.timbre_audio")}<InfoTip text={locale.t("music.timbre_tip")} /></span>
              <label class="touch-target inline-flex cursor-pointer items-center rounded-md bg-neutral-900 px-3 text-neutral-200 hover:bg-neutral-800">
                {locale.t("music.upload_audio")}
                <input class="sr-only" type="file" accept=".wav,.mp3,.flac,.ogg,.m4a,.aif,.aiff,audio/*" disabled={music.busy || music.uploadingTimbre} onchange={(event) => { void music.uploadAudioFile("timbre", event.currentTarget.files?.[0]); event.currentTarget.value = ""; }} />
              </label>
              {#if music.selectedResult}
                <button type="button" class="touch-target rounded-md px-3 text-indigo-300 hover:bg-neutral-900 disabled:opacity-40" disabled={music.busy || music.uploadingTimbre} onclick={() => music.uploadResultAsAudio("timbre")}>{locale.t("music.use_selected_song")}</button>
              {/if}
              {#if music.uploadingTimbre}<Spinner size="h-3.5 w-3.5" class="text-indigo-300" />{/if}
              {#if music.params.reference_timbre_audio}
                <span class="max-w-48 truncate font-mono text-neutral-400">{music.timbreAudioName || music.params.reference_timbre_audio}</span>
                <button type="button" class="touch-target rounded-md px-2 text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200 disabled:opacity-40" disabled={music.busy} onclick={() => music.clearTimbreAudio()}>{locale.t("music.link_clear")}</button>
              {/if}
            </div>
            {#if aceEditMode === "generate" && music.audioUploadError}<p class="text-xs text-red-300" role="alert">{music.audioUploadError}</p>{/if}
          </div>
        {/if}
        {#if !isAceStep || aceEditMode === "generate"}
        <div class="space-y-1.5">
          <div class="flex items-center justify-between gap-3">
            <label for="music-duration" class="text-sm font-medium text-neutral-300">{locale.t("music.max_length")}</label>
            <div class="flex items-center gap-2">
              <input id="music-duration" class={`${inputClass} max-w-20 text-right font-mono tabular-nums`} type="number" min={minDurationBound} max={maxDurationBound} step="1" bind:value={music.params.max_duration} aria-describedby="music-duration-unit music-duration-help" required />
              <span id="music-duration-unit" class="text-xs text-neutral-500">{locale.t("music.seconds")}</span>
            </div>
          </div>
          <p id="music-duration-help" class="text-xs leading-relaxed text-neutral-500">{locale.t("music.duration_brief")}</p>
        </div>
        {/if}

        <details class="group/settings" bind:this={settingsEl} open={!music.ready || (comfyCredits.eligible && !connection.connected)}>
          <summary class="flex min-h-11 cursor-pointer list-none items-center gap-2 rounded-md text-sm text-neutral-400 transition-colors hover:text-neutral-200 focus-visible:outline-2 focus-visible:outline-indigo-400 [&::-webkit-details-marker]:hidden">
            <svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M4 7h5m4 0h7M4 17h9m4 0h3M9 4v6m4 4v6"/></svg>
            {locale.t("music.settings_short")}
            <svg class="ml-auto h-4 w-4 transition-transform group-open/settings:rotate-180 motion-reduce:transition-none" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m4 6 4 4 4-4"/></svg>
          </summary>
          <div class="space-y-3 pb-3">
            {#if music.isComfyPartner}
              <label class="block space-y-1.5 text-xs text-neutral-400">
                <span>{locale.t("music.model_label")}</span>
                <select class={inputClass} value={music.params.checkpoint} disabled={music.busy} onchange={(event) => music.setCloudModel(event.currentTarget.value)}>
                  {#each COMFY_PARTNER_MUSIC_MODELS as model (model.id)}
                    <option value={model.id}>{model.label}</option>
                  {/each}
                </select>
              </label>
            {:else if isYue2Local}
              <label class="block space-y-1.5 text-xs text-neutral-400">
                <span>{locale.t("music.checkpoint")}</span>
                <select class={inputClass} bind:value={music.params.checkpoint} disabled={music.busy}>
                  <option value="" disabled>{locale.t("music.select_model")}</option>
                  {#each music.capabilities?.checkpoints ?? [] as checkpoint}<option value={checkpoint}>{checkpoint}</option>{/each}
                </select>
              </label>
            {:else if isFlashLocal}
              <label class="block space-y-1.5 text-xs text-neutral-400">
                <span>{locale.t("music.checkpoint")}</span>
                <select class={inputClass} bind:value={music.params.checkpoint} disabled={music.busy}>
                  <option value="" disabled>{locale.t("music.select_model")}</option>
                  {#each music.capabilities?.ace_music_flash_checkpoints ?? [] as checkpoint}<option value={checkpoint}>{checkpoint}</option>{/each}
                </select>
              </label>
              <label class="touch-target flex items-center gap-2 text-xs text-neutral-300">
                <input
                  type="checkbox"
                  class="h-4 w-4 accent-indigo-500"
                  checked={!!music.params.render_with_yue2}
                  disabled={music.busy || !flashBridgeReady}
                  onchange={(event) => {
                    music.params.render_with_yue2 = event.currentTarget.checked;
                    if (event.currentTarget.checked && !music.params.yue2_checkpoint) {
                      music.params.yue2_checkpoint = music.capabilities?.checkpoints[0] ?? undefined;
                    }
                    music.saveSettings();
                  }}
                />
                <span class="inline-flex items-center">{locale.t("music.render_with_yue2")}<InfoTip text={locale.t("music.render_with_yue2_tip")} /></span>
              </label>
              {#if !flashBridgeReady}
                <p class="text-xs text-neutral-500">{flashBridgeMissingNodes.length > 0 ? locale.t("music.needs_comfyui_engine", { engine: "ACE-YuE2 Bridge", nodes: flashBridgeMissingNodes.join(", ") }) : locale.t("music.render_with_yue2_needs_yue2")}</p>
              {/if}
              {#if music.params.render_with_yue2}
                <label class="block space-y-1.5 text-xs text-neutral-400">
                  <span>{locale.t("music.yue2_checkpoint")}</span>
                  <select class={inputClass} value={music.params.yue2_checkpoint ?? ""} disabled={music.busy} onchange={(event) => { music.params.yue2_checkpoint = event.currentTarget.value || undefined; music.saveSettings(); }}>
                    <option value="" disabled>{locale.t("music.select_model")}</option>
                    {#each music.capabilities?.checkpoints ?? [] as checkpoint}<option value={checkpoint}>{checkpoint}</option>{/each}
                  </select>
                </label>
              {/if}
            {:else if isAceStep}
              <label class="block space-y-1.5 text-xs text-neutral-400">
                <span class="inline-flex items-center">{locale.t("music.model_label")}<InfoTip text={locale.t("music.acestep_model_tip")} /></span>
                <select class={inputClass} bind:value={music.params.checkpoint} disabled={music.busy} onchange={() => music.onAceCheckpointChange()}>
                  <option value="" disabled>{locale.t("music.select_engine_model")}</option>
                  {#if (music.capabilities?.ace_step_15_checkpoints ?? []).length}
                    <optgroup label={locale.t("music.aio_checkpoints")}>
                      {#each music.capabilities?.ace_step_15_checkpoints ?? [] as ckpt}<option value={ckpt}>{ckpt}</option>{/each}
                    </optgroup>
                  {/if}
                  {#if (music.capabilities?.ace_step_15_diffusion_models ?? []).length}
                    <optgroup label={locale.t("music.split_diffusion_models")}>
                      {#each music.capabilities?.ace_step_15_diffusion_models ?? [] as unet}<option value={unet}>{unet}</option>{/each}
                    </optgroup>
                  {/if}
                </select>
              </label>
              {#if !isAceAio}
                <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <label class="space-y-1.5 text-xs text-neutral-400">
                    <span class="inline-flex items-center">{locale.t("music.text_encoder_1")}<InfoTip text={locale.t("music.acestep_te1_tip")} /></span>
                    <select class={inputClass} value={music.params.text_encoder ?? ""} disabled={music.busy} onchange={(event) => { music.params.text_encoder = event.currentTarget.value || undefined; music.saveSettings(); }}>
                      <option value="">{locale.t("music.select_text_encoder")}</option>
                      {#each music.capabilities?.ace_step_15_text_encoders ?? [] as te}<option value={te}>{te}</option>{/each}
                    </select>
                  </label>
                  <label class="space-y-1.5 text-xs text-neutral-400">
                    <span class="inline-flex items-center">{locale.t("music.text_encoder_2")}<InfoTip text={locale.t("music.acestep_te2_tip")} /></span>
                    <select class={inputClass} value={music.params.text_encoder_2 ?? ""} disabled={music.busy} onchange={(event) => { music.params.text_encoder_2 = event.currentTarget.value || undefined; music.saveSettings(); }}>
                      <option value="">{locale.t("music.single_encoder_none")}</option>
                      {#each music.capabilities?.ace_step_15_text_encoders ?? [] as te}<option value={te}>{te}</option>{/each}
                    </select>
                  </label>
                </div>
                <label class="block space-y-1.5 text-xs text-neutral-400">
                  <span class="inline-flex items-center">{locale.t("music.vae_label")}<InfoTip text={locale.t("music.acestep_vae_tip")} /></span>
                  <select class={inputClass} value={music.params.vae ?? ""} disabled={music.busy} onchange={(event) => { music.params.vae = event.currentTarget.value || undefined; music.saveSettings(); }}>
                    <option value="">{locale.t("music.select_vae")}</option>
                    {#each music.capabilities?.ace_step_15_vaes ?? [] as vae}<option value={vae}>{vae}</option>{/each}
                  </select>
                </label>
              {/if}
            {:else if isMinimaxLocal}
              <label class="block space-y-1.5 text-xs text-neutral-400">
                <span>{locale.t("music.model_label")}</span>
                <select class={inputClass} bind:value={music.params.checkpoint} disabled={music.busy}>
                  <option value="" disabled>{locale.t("music.select_engine_model")}</option>
                  {#each music.capabilities?.minimax_music_3_diffusion_models ?? [] as unet}<option value={unet}>{unet}</option>{/each}
                </select>
              </label>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label class="space-y-1.5 text-xs text-neutral-400">
                  <span class="inline-flex items-center">{locale.t("music.text_encoder")}<InfoTip text={locale.t("music.minimax_te_tip")} /></span>
                  <select class={inputClass} value={music.params.text_encoder ?? ""} disabled={music.busy} onchange={(event) => { music.params.text_encoder = event.currentTarget.value || undefined; music.saveSettings(); }}>
                    <option value="">{locale.t("music.select_text_encoder")}</option>
                    {#each music.capabilities?.minimax_music_3_text_encoders ?? [] as te}<option value={te}>{te}</option>{/each}
                  </select>
                </label>
                <label class="space-y-1.5 text-xs text-neutral-400">
                  <span class="inline-flex items-center">{locale.t("music.vae_label")}<InfoTip text={locale.t("music.minimax_vae_tip")} /></span>
                  <select class={inputClass} value={music.params.vae ?? ""} disabled={music.busy} onchange={(event) => { music.params.vae = event.currentTarget.value || undefined; music.saveSettings(); }}>
                    <option value="">{locale.t("music.select_vae")}</option>
                    {#each music.capabilities?.minimax_music_3_vaes ?? [] as vae}<option value={vae}>{vae}</option>{/each}
                  </select>
                </label>
              </div>
            {/if}

            <div class="grid {music.isComfyPartner ? 'grid-cols-1' : (isYue2Local || isFlashLocal) ? 'grid-cols-2' : 'grid-cols-1 sm:grid-cols-3'} gap-3">
              <label class="space-y-1.5 text-xs text-neutral-400"><span>{locale.t("music.seed")}</span><input class={inputClass} type="text" inputmode="text" bind:value={music.params.seed} oninvalid={() => { if (settingsEl) settingsEl.open = true; }} required /></label>
              {#if !music.isComfyPartner}
                <label class="space-y-1.5 text-xs text-neutral-400"><span>{locale.t("generation.steps.title")}</span><input class={`${inputClass} tabular-nums`} type="number" min="1" max="100" step="1" bind:value={music.params.steps} oninvalid={() => { if (settingsEl) settingsEl.open = true; }} required /></label>
              {/if}
              {#if isAceStep || isMinimaxLocal}
                <label class="space-y-1.5 text-xs text-neutral-400">
                  <span class="inline-flex items-center">{locale.t("music.dit_cfg")}<InfoTip text={locale.t("music.dit_cfg_tip")} /></span>
                  <input class={`${inputClass} tabular-nums`} type="number" min="0" max="30" step="0.1" value={music.params.dit_cfg ?? ""} placeholder={String(defaultDitCfgForEngine(activeEngine, music.params.checkpoint) ?? 1.0)} oninput={(event) => { const v = event.currentTarget.value.trim(); music.params.dit_cfg = v === "" ? undefined : Number(v); }} />
                </label>
              {/if}
            </div>

            {#if isAceStep}
              <div class="space-y-2 border-t border-neutral-800 pt-3">
                <div class="flex items-center justify-between gap-2 text-xs">
                  <span class="inline-flex items-center text-neutral-400">{locale.t("music.loras")}<InfoTip text={locale.t("music.loras_tip")} /></span>
                  <button type="button" class="touch-target rounded-md px-2.5 text-xs text-indigo-300 hover:bg-neutral-900 disabled:opacity-40" disabled={music.busy || !music.availableLoras.length || (music.params.loras?.length ?? 0) >= 10} onclick={() => music.addLora()}>{locale.t("common.add")}</button>
                </div>
                {#each music.params.loras ?? [] as lora, idx (idx)}
                  <div class="grid grid-cols-[minmax(0,1fr)_5rem_auto] items-center gap-2">
                    <select class={inputClass} value={lora.name} disabled={music.busy} onchange={(event) => { lora.name = event.currentTarget.value; music.saveSettings(); }}>
                      {#if !music.availableLoras.includes(lora.name)}<option value={lora.name}>{lora.name}</option>{/if}
                      {#each music.availableLoras as item}<option value={item}>{item}</option>{/each}
                    </select>
                    <input class={`${inputClass} text-right font-mono tabular-nums`} type="number" min="-2" max="2" step="0.05" value={lora.strength_model} disabled={music.busy} oninput={(event) => { const s = Number(event.currentTarget.value); lora.strength_model = s; lora.strength_clip = s; }} />
                    <button type="button" class="touch-target rounded-md px-2 text-xs text-neutral-400 hover:bg-neutral-900 hover:text-neutral-200 disabled:opacity-40" disabled={music.busy} onclick={() => music.removeLora(idx)} aria-label={locale.t("common.remove")}>x</button>
                  </div>
                {/each}
              </div>
            {/if}

            {#if isYue2Local || isFlashLocal}
              {#if !music.params.cover}
              <label class="block space-y-1.5 text-xs text-neutral-400">
                <span>{locale.t("music.planning")}</span>
                <select class={inputClass} bind:value={music.params.planning}>
                  <option value="full">{locale.t("music.plan_full")}</option><option value="melody">{locale.t("music.plan_melody")}</option><option value="off">{locale.t("music.plan_off")}</option>
                </select>
              </label>
              {/if}
              {#if isYue2Local}
                <MusicSampling />
              {/if}
            {/if}

            {#if !music.isComfyPartner}
              <details open={!music.ready}>
                <summary class="min-h-11 cursor-pointer content-center text-xs text-neutral-400">{locale.t("music.setup")}</summary>
                <div class="space-y-3 pb-2 text-xs leading-relaxed text-neutral-400">
                  {#if isYue2Local}
                    <p>{locale.t("music.models_help")}</p>
                    <p>{locale.t("music.hardware")}</p>
                    <p>{locale.t("music.license")}</p>
                    <a class="inline-block text-indigo-300 underline" href="https://huggingface.co/Comfy-Org/YuE2" target="_blank" rel="noreferrer">{locale.t("music.model_page")}</a>
                    {#if canDownload}
                      <div class="flex flex-wrap gap-2">
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadCheckpoint("int8_convrot")}>{locale.t("music.download_int8")}</button>
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadCheckpoint("bf16")}>{locale.t("music.download_bf16")}</button>
                      </div>
                    {/if}
                  {:else if isFlashLocal}
                    <a class="inline-block text-indigo-300 underline" href="https://huggingface.co/Comfy-Org/ACE-Music-V1-Flash" target="_blank" rel="noreferrer">{locale.t("music.model_page")}</a>
                    {#if canDownload}
                      <div class="flex flex-wrap gap-2">
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles([ACE_MUSIC_FLASH_DOWNLOAD_FILE])}>{locale.t("music.download_ace_flash")}</button>
                      </div>
                    {/if}
                  {:else if isAceStep}
                    <a class="inline-block text-indigo-300 underline" href="https://huggingface.co/Comfy-Org/ace_step_1.5_ComfyUI_files" target="_blank" rel="noreferrer">{locale.t("music.model_page")}</a>
                    {#if canDownload}
                      <div class="flex flex-wrap gap-2">
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles([ACE_STEP_15_AIO_FILE])}>{locale.t("music.download_acestep_aio")}</button>
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles(ACE_STEP_15_SPLIT_TURBO_FILES)}>{locale.t("music.download_acestep_split")}</button>
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles([ACE_STEP_15_4B_ENCODER_FILE])}>{locale.t("music.download_acestep_4b")}</button>
                      </div>
                      {#if missingAceSplitFiles.length > 0 && missingAceSplitFiles.length < ACE_STEP_15_SPLIT_TURBO_FILES.length}
                        <div class="flex flex-wrap gap-2">
                          {#each missingAceSplitFiles as file (file.id)}
                            <button type="button" class="touch-target rounded-sm border border-neutral-700 bg-neutral-900 px-2.5 text-[11px] text-neutral-300 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles([file])}>{file.filename} ({file.sizeLabel})</button>
                          {/each}
                        </div>
                      {/if}
                    {/if}
                  {:else if isMinimaxLocal}
                    <a class="inline-block text-indigo-300 underline" href="https://huggingface.co/Comfy-Org/MiniMax-Music-3" target="_blank" rel="noreferrer">{locale.t("music.model_page")}</a>
                    {#if canDownload}
                      <div class="flex flex-wrap gap-2">
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles(MINIMAX_MUSIC_3_INT8_FILES)}>{locale.t("music.download_minimax_int8")}</button>
                        <button type="button" class="touch-target rounded-sm bg-neutral-800 px-3 text-neutral-200 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles([MINIMAX_MUSIC_3_FP16_DIT_FILE])}>{locale.t("music.download_minimax_fp16")}</button>
                      </div>
                      {#if missingMinimaxFiles.length > 0 && missingMinimaxFiles.length < MINIMAX_MUSIC_3_INT8_FILES.length}
                        <div class="flex flex-wrap gap-2">
                          {#each missingMinimaxFiles as file (file.id)}
                            <button type="button" class="touch-target rounded-sm border border-neutral-700 bg-neutral-900 px-2.5 text-[11px] text-neutral-300 disabled:opacity-40" disabled={music.downloading || !connection.connected} onclick={() => music.downloadFiles([file])}>{file.filename} ({file.sizeLabel})</button>
                          {/each}
                        </div>
                      {/if}
                    {/if}
                  {/if}
                  {#if music.downloading}<p role="status">{music.downloadStatus ? `${locale.t("music.downloading")} (${music.downloadStatus})` : locale.t("music.downloading")}</p>{/if}
                </div>
              </details>
            {/if}
          </div>
        </details>
        <label class="flex items-center justify-between gap-3 text-xs text-neutral-400"><span class="inline-flex items-center">{locale.t("music.candidates")}<InfoTip text={locale.t("music.candidates_help")} /></span><select class={`${inputClass} max-w-28`} bind:value={music.candidateCount} disabled={music.busy}>{#each [1, 2, 4, 8] as count}<option value={count}>{count}</option>{/each}</select></label>
        <ComfyCreditsUsage />
        <div class="flex items-center gap-3">
          <button type="submit" class="touch-target inline-flex min-h-12 flex-1 items-center justify-center gap-2.5 rounded-md bg-indigo-500 px-4 text-sm font-semibold text-[var(--theme-accent-foreground)] transition-colors hover:bg-indigo-400 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-indigo-400 disabled:opacity-40" disabled={(!connection.connected && !music.isComfyPartner) || !music.ready || !music.coverReady || music.busy || musicCover.busy || !!writing || preparingStyle || audioStyle?.isAnalyzing()}>
            <svg class={`h-4 w-4 ${music.busy ? 'motion-safe:animate-pulse' : ''}`} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 17V6l10-2v11M9 10l10-2"/><ellipse cx="6" cy="17" rx="3" ry="2"/><ellipse cx="16" cy="15" rx="3" ry="2"/></svg>
            {locale.t(preparingStyle ? "music.audio_style_analyzing" : music.busy ? "music.generating" : music.params.cover ? "music.cover_generate" : "music.generate")}
            {#if music.isComfyPartner}
              <span class="ml-1 rounded bg-black/20 px-1.5 py-0.5 text-[11px] font-semibold" title={locale.t("music.comfy_cost_tip")}>
                {comfyCostUsd !== null
                  ? locale.t("generation.video.comfy_cost_estimate", { amount: formatUsd(comfyCostUsd) })
                  : locale.t("generation.video.comfy_cost_gpu_sec")}
              </span>
            {/if}
          </button>
          <button type="button" class="touch-target min-h-12 rounded-md border border-neutral-800 px-3 text-sm text-neutral-400 hover:bg-neutral-900 disabled:opacity-40" disabled={!music.busy || music.cancelling} onclick={() => music.cancel()}>{locale.t("common.cancel")}</button>
        </div>
        <MusicProgress />
        {#if music.batches.length}<details><summary class="touch-target cursor-pointer content-center text-xs text-neutral-400">{locale.t("music.candidate_history")}</summary><div class="max-h-64 space-y-3 overflow-auto">{#each music.batches as batch}<div class="space-y-1 border-l border-neutral-700 pl-3"><p class="text-xs text-neutral-300">{batch.params.title || batch.params.style.slice(0, 80)}</p>{#each batch.attempts as attempt, index}<p class="text-xs text-neutral-500">{index + 1}. {locale.t(`music.attempt_${attempt.status}`)} · {attempt.seed}{#if attempt.error}<span class="block text-red-300">{attempt.error}</span>{/if}</p>{/each}{#if batch.attempts.some(a => a.status === "pending")}<button type="button" class="touch-target text-xs text-indigo-300 disabled:opacity-40" disabled={music.busy} onclick={() => music.resumeBatch(batch)}>{locale.t("music.candidate_resume")}</button>{/if}</div>{/each}</div></details>{/if}
        {#if music.error}<p class="whitespace-pre-wrap break-words rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-xs leading-relaxed text-red-300" role="alert">{music.error}</p>{/if}
      </form>

      <section class="min-w-0 space-y-5 lg:sticky lg:top-0" aria-label={locale.t("music.results")}>
        <MusicPlayer />
        {#if music.selectedResult}
          <div class="space-y-1">
            {#if isSelectedYue2 && music.selectedResult.metadata?.abc_truncated}<p class="text-xs text-amber-300">{locale.t("music.truncated_score")}</p>{/if}
            {#if isSelectedYue2 && music.selectedResult.metadata?.semantic_truncated}<p class="text-xs text-amber-300">{locale.t("music.truncated_audio")}</p>{/if}
            {#if isSelectedYue2 && music.selectedResult.metadata?.semantic_truncated == null}<p class="text-xs text-neutral-500">{locale.t("music.truncation_unknown")}</p>{/if}
            {#if music.selectedResult.abc}
              <details><summary class="min-h-11 cursor-pointer content-center text-xs text-neutral-400">{locale.t("music.abc")}</summary><pre class="max-h-64 overflow-auto whitespace-pre-wrap break-words text-xs leading-relaxed text-neutral-400">{music.selectedResult.abc}</pre><button type="button" class="touch-target my-2 rounded-sm px-3 text-xs text-indigo-300 hover:bg-neutral-900" onclick={() => music.reuseScore()}>{locale.t("music.reuse_score")}</button></details>
            {/if}
          </div>
        {/if}
        {#if music.results.length > 0}
          <div>
            <h2 class="mb-3 flex items-baseline gap-2 text-sm font-medium text-neutral-200">{locale.t("music.results")} <span class="font-mono text-xs text-neutral-500">{music.results.length}</span></h2>
            <ul class="max-h-80 space-y-1 overflow-y-auto">
              {#each music.results as result, index (result.prompt_id)}
                {@const selected = music.selectedResult?.prompt_id === result.prompt_id}
                {@const resultTitle = music.resultTitle(result)}
                <li>
                  <button type="button" class={`group flex min-h-14 w-full items-center gap-3 rounded-r-md border-l-2 px-3 py-2 text-left transition-colors hover:bg-neutral-900 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-indigo-400 disabled:opacity-40 ${selected ? 'border-indigo-400 bg-neutral-900' : 'border-transparent'}`} disabled={music.loadingAudio} onclick={() => music.play(result)} aria-current={selected ? "true" : undefined} aria-label={locale.t("music.load_song", { title: resultTitle })}>
                    <span class={`w-5 shrink-0 font-mono text-xs ${selected ? 'text-indigo-300' : 'text-neutral-500'}`} aria-hidden="true">{String(music.results.length - index).padStart(2, "0")}</span>
                    <span class="min-w-0 flex-1"><span class={`block truncate text-sm ${selected ? 'text-indigo-300' : 'text-neutral-300'}`}>{resultTitle}</span><span class="mt-0.5 block truncate text-xs text-neutral-500">{result.params.style}</span></span>
                    {#if selected}
                      <svg class="h-4 w-4 shrink-0 text-indigo-300" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m3 8 3 3 7-7"/></svg>
                    {:else}<span class="shrink-0 text-[10px] text-neutral-500">FLAC</span>{/if}
                  </button>
                </li>
              {/each}
            </ul>
            <p class="mt-3 text-[11px] leading-relaxed text-neutral-500">{locale.t("music.library_local")}</p>
          </div>
        {/if}
      </section>
    </div>
  </div>
</div>
{/if}
</div>
